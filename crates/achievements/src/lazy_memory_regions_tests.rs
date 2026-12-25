//! The lazy build policy: wait for memory, give up after the budget, follow changes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::*;

const SNES: u32 = 3;

/// SYSTEM_RAM lookup that appears from frame `from` on.
struct LateRam {
    ram: Vec<u8>,
    frame: Cell<u32>,
    from: u32,
}

impl LateRam {
    fn new(from: u32, fill: u8) -> Self {
        Self {
            ram: vec![fill; 0x2_0000],
            frame: Cell::new(0),
            from,
        }
    }

    fn lookup(&self, id: u32) -> Option<(*mut u8, usize)> {
        (id == 2 && self.frame.get() >= self.from)
            .then(|| (self.ram.as_ptr().cast_mut(), self.ram.len()))
    }
}

fn first_byte(lazy: &LazyMemoryRegions) -> Option<u8> {
    let mut b = [0u8; 1];
    (lazy.read(0, &mut b) == 1).then_some(b[0])
}

#[test]
fn waits_until_the_core_exposes_memory() {
    let late = LateRam::new(2, 0x5A);
    let mut lazy = LazyMemoryRegions::new(SNES);
    late.frame.set(1);
    assert_eq!(
        lazy.after_real_frame(None, &|id| late.lookup(id)),
        RegionStatus::Waiting
    );
    assert_eq!(first_byte(&lazy), None);
    late.frame.set(2);
    assert_eq!(
        lazy.after_real_frame(None, &|id| late.lookup(id)),
        RegionStatus::Ready
    );
    assert_eq!(first_byte(&lazy), Some(0x5A));
    assert_eq!(
        lazy.after_real_frame(None, &|id| late.lookup(id)),
        RegionStatus::Ready
    );
}

#[test]
fn gives_up_after_the_empty_frame_budget_until_reset() {
    let mut lazy = LazyMemoryRegions::new(SNES);
    for _ in 1..MAX_EMPTY_FRAMES {
        assert_eq!(
            lazy.after_real_frame(None, &|_| None),
            RegionStatus::Waiting
        );
    }
    assert_eq!(
        lazy.after_real_frame(None, &|_| None),
        RegionStatus::Unavailable
    );
    let late = LateRam::new(0, 1);
    assert_eq!(
        lazy.after_real_frame(None, &|id| late.lookup(id)),
        RegionStatus::Unavailable
    );
    lazy.reset();
    assert_eq!(
        lazy.after_real_frame(None, &|id| late.lookup(id)),
        RegionStatus::Ready
    );
}

#[test]
fn moved_buffer_is_followed_on_the_next_frame() {
    let (a, b) = (LateRam::new(0, 0xAA), LateRam::new(0, 0xBB));
    let mut lazy = LazyMemoryRegions::new(SNES);
    assert_eq!(
        lazy.after_real_frame(None, &|id| a.lookup(id)),
        RegionStatus::Ready
    );
    assert_eq!(first_byte(&lazy), Some(0xAA));
    assert_eq!(
        lazy.after_real_frame(None, &|id| b.lookup(id)),
        RegionStatus::Ready
    );
    assert_eq!(first_byte(&lazy), Some(0xBB));
}

#[test]
fn map_sent_during_a_frame_replaces_the_fallback() {
    use libretro_host::MemoryMapSnapshot;
    let mut ram = vec![0x77u8; 0x8000];
    let late = LateRam::new(0, 0x11);
    let mut lazy = LazyMemoryRegions::new(SNES);
    assert_eq!(
        lazy.after_real_frame(None, &|id| late.lookup(id)),
        RegionStatus::Ready
    );
    assert_eq!(lazy.regions().and_then(MemoryRegions::generation), None);
    let desc = libretro_host::RetroMemoryDescriptor {
        flags: 0,
        ptr: ram.as_mut_ptr().cast(),
        offset: 0,
        start: 0x7E_0000,
        select: 0,
        disconnect: 0,
        len: ram.len(),
        addrspace: std::ptr::null(),
    };
    let maps = MemoryMapSnapshot::from_parts(vec![desc], 1);
    assert_eq!(
        lazy.after_real_frame(Some(&maps), &|id| late.lookup(id)),
        RegionStatus::Ready
    );
    assert_eq!(lazy.regions().and_then(MemoryRegions::generation), Some(1));
    assert_eq!(first_byte(&lazy), Some(0x77));
}

