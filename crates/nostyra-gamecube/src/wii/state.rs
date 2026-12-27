//! The Wii's part of a saved state: what is in it has no fixed size, so that it is one block
//! behind everything that a GameCube has too. The disc's partitions and who the game is are
//! not in it: a state only fits its own game.

use std::collections::VecDeque;

use nostyra_core_kit::state_codec::{StateCodec, StateItem};
use nostyra_core_kit::state_fields;

use super::hands::Hand;
use super::ios::{Ios, Open, Span};
use super::ipc::{Answer, Mailbox};
use super::nand::{Nand, Rights};
use super::radio::link::{Channel, Link, State};
use super::radio::remote::{Held, Nunchuk, Remote};
use super::radio::{Queue, Radio};
use super::Wii;

/// More than any list here has, for damaged states.
const MOST: u32 = 1 << 16;

/// A block that grows while it is written, and is checked while it is read.
pub enum Bag<'a> {
    Out(Vec<u8>),
    /// The rest; `None` once something was wrong.
    In(Option<&'a [u8]>),
}

/// Something of any size.
trait Pack {
    fn pack(&mut self, bag: &mut Bag<'_>);
}

impl Bag<'_> {
    /// Something of a fixed size.
    fn item<T: StateItem>(&mut self, value: &mut T) {
        let mut codec = StateCodec::measure(0, 1);
        codec.item(value);
        let bytes = codec.position();
        match self {
            Self::Out(data) => {
                let at = data.len();
                data.resize(at + bytes, 0);
                StateCodec::save(data, at, 1).item(value);
            }
            Self::In(rest) => {
                let split = rest.and_then(|rest| rest.split_at_checked(bytes));
                if let Some((own, _)) = split {
                    StateCodec::load(own, 0, 1).item(value);
                }
                *rest = split.map(|(_, rest)| rest);
            }
        }
    }

    fn fail(&mut self) {
        if let Self::In(rest) = self {
            *rest = None;
        }
    }

    fn is_loading(&self) -> bool {
        matches!(self, Self::In(_))
    }

    /// How many there are of something. Each needs a byte at least.
    fn count(&mut self, count: usize) -> usize {
        let mut count = count as u32;
        self.item(&mut count);
        match self {
            Self::In(Some(rest)) if count as usize <= rest.len() => count as usize,
            Self::In(_) => {
                self.fail();
                0
            }
            Self::Out(_) => count as usize,
        }
    }

    fn bytes(&mut self, value: &mut Vec<u8>) {
        let count = self.count(value.len());
        match self {
            Self::Out(data) => data.extend_from_slice(value),
            Self::In(rest) => {
                let split = rest.and_then(|rest| rest.split_at_checked(count));
                *value = split.map_or(Vec::new(), |(own, _)| own.to_vec());
                *rest = split.map(|(_, rest)| rest);
            }
        }
    }

    fn text(&mut self, value: &mut String) {
        let mut bytes = std::mem::take(value).into_bytes();
        self.bytes(&mut bytes);
        match String::from_utf8(bytes) {
            Ok(text) => *value = text,
            Err(_) => self.fail(),
        }
    }

    fn list<T>(&mut self, list: &mut VecDeque<T>, new: fn() -> T, one: fn(&mut T, &mut Self)) {
        let count = self.count(list.len());
        if count > MOST as usize {
            return self.fail();
        }
        if self.is_loading() {
            list.clear();
            list.resize_with(count, new);
        }
        list.iter_mut().for_each(|item| one(item, self));
    }

    fn vec<T>(&mut self, list: &mut Vec<T>, new: fn() -> T, one: fn(&mut T, &mut Self)) {
        let mut queue = VecDeque::from(std::mem::take(list));
        self.list(&mut queue, new, one);
        *list = queue.into();
    }

