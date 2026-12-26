//! The packs of a film: a program stream as in ITU-T H.222.0, in which every pack has 2048
//! bytes. Pictures and sound are cut into them wherever a pack ends. Readers put them together
//! again, and remember no more than where they are.

use nostyra_core_kit::state_fields;

pub const PACK: usize = 2048;
/// More than a picture has at this size after A.3.1 of H.264 (384 * 510 / 2 bytes).
pub const MOST_PICTURE: usize = 96 << 10;
/// What programs have for a piece of sound, as the system tells them.
pub const MOST_SOUND: usize = 2112;
/// Between two pictures, in 1/90,000 seconds: there are 30,000 / 1001 in a second.
const PICTURE_TIME: u64 = 3003;
/// 2048 samples of 44,100 per second.
const SOUND_TIME: u64 = 4180;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Kind {
    #[default]
    Picture,
    Sound,
}

/// Where the next unit of a stream begins.
#[derive(Clone, Copy, Default, Debug)]
pub struct Reader {
    /// The number of the pack, and how many bytes of the stream in it are done.
    pub pack: u32,
    pub done: u32,
    /// One more than the pack in which the last unit began.
    begun: u32,
    /// When the next unit is decoded if it does not say so itself, and how much later units
    /// are shown.
    time: u64,
    delay: u64,
}

state_fields!(Reader: pack, done, begun, time, delay);

/// A picture, or a piece of sound with its head.
#[derive(Default, Debug)]
pub struct Unit {
    pub bytes: Vec<u8>,
    /// When it is shown or heard.
    pub time: u64,
    /// When it is decoded.
    pub decoded: u64,
}

/// What a pack has of one stream.
struct Part<'a> {
    /// When the first unit that begins here is shown and decoded.
    times: Option<[u64; 2]>,
    bytes: &'a [u8],
}

/// 33 bits with marks between them (2.4.3.7).
fn time(bytes: &[u8]) -> Option<u64> {
    let bytes: &[u8; 5] = bytes.first_chunk()?;
    let [a, b, c, d, e] = bytes.map(u64::from);
    Some((a >> 1 & 7) << 30 | b << 22 | (c >> 1) << 15 | d << 7 | e >> 1)
}

/// The packets of one stream in a pack (2.4.3.6, 2.5.3.3).
fn parts(pack: &[u8], kind: Kind, channel: u8) -> Vec<Part<'_>> {
    const PACK_HEAD: usize = 14;
    let mut parts = Vec::new();
    if !pack.starts_with(&[0, 0, 1, 0xBA]) || pack.len() < PACK_HEAD {
        return parts;
    }
    let filling = usize::from(pack[PACK_HEAD - 1] & 7);
    let mut rest = pack.get(PACK_HEAD + filling..).unwrap_or_default();
    while let [0, 0, 1, stream, high, low, after @ ..] = rest {
        let size = usize::from(*high) << 8 | usize::from(*low);
        let (packet, others) = after.split_at(size.min(after.len()));
        rest = others;
        let is_ours = match kind {
            Kind::Picture => *stream == 0xE0 | channel & 15,
            Kind::Sound => *stream == 0xBD,
        };
        let [_, flags, head, content @ ..] = packet else {
            continue;
        };
        let head = usize::from(*head);
        if !is_ours || head > content.len() {
            continue;
        }
        let (head, mut bytes) = content.split_at(head);
        if kind == Kind::Sound {
            // The number of the channel, and where the first piece begins.
            match bytes {
                [number, _, _, _, sound @ ..] if *number == channel => bytes = sound,
                _ => continue,
            }
        }
        let shown = time(head).filter(|_| flags & 0x80 != 0);
        let decoded = head.get(5..).and_then(time).filter(|_| flags & 0x40 != 0);
        let times = shown.map(|shown| [shown, decoded.unwrap_or(shown)]);
        parts.push(Part { times, bytes });
    }
    parts
}

