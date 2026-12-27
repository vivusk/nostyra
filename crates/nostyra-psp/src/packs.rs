//! The packs of a film: a program stream as in ITU-T H.222.0, in which every pack has 2048
//! bytes. Pictures and sound are cut into them wherever a pack ends. Readers put them together
//! again.
//!
//! How sound is packed is not in a public document. All 77 films of a game have it like this:
//! four bytes before it in each packet, of which the first is the number of the channel; and
//! pieces with a head of 8 bytes, which begins with 0F D0 and has the size of the rest in the
//! last 10 bits of the next two, in units of 8 bytes and less one. The 3 bits before are the
//! number of sides. The rest is a block of ATRAC3+.

use nostyra_core_kit::StateCodec;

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

impl Kind {
    fn most(self) -> usize {
        match self {
            Self::Picture => MOST_PICTURE,
            Self::Sound => MOST_SOUND,
        }
    }
}

/// How far a stream is read.
#[derive(Clone, Default, Debug)]
pub struct Reader {
    /// The number of the next pack, and how many bytes of the stream in it are done.
    pub pack: u32,
    done: u32,
    /// What there is of the next unit, or the last bytes, which may belong to its beginning.
    kept: Vec<u8>,
    has_start: bool,
    /// One more than the pack that the end of it is from, and the times there. 0 if there
    /// are none.
    from: u32,
    from_times: [u64; 2],
    /// When the unit that is kept is shown and decoded.
    times: [u64; 2],
    /// One more than the pack in which the last unit began.
    begun: u32,
    /// When the next unit is decoded if it does not say so itself, and how much later units
    /// are shown.
    time: u64,
    delay: u64,
}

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

/// Whether a piece of sound has one side only, and the block in it.
pub fn block(sound: &[u8]) -> Option<(bool, &[u8])> {
    match sound {
        [0x0F, 0xD0, sides, _, _, _, _, _, block @ ..] => Some((sides >> 2 & 7 == 1, block)),
        _ => None,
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
    pub fn new(pack: u32) -> Self {
        Self {
            pack,
            ..Self::default()
        }
    }

    pub fn sync(&mut self, codec: &mut StateCodec<'_>, kind: Kind) {
        codec.field("pack", &mut self.pack);
        codec.field("done", &mut self.done);
        let mut size = self.kept.len() as u32;
        codec.field("size", &mut size);
        // A state always has the same size.
        self.kept.resize(kind.most(), 0);
        codec.bytes(&mut self.kept);
        self.kept.truncate(size as usize);
        codec.field("has_start", &mut self.has_start);
        codec.field("from", &mut self.from);
        codec.field("from_times", &mut self.from_times);
        codec.field("times", &mut self.times);
        codec.field("begun", &mut self.begun);
        codec.field("time", &mut self.time);
        codec.field("delay", &mut self.delay);
    }

    /// The next unit. `None` if the packs before `last` do not have all of it, unless nothing
    /// comes after them. These packs are not needed again then. `read` gives the pack with a
    /// number.
    pub fn next(
        &mut self,
        (kind, channel): (Kind, u8),
        last: u32,
        is_over: bool,
        mut read: impl FnMut(u32) -> Vec<u8>,
    ) -> Option<Unit> {
        let most = kind.most();
        let mut bytes = std::mem::take(&mut self.kept);
        let kept = bytes.len();
        let mut places = vec![Place {
            start: 0,
            pack: self.from.wrapping_sub(1),
            done: 0,
            times: (self.from != 0).then_some(self.from_times),
        }];
        let place = |places: &[Place], at: usize| {
            let after = places.iter().position(|place| place.start > at);
            after.unwrap_or(places.len()) - 1
        };
        // A unit that is kept begins with what is kept.
        let mut start = std::mem::take(&mut self.has_start).then_some(0);
        let mut stop = None;
        for pack in self.pack..last {
            let from = bytes.len().saturating_sub(3);
            let before = if pack == self.pack { self.done } else { 0 };
            let mut done = 0;
            for part in parts(&read(pack), kind, channel) {
                let size = part.bytes.len() as u32;
                let skipped = before.saturating_sub(done).min(size);
                if skipped < size {
                    places.push(Place {
                        start: bytes.len(),
                        pack,
                        done: done + skipped,
                        times: part.times,
                    });
                }
                bytes.extend_from_slice(&part.bytes[skipped as usize..]);
                done += size;
            }
            if start.is_none() {
                start = begin(kind, &bytes, from);
                if let Some(start) = start {
                    self.times = self.times(kind, &places[place(&places, start)]);
                }
            }
            stop = start.and_then(|start| end(kind, &bytes, start, from));
            // It has an end, even if that is not where it should be.
            if stop.is_some() || bytes.len() - start.unwrap_or(0) > most {
                stop = stop.or(Some(bytes.len()));
                break;
            }
        }
        match stop {
            // The next one begins at the end of what was kept.
            Some(stop) if stop < kept => self.kept = bytes[stop..kept].to_vec(),
            Some(stop) => {
                let place = &places[place(&places, stop)];
                (self.pack, self.done) = if stop < bytes.len() {
                    (place.pack, place.done + (stop - place.start) as u32)
                } else {
                    (place.pack.wrapping_add(1).max(self.pack), 0)
                };
                self.from = 0;
            }
            None => {
                (self.pack, self.done) = (self.pack.max(last), 0);
                if let [.., place] = &places[1..] {
                    self.from = if place.times.is_some() {
                        place.pack + 1
                    } else {
                        0
                    };
                    self.from_times = place.times.unwrap_or_default();
                }
                if !is_over || kind == Kind::Sound {
                    let from = start.unwrap_or(bytes.len().saturating_sub(3));
                    (self.kept, self.has_start) = (bytes.split_off(from), start.is_some());
                    return None;
                }
            }
        }
        let start = start?;
        bytes.truncate(stop.unwrap_or(bytes.len()).min(start + most));
        let [time, decoded] = self.times;
        Some(Unit {
            bytes: bytes.split_off(start),
            time,
            decoded,
        })
    }

    /// When a unit is shown and decoded that begins in this place.
    fn times(&mut self, kind: Kind, place: &Place) -> [u64; 2] {
        // Those of a packet belong to the first unit that begins there.
        let number = place.pack.wrapping_add(1);
        let own = place.times.filter(|_| self.begun != number);
        self.begun = number;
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
