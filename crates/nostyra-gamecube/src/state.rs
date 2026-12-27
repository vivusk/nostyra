//! Saved states: the whole machine, the same on every platform and with or without
//! translated code. What the graphics chip has drawn is kept beside it, see
//! `gpu::Gpu::pictures`.

use nostyra_core_kit::state_codec::{StateCodec, StateItem};
use nostyra_core_kit::state_fields;
use nostyra_core_kit::SavedState;

use crate::bus::CACHE_BYTES;
use crate::card::Card;
use crate::console::Console;
use crate::cpu::Cpu;
use crate::gx::Gx;
use crate::model::Model;
#[cfg(test)]
use crate::model::RAM_BYTES;

/// The tag, the version, and a word that other cores use.
const HEADER: usize = 16;
const MOST_COMMANDS: u32 = 16 << 20;
const MOST_COPIES: u32 = 1 << 16;
const COPY_BYTES: u32 = 12;
const WII_LENGTH: usize = 4;

/// The first fields of a state: whose it is, and how long the parts are that have no fixed
/// size.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Head {
    game: [u8; 8],
    commands: u32,
    copies: u32,
    cards: [u32; 2],
}

state_fields!(Head: game, commands, copies, cards);

impl Head {
    fn bytes(&self) -> usize {
        self.commands as usize
            + (self.copies * COPY_BYTES) as usize
            + self
                .cards
                .iter()
                .map(|&bytes| bytes as usize)
                .sum::<usize>()
    }

    fn is_possible(&self) -> bool {
        self.commands <= MOST_COMMANDS
            && self.copies <= MOST_COPIES
            && self
                .cards
                .iter()
                .all(|&bytes| bytes == 0 || Card::has_size(bytes as usize))
    }
}

impl StateItem for Cpu {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for register in self.ps.iter_mut().flatten() {
            let mut bits = register.to_bits();
            codec.item(&mut bits);
            *register = f64::from_bits(bits);
        }
        for word in [
            &mut self.pc,
            &mut self.lr,
            &mut self.ctr,
            &mut self.msr,
            &mut self.fpscr,
            &mut self.srr0,
            &mut self.srr1,
            &mut self.dar,
            &mut self.dsisr,
            &mut self.reserved,
            &mut self.pipe_bytes,
        ] {
            codec.item(word);
        }
        codec.item(&mut self.gpr);
        codec.item(&mut self.gqr);
        codec.item(&mut self.sr);
        codec.item(&mut self.cr);
        for byte in [
            &mut self.ca,
            &mut self.so,
            &mut self.ov,
            &mut self.string_bytes,
        ] {
            codec.item(byte);
        }
        // What has left the pipe may differ between ways of running.
        self.pipe_bytes &= 31;
        self.pipe[self.pipe_bytes as usize..].fill(0);
        codec.item(&mut self.pipe);
        codec.item(&mut self.slice);
        codec.item(&mut *self.spr);
        // Damaged files must not have more than a flag's bits.
        self.cr = self.cr.map(|field| field & 15);
        (self.ca, self.so, self.ov) = (self.ca & 1, self.so & 1, self.ov & 1);
    }
}

impl StateItem for Gx {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.item(&mut self.cp);
        codec.item(&mut self.bp);
        for word in &mut self.xf {
            codec.item(word);
        }
        for number in self.tev.iter_mut().flatten() {
            let mut bits = number.to_bits();
            codec.item(&mut bits);
            *number = f32::from_bits(bits);
        }
        self.sync_stream(codec);
    }
}

impl SavedState for Console {
    const VERSION: u32 = 1;
    const MAX_BATTERY_RAM: usize = 0;

    fn tag(&self) -> [u8; 8] {
        match self.hw.model {
            Model::GameCube => *b"NOSTGCUB",
            Model::Wii => *b"NOSTYWII",
        }
    }

    fn battery_ram_size(&self) -> usize {
        0
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, _: usize) {
        let mut head = self.head();
        codec.item(&mut head);
        if codec.is_loading() {
            self.forget_everything();
        }
        self.gx.make_room(head.commands);
        codec.item(&mut self.cpu);
        self.sync_time(codec);
        codec.bytes(&mut self.ram);
        codec.bytes(&mut self.cache);
        codec.item(&mut self.hw);
        codec.item(&mut self.gx);
        self.gx.recorder.sync(codec, head.copies);
        codec.item(&mut self.dsp);
        codec.item(&mut self.stream);
        self.exi.sync(codec, head.cards);
        if self.wii.is_some() {
            self.sync_wii(codec);
        }
        if codec.is_loading() {
            self.bring_into_range();
        }
    }

    /// Unlike in the shared one, the size follows from the state itself.
    fn load_state(&mut self, buffer: &[u8]) -> bool {
        let Some((header, fields)) = buffer.split_first_chunk::<HEADER>() else {
            return false;
        };
        if header[..8] != self.tag() || header[8..12] != Self::VERSION.to_le_bytes() {
            return false;
        }
        let (mut head, own) = (Head::default(), self.head());
        let mut codec = StateCodec::load(fields, 0, Self::VERSION);
        codec.item(&mut head);
        let own_wii = self.wii_state().map_or(0, |state| state.len());
        let wanted = self.state_size() - own_wii - own.bytes() + head.bytes();
        if codec.position() > fields.len()
            || head.game != own.game
            || !head.is_possible()
            || buffer.len() < wanted
        {
            return false;
        }
        // The Wii's part comes last, behind its length.
        let new = match &self.wii {
            Some(wii) => {
                let bytes = buffer[wanted - WII_LENGTH..].first_chunk();
                let bytes = bytes.map_or(0, |bytes| u32::from_le_bytes(*bytes));
                let part = buffer.get(wanted..wanted.saturating_add(bytes as usize));
                let Some(new) = part.and_then(|part| wii.load(part)) else {
                    return false;
                };
                Some(new)
            }
            None => None,
        };
        self.sync_state(&mut StateCodec::load(buffer, HEADER, Self::VERSION), 0);
        if let Some((wii, due)) = new {
            self.wii = Some(Box::new(wii));
            self.set_wii_due(due);
            self.bring_into_range();
        }
        true
    }
}

