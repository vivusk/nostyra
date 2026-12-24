//! Files say nothing about the kind of cartridge, but the program inside does: it touches the
//! addresses that switch its banks.
//!
//! What each kind does is taken from descriptions of the hardware:
//! - Kevin Horton, "Mostly Inclusive Atari 2600 Mapper / Selected Hardware Document" (2012),
//!   for F8, F6, F4, FE, E0, 3F, FA, E7, F0, CV, UA, 3E, 0840, SB and EF
//! - the pages about bank switching of "Dr Boo's Woodgrain Wizadry" (sic) for WD, DF, BF, the other
//!   addresses of UA, and the marks that newer programs carry
//! - US patent 4,644,495 for the chip in Pitfall II
//!
//! The rules here follow from that and from how a program has to use such a cartridge.

use super::evidence::{
    calls, contains, count, stores_to, touches, uses, Evidence, ABSOLUTE, INDEXED, STORES,
};
use super::Scheme;

const KIB: usize = 1024;

/// What is known about a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Known(Scheme),
    /// Not enough to be sure, the most likely one first: the game has to show that it runs.
    /// None at all if no kind that this core knows fits.
    Guesses(Vec<Scheme>),
}

const UNKNOWN: Verdict = Verdict::Guesses(Vec::new());

/// Kinds with what speaks for them.
#[derive(Default)]
struct Candidates(Vec<(Scheme, Evidence)>);

impl Candidates {
    fn add(&mut self, scheme: Scheme, evidence: Evidence) {
        if evidence.is_any() {
            self.0.push((scheme, evidence));
        }
    }

    /// `usual` are the kinds to try if nothing else fits.
    fn verdict(mut self, usual: &[Scheme]) -> Verdict {
        (self.0).sort_by(|(_, a), (_, b)| b.weight().total_cmp(&a.weight()));
        match self.0.first() {
            Some(&(scheme, evidence)) if evidence.is_sure() => Verdict::Known(scheme),
            _ => {
                let mut schemes: Vec<_> = self.0.iter().map(|&(scheme, _)| scheme).collect();
                schemes.extend(usual.iter().filter(|usual| {
                    let known = self.0.iter().any(|(scheme, _)| scheme == *usual);
                    !known
                }));
                Verdict::Guesses(schemes)
            }
        }
    }
}

pub fn detect(rom: &[u8]) -> Verdict {
    use Scheme::*;

    if has_processor(rom) || contains(rom, b"TJ3E") {
        // The mark is that of 3E+, whose four parts this core does not have.
        return UNKNOWN;
    }
    let ram = has_ram(rom, 0x80);
    let mut candidates = Candidates::default();
    match rom.len() {
        0x800 | 0x1000 if is_commavid(rom) => return Verdict::Known(Cv),
        0x1000 if ram && count(rom, STORES, |at| (0x1000..0x1080).contains(&at)) > 0 => {
            return Verdict::Known(PlainRam);
        }
        0x800 | 0x1000 => return Verdict::Known(Plain),
        0x2000 => return detect_8k(rom, ram),
        // The graphics are 2 KiB; what follows is of no use.
        0x2800..=0x2900 => return Verdict::Guesses(vec![Dpc]),
        0x3000 => {
            candidates.add(Fa, touches(rom, 0x1FF8, 0x1FFA));
            return candidates.verdict(&[Fa]);
        }
        0x4000 => {
            candidates.add(F6 { ram }, touches(rom, 0x1FF6, 0x1FF9));
            candidates.add(E7, touches(rom, 0x1FE0, 0x1FEB));
            add_tigervision(&mut candidates, rom);
            return candidates.verdict(&[F6 { ram }]);
        }
        0x8000 => {
            candidates.add(F4 { ram }, touches(rom, 0x1FF4, 0x1FFB));
            add_tigervision(&mut candidates, rom);
            return candidates.verdict(&[F4 { ram }]);
        }
        0x1_0000 if contains(rom, b"EFSC") => return Verdict::Known(Ef { ram: true }),
        0x1_0000 => {
            candidates.add(Ef { ram }, touches(rom, 0x1FE0, 0x1FEF));
            candidates.add(Megaboy, touches(rom, 0x1FF0, 0x1FF0));
        }
        0x2_0000 => {
            candidates.add(Df { ram }, touches(rom, 0x1FC0, 0x1FDF));
            candidates.add(Superbank, touches(rom, 0x800, 0x81F));
        }
        0x4_0000 if contains(rom, b"BFBF") => return Verdict::Known(Bf { ram }),
        0x4_0000 => {
            candidates.add(Bf { ram }, touches(rom, 0x1F80, 0x1FBF));
            candidates.add(Superbank, touches(rom, 0x800, 0x83F));
        }
        size if size.is_multiple_of(0x800) && size <= 512 * KIB => {}
        _ => return UNKNOWN,
    }
    if rom.len() > 0x2000 {
        add_tigervision(&mut candidates, rom);
    }
    candidates.verdict(&[])
}