    fn option<T>(&mut self, value: &mut Option<T>, new: fn() -> T, one: fn(&mut T, &mut Self)) {
        let mut there = value.is_some();
        self.item(&mut there);
        if self.is_loading() {
            *value = there.then(new);
        }
        if let Some(value) = value {
            one(value, self);
        }
    }

    fn floats<const N: usize>(&mut self, numbers: &mut [f32; N]) {
        let mut bits = numbers.map(f32::to_bits);
        self.item(&mut bits);
        *numbers = bits.map(f32::from_bits);
    }
}

fn pair<A: StateItem, B: StateItem>(pair: &mut (A, B), bag: &mut Bag<'_>) {
    bag.item(&mut pair.0);
    bag.item(&mut pair.1);
}

state_fields!(Span: at, bytes);
state_fields!(Answer: due, order, result);
state_fields!(Channel: theirs, we_did, they_did);
state_fields!(Rights: owner, group, modes, attributes);

impl Pack for Mailbox {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        bag.item(&mut self.order);
        bag.item(&mut self.answer);
        bag.item(&mut self.flags);
        bag.item(&mut self.ready);
        bag.list(&mut self.orders, Default::default, pair);
        let one = |answer: &mut Answer, bag: &mut Bag<'_>| bag.item(answer);
        bag.vec(&mut self.answers, Answer::default, one);
    }
}

impl Pack for Open {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        // Never change these numbers: new kinds come at the end.
        const PLAIN: [Open; 9] = [
            Open::Es,
            Open::Fs,
            Open::Es,
            Open::Drive,
            Open::Stm,
            Open::StmButtons,
            Open::Radio,
            Open::Messages,
            Open::WorldTime,
        ];
        const FILE: u8 = 2;
        let same = |kind: &Open| std::mem::discriminant(kind) == std::mem::discriminant(self);
        let kind = PLAIN.iter().position(same);
        let mut kind = kind.map_or(FILE, |kind| kind as u8);
        bag.item(&mut kind);
        if bag.is_loading() {
            *self = match PLAIN.get(usize::from(kind)) {
                Some(_) if kind == FILE => Open::File {
                    path: String::new(),
                    position: 0,
                    mode: 0,
                },
                Some(open) => open.clone(),
                None => return bag.fail(),
            };
        }
        if let Open::File {
            path,
            position,
            mode,
        } = self
        {
            bag.text(path);
            bag.item(position);
            bag.item(mode);
        }
    }
}

impl Pack for Nand {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        const FOLDER: &str = "/";
        let nodes = self.within(FOLDER);
        let nodes = nodes.map(|(path, node)| (path.to_owned(), node.rights, node.data.clone()));
        let mut nodes: Vec<(String, Rights, Option<Vec<u8>>)> = nodes.collect();
        let new = || (String::new(), Rights::default(), None);
        bag.vec(&mut nodes, new, |(path, rights, data), bag| {
            bag.text(path);
            bag.item(rights);
            bag.option(data, Vec::new, |data, bag| bag.bytes(data));
        });
        if !bag.is_loading() {
            return;
        }
        let mut new = Self::default();
        for (path, rights, data) in nodes {
            // Folders come before what is in them.
            let done = new.make(&path, rights, data.is_none());
            let done = done.and_then(|()| match data {
                Some(data) => new.write(&path, 0, &data),
                None => Ok(()),
            });
            if done.is_err() {
                return bag.fail();
            }
        }
        new.follow(self);
        *self = new;
    }
}

impl Pack for Held {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        bag.item(&mut self.buttons);
        bag.option(&mut self.pointer, Default::default, |at, bag| {
            bag.floats(at);
        });
        bag.floats(&mut self.acceleration);
        bag.option(&mut self.nunchuk, Nunchuk::default, |nunchuk, bag| {
            bag.item(&mut nunchuk.c);
            bag.item(&mut nunchuk.z);
            bag.floats(&mut nunchuk.stick);
            bag.floats(&mut nunchuk.acceleration);
        });
    }
}