impl Console {
    fn wii_state(&mut self) -> Option<Vec<u8>> {
        let due = self.wii_due();
        Some(self.wii.as_mut()?.save(due))
    }

    /// Writes the Wii's part, or passes over it: `load_state` has read it already.
    fn sync_wii(&mut self, codec: &mut StateCodec<'_>) {
        if codec.is_loading() {
            return;
        }
        let mut state = self.wii_state().unwrap_or_default();
        codec.item(&mut (state.len() as u32));
        codec.bytes(&mut state);
    }

    fn head(&self) -> Head {
        debug_assert_eq!(
            (self.ram.len(), self.cache.len()),
            (self.hw.model.memory_bytes(), CACHE_BYTES)
        );
        let (commands, copies) = self.gx.lengths();
        let card = |card: &Option<Card>| card.as_ref().map_or(0, |card| card.data().len() as u32);
        Head {
            game: self.game,
            commands,
            copies,
            cards: [card(&self.exi.cards[0]), card(&self.exi.cards[1])],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::EFB_WIDTH;

    /// Counts in memory without an end.
    const PROGRAM: [u32; 4] = [
        0x3863_0001, // addi r3, r3, 1
        0x9060_2000, // stw r3, 0x2000(0)
        0x3884_0007, // addi r4, r4, 7
        0x4BFF_FFF4, // back
    ];

    fn console() -> Console {
        let mut console = Console::new();
        for (i, word) in PROGRAM.iter().enumerate() {
            console.ram[0x1000 + i * 4..][..4].copy_from_slice(&word.to_be_bytes());
        }
        console.cpu.pc = 0x1000;
        console.game = *b"TESTGAME";
        console
    }

    fn save(console: &mut Console) -> Vec<u8> {
        let mut state = vec![0; console.state_size()];
        assert!(console.save_state(&mut state));
        state
    }

    /// What each version saves. Once a version is released its number stays: a changed one means
    /// that states of players can no longer be read.
    const LAYOUTS: [u64; Console::VERSION as usize] = [0xD916_3098_DFFB_C0C1];

    #[test]
    fn released_versions_keep_their_layout() {
        for (version, layout) in (1..).zip(LAYOUTS) {
            let mut console = console();
            console.exi.cards = [0, 1].map(|slot| Some(Card::formatted(slot, false)));
            console.gx.make_room(77);
            let mut codec = StateCodec::describe(version);
            console.sync_state(&mut codec, 0);
            assert_eq!(codec.fingerprint(), layout, "{:#X}", codec.fingerprint());
        }
    }

    #[test]
    fn a_machine_goes_on_from_its_state() {
        let mut first = console();
        first.exi.cards[1] = Some(Card::formatted(1, false));
        first.gx.make_room(77);
        first.gx.recorder.on = true;
        first.gx.bp[0x4A] = EFB_WIDTH - 1;
        let mut ram = std::mem::take(&mut first.ram);
        first.gx.copy_frame(0, &mut ram);
        first.ram = ram;
        first.run_slice();
        let state = save(&mut first);

        let mut second = console();
        assert!(second.load_state(&state));
        assert!(second.exi.cards[0].is_none());
        assert_eq!(second.gx.lengths(), (77, 1));
        assert!(save(&mut second) == state);
        for console in [&mut first, &mut second] {
            for _ in 0..3 {
                console.run_slice();
            }
        }
        assert!(save(&mut first) == save(&mut second));
        assert_ne!(first.cpu.gpr[3], 0);
    }

    #[test]
    fn foreign_and_cut_states_change_nothing() {
        let mut first = console();
        first.run_slice();
        let state = save(&mut first);
        let mut second = console();
        let before = save(&mut second);
        let mut other_game = state.clone();
        other_game[HEADER] ^= 1;
        let mut long = state.clone();
        long[HEADER + 8..HEADER + 12].fill(0xFF);
        for bad in [&state[..state.len() - 1], &state[..30], &other_game, &long] {
            assert!(!second.load_state(bad));
        }
        assert!(save(&mut second) == before);
    }

    #[test]
    fn damaged_states_neither_break_nor_stop_the_machine() {
        let mut first = console();
        first.run_slice();
        let state = save(&mut first);
        let mut random = 1u32;
        let mut next = || {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            random >> 8
        };
        // Everything but the two big memories.
        let memories = state.len() - RAM_BYTES - 16 * 1024 * 1024;
        for _ in 0..12 {
            let mut bad = state.clone();
            for _ in 0..memories / 40 {
                let at = HEADER + 24 + next() as usize % (memories - HEADER - 24);
                let at = if at < 2048 { at } else { at + RAM_BYTES };
                if at < bad.len() {
                    bad[at] = next() as u8;
                }
            }
            let mut second = console();
            assert!(second.load_state(&bad));
            for _ in 0..50 {
                second.run_slice();
            }
        }
    }
}