fn detect_8k(rom: &[u8], ram: bool) -> Verdict {
    use Scheme::*;

    let mut candidates = Candidates::default();
    candidates.add(F8 { ram }, touches(rom, 0x1FF8, 0x1FF9));
    candidates.add(E0, touches(rom, 0x1FE0, 0x1FF7));
    add_tigervision(&mut candidates, rom);
    // Each bank has an address of its own, and a game needs both.
    let both = |first: u16, second: u16| {
        let all = [ABSOLUTE, INDEXED].concat();
        uses(rom, &all, first, first).weaker(uses(rom, &all, second, second))
    };
    candidates.add(Econo, both(0x800, 0x840));
    // With the addresses of the Brazilian cartridges.
    let ua = both(0x220, 0x240)
        .stronger(both(0x2A0, 0x2C0))
        .stronger(both(0xFA0, 0xFC0));
    // Or with an index that reaches both. A program has no other reason to go there: TIA,
    // which shows up at these addresses as well, is in the zero page.
    candidates.add(Ua, ua.stronger(uses(rom, INDEXED, 0x200, 0x220)));
    candidates.add(Wickstead, switches_and_leaves(rom));
    // Every call goes to one half of the program or the other. Many programs for F8 do that,
    // too, so it counts only for lack of anything else.
    let calls = calls(rom, 0xD).weaker(calls(rom, 0xF));
    if candidates.0.is_empty() && calls.is_sure() {
        return Verdict::Known(Fe);
    }
    let usual = [Fe, F8 { ram }];
    candidates.verdict(if calls.is_any() { &usual } else { &usual[1..] })
}

/// Stores to `$3F` select a bank, those to `$3E` RAM.
fn add_tigervision(candidates: &mut Candidates, rom: &[u8]) {
    let (banks, ram) = (stores_to(rom, 0x3F), stores_to(rom, 0x3E));
    if ram.found as f64 > 2.0 * ram.expected {
        candidates.add(Scheme::TigerRam, banks);
    }
    candidates.add(Scheme::Tiger, banks);
}

/// Wickstead Design's cartridges change all four parts of the program at once when `$30` to
/// `$3F` is read, also the part with the instruction that does it: a jump has to come next.
fn switches_and_leaves(rom: &[u8]) -> Evidence {
    const READS: [u8; 4] = [0x24, 0xA4, 0xA5, 0xA6];
    const LEAVES: [u8; 3] = [0x4C, 0x60, 0x6C];
    let found = rom
        .windows(3)
        .filter(|code| READS.contains(&code[0]) && code[1] >> 4 == 3 && LEAVES.contains(&code[2]));
    let odds = 4.0 / 256.0 * 16.0 / 256.0 * 3.0 / 256.0;
    Evidence::new(rom, found.count(), odds)
}

/// Whether `size` bytes of RAM are in front of every bank: files then have the same twice
/// there, once for the addresses to write to and once for those to read from.
fn has_ram(rom: &[u8], size: usize) -> bool {
    let mut banks = rom.as_chunks::<{ 4 * KIB }>().0.iter();
    let twice = rom.len() >= 4 * KIB
        && banks.all(|bank| {
            let (write, read) = bank[..2 * size].split_at(size);
            write == read
        });
    // Nothing but filling could also be the end of the program.
    let filled = rom.as_chunks::<{ 4 * KIB }>().0.iter().all(|bank| {
        let bytes = &bank[..2 * size];
        bytes.iter().all(|&byte| byte == bytes[0])
    });
    let area = 0x1000..0x1000 + size as u16;
    twice && (!filled || count(rom, STORES, |address| area.contains(&address)) > 0)
}

/// Cartridges with an ARM processor, which this core does not have (DPC+, CDF, BUS and some
/// more): its program comes first in the file. Most ARM instructions run always, which is
/// what the highest four bits of each say, the last ones in the file: 1110.
fn has_processor(rom: &[u8]) -> bool {
    let words = rom[..rom.len().min(KIB)].as_chunks::<4>().0;
    // Filling is not a program.
    let different = || words.windows(2).filter(|pair| pair[0] != pair[1]);
    let count = different().count();
    let always = different().filter(|pair| pair[0][3] >> 4 == 0xE).count();
    rom.len() > 16 * KIB && count > 64 && always * 2 > count
}

/// Commavid's games clear or fill the RAM with stores to where it is written, and nothing of
/// the program is there.
fn is_commavid(rom: &[u8]) -> bool {
    let rom = &rom[rom.len() - 0x800..];
    let base = |at: u16| (0x13FF..=0x1700).contains(&at);
    count(rom, &[0x99, 0x9D], base) > 0
        && count(rom, STORES, |at| (0x1000..0x13FF).contains(&at)) == 0
        && count(rom, &[0x20, 0x4C], |at| (0x1000..0x1800).contains(&at)) == 0
}