impl Pack for Remote {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        bag.option(&mut self.held, Held::default, Held::pack);
        bag.list(&mut self.answers, Vec::new, |answer, bag| bag.bytes(answer));
        let bytes = self.memory.len();
        bag.bytes(&mut self.memory);
        if self.memory.len() != bytes {
            return bag.fail();
        }
        bag.item(&mut self.speaker);
        bag.item(&mut self.camera);
        bag.item(&mut self.extension.memory);
        bag.item(&mut self.extension.tables);
        bag.item(&mut self.extension.asks);
        for byte in [&mut self.lamps, &mut self.kind] {
            bag.item(byte);
        }
        for flag in [
            &mut self.rumbles,
            &mut self.sees,
            &mut self.speaks,
            &mut self.always,
            &mut self.silent,
            &mut self.plugged,
            &mut self.half,
        ] {
            bag.item(flag);
        }
        bag.bytes(&mut self.last);
    }
}

impl Pack for Link {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        const STATES: [State; 4] = [State::Away, State::Calling, State::Connected, State::Asleep];
        let state = STATES.iter().position(|state| *state == self.state);
        let mut state = state.unwrap_or(0) as u8;
        bag.item(&mut state);
        match STATES.get(usize::from(state)) {
            Some(state) => self.state = *state,
            None => return bag.fail(),
        }
        self.remote.pack(bag);
        bag.item(&mut self.channels);
        bag.item(&mut self.signal);
        bag.bytes(&mut self.message);
    }
}

impl Pack for Queue {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        bag.list(&mut self.packets, Vec::new, |packet, bag| bag.bytes(packet));
        bag.list(&mut self.orders, Default::default, pair);
    }
}

impl Pack for Radio {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        self.events.pack(bag);
        self.data.pack(bag);
        self.links.iter_mut().for_each(|link| link.pack(bag));
        bag.item(&mut self.listens);
        bag.item(&mut self.class);
    }
}

impl Pack for Ios {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        bag.vec(
            &mut self.files,
            || None,
            |open, bag| {
                bag.option(open, || Open::Es, Open::pack);
            },
        );
        self.nand.pack(bag);
        bag.item(&mut self.drive.chosen);
        bag.item(&mut self.drive.trouble);
        self.radio.pack(bag);
        bag.option(&mut self.buttons, u32::default, |order, bag| {
            bag.item(order)
        });
        bag.vec(&mut self.done, Default::default, pair);
    }
}

impl Pack for Hand {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        bag.item(&mut self.points);
        bag.floats(&mut self.pointer);
        bag.item(&mut self.shaken);
        self.shaken = self.shaken.map(|n| n.min(super::hands::SHAKE_FIELDS - 1));
    }
}

impl Wii {
    fn pack(&mut self, bag: &mut Bag<'_>) {
        bag.item(&mut self.registers);
        self.mailbox.pack(bag);
        self.ios.pack(bag);
        self.hands.iter_mut().for_each(|hand| hand.pack(bag));
    }

    /// Everything, with when the machine's two events are due that only the Wii has.
    pub fn save(&mut self, due: [u64; 2]) -> Vec<u8> {
        let mut bag = Bag::Out(Vec::new());
        due.into_iter().for_each(|mut due| bag.item(&mut due));
        self.pack(&mut bag);
        match bag {
            Bag::Out(data) => data,
            Bag::In(_) => Vec::new(),
        }
    }

    /// The Wii of a state, with what is not in it from this one. `None` if it is damaged.
    pub fn load(&self, data: &[u8]) -> Option<(Self, [u64; 2])> {
        let (mut new, mut due) = (Self::default(), [0; 2]);
        new.ios.title = self.ios.title;
        new.ios.partitions.clone_from(&self.ios.partitions);
        new.ios.nand.follow(&self.ios.nand);
        let mut bag = Bag::In(Some(data));
        bag.item(&mut due);
        new.pack(&mut bag);
        matches!(bag, Bag::In(Some([]))).then_some((new, due))
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