/// Memory of a core that has not finished its work: a byte is only right once it was asked for.
struct Unfinished {
    ram: Rc<[Cell<u8>]>,
    asked: Rc<RefCell<Vec<(u32, usize, usize)>>>,
}

const N64: u32 = 2;
const HALF: usize = 0x40_0000;

/// Two blocks in the RetroAchievements layout, one in the core.
fn unfinished() -> (LazyMemoryRegions, Unfinished) {
    let ram: Rc<[Cell<u8>]> = vec![Cell::new(0xEE); 2 * HALF].into();
    let bytes = ram.clone();
    let mut lazy = LazyMemoryRegions::new(N64);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let list = asked.clone();
    lazy.prepare_with(Some(Rc::new(move |id, offset, length| {
        list.borrow_mut().push((id, offset, length));
        for at in offset..offset + length {
            bytes[at].set(at as u8);
        }
    })));
    (lazy, Unfinished { ram, asked })
}

#[test]
fn reads_wait_for_their_own_bytes_and_nothing_else() {
    let (mut lazy, core) = unfinished();
    let lookup = |id| (id == 2).then_some((core.ram[0].as_ptr(), 2 * HALF));
    for _ in 0..3 {
        assert_eq!(lazy.after_real_frame(None, &lookup), RegionStatus::Ready);
    }
    assert_eq!(core.asked.take(), [], "a frame asks for nothing");
    let mut word = [0; 4];
    assert_eq!(lazy.read(0x1234, &mut word), 4);
    assert_eq!(word, [0x34, 0x35, 0x36, 0x37]);
    assert_eq!(core.asked.take(), [(2, 0x1234, 4)]);
    // Over the border between two parts of the RetroAchievements map.
    assert_eq!(lazy.read(HALF as u32 - 1, &mut word), 4);
    assert_eq!(word, [0xFF, 0, 1, 2]);
    assert_eq!(core.asked.take(), [(2, HALF - 1, 4)]);
    // Over the end, and behind it.
    assert_eq!(lazy.read(2 * HALF as u32 - 2, &mut word), 2);
    assert_eq!(core.asked.take(), [(2, 2 * HALF - 2, 2)]);
    assert_eq!(lazy.read(2 * HALF as u32, &mut word), 0);
    assert_eq!(core.asked.take(), []);
    // A new start still knows what to call.
    lazy.reset();
    assert_eq!(lazy.read(0, &mut word), 0);
    assert_eq!(lazy.after_real_frame(None, &lookup), RegionStatus::Ready);
    assert_eq!(lazy.read(0x20, &mut word), 4);
    assert_eq!(word, [0x20, 0x21, 0x22, 0x23]);
}

#[test]
fn every_block_of_a_core_is_prepared_by_its_own_id() {
    let mut wram = vec![1u8; 0x2_0000];
    let mut sram = vec![2u8; 0x800];
    let (w, s) = (wram.as_mut_ptr(), sram.as_mut_ptr());
    let lookup = move |id| match id {
        2 => Some((w, 0x2_0000)),
        0 => Some((s, 0x800)),
        _ => None,
    };
    let asked = Rc::new(RefCell::new(Vec::new()));
    let list = asked.clone();
    let mut lazy = LazyMemoryRegions::new(SNES);
    lazy.prepare_with(Some(Rc::new(move |id, offset, length| {
        list.borrow_mut().push((id, offset, length));
    })));
    assert_eq!(lazy.after_real_frame(None, &lookup), RegionStatus::Ready);
    let mut word = [0; 4];
    assert_eq!(lazy.read(0x1_FFFE, &mut word), 4);
    assert_eq!(word, [1, 1, 2, 2]);
    assert_eq!(asked.take(), [(2, 0x1_FFFE, 2), (0, 0, 2)]);
    // Past the save RAM nothing is mapped.
    assert_eq!(lazy.read(0x2_0900, &mut word), 0);
    assert_eq!(asked.take(), []);
}