/// Where a unit begins, not before `from`.
fn begin(kind: Kind, bytes: &[u8], from: usize) -> Option<usize> {
    let find = |mark: &[u8]| {
        let mut windows = bytes.get(from..)?.windows(mark.len());
        windows.position(|window| window == mark)
    };
    match kind {
        Kind::Picture => {
            // A delimiter, often with one more zero.
            let at = from + find(&[0, 0, 1, 9])?;
            Some(at - usize::from(at > 0 && bytes[at - 1] == 0))
        }
        Kind::Sound => Some(from + find(&[0x0F, 0xD0])?),
    }
}

/// Where the unit ends that begins at `start`, if that is known. Nothing begins between that
/// one and `from`.
fn end(kind: Kind, bytes: &[u8], start: usize, from: usize) -> Option<usize> {
    match kind {
        Kind::Picture => begin(kind, bytes, from.max(start + 5)),
        Kind::Sound => {
            let head = bytes[start..].first_chunk::<4>()?;
            let size = usize::from(head[2] & 3) << 8 | usize::from(head[3]);
            Some(start + 8 + 8 * (size + 1)).filter(|&end| end <= bytes.len())
        }
    }
}

/// A part of a pack in what a reader has put together.
struct Place {
    start: usize,
    pack: u32,
    /// How much was before it in the pack.
    done: u32,
    times: Option<[u64; 2]>,
}

impl Reader {
    /// The next unit. `None` if the packs before `last` do not have all of it, unless nothing
    /// comes after them. `read` gives the pack with a number.
    pub fn next(
        &mut self,
        (kind, channel): (Kind, u8),
        last: u32,
        is_over: bool,
        mut read: impl FnMut(u32) -> Vec<u8>,
    ) -> Option<Unit> {
        let most = match kind {
            Kind::Picture => MOST_PICTURE,
            Kind::Sound => MOST_SOUND,
        };
        let mut bytes = Vec::new();
        let mut places: Vec<Place> = Vec::new();
        let (mut start, mut stop) = (None, None);
        for pack in self.pack..last {
            let from = bytes.len().saturating_sub(3);
            let mut done = 0;
            for part in parts(&read(pack), kind, channel) {
                let size = part.bytes.len() as u32;
                let before = if pack == self.pack { self.done } else { 0 };
                let skipped = before.saturating_sub(done).min(size);
                places.push(Place {
                    start: bytes.len(),
                    pack,
                    done: done + skipped,
                    times: part.times,
                });
                bytes.extend_from_slice(&part.bytes[skipped as usize..]);
                done += size;
            }
            start = start.or_else(|| begin(kind, &bytes, from));
            stop = start.and_then(|start| end(kind, &bytes, start, from));
            // It has an end, even if that is not where it should be.
            if stop.is_some() || bytes.len() - start.unwrap_or(0) > most {
                stop = stop.or(Some(bytes.len()));
                break;
            }
        }
        if stop.is_none() && !is_over {
            return None;
        }
        let stop = stop.unwrap_or(bytes.len());
        let place = |at: usize| places.iter().rev().find(|place| place.start <= at);
        (self.pack, self.done) = match place(stop) {
            Some(place) if stop < bytes.len() => {
                (place.pack, place.done + (stop - place.start) as u32)
            }
            Some(place) => (place.pack + 1, 0),
            None => (last, 0),
        };
        let start = start?;
        let place = place(start)?;
        let [time, decoded] = self.times(kind, place);
        bytes.truncate(stop.min(start + most));
        Some(Unit {
            bytes: bytes.split_off(start),
            time,
            decoded,
        })
    }

    /// When a unit is shown and decoded that begins in this place.
    fn times(&mut self, kind: Kind, place: &Place) -> [u64; 2] {
        // Those of a packet belong to the first unit that begins there.
        let own = place.times.filter(|_| self.begun != place.pack + 1);
        self.begun = place.pack + 1;
        let times = own.unwrap_or([self.time.saturating_add(self.delay), self.time]);
        if own.is_some() {
            // It is longer for a picture that others are shown before.
            let delay = times[0].saturating_sub(times[1]);
            self.delay = if self.delay == 0 {
                delay
            } else {
                self.delay.min(delay)
            };
        }
        let step = match kind {
            Kind::Picture => PICTURE_TIME,
            Kind::Sound => SOUND_TIME,
        };
        self.time = times[1].saturating_add(step);
        times
    }
}
