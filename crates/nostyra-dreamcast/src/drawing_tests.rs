//! Pictures are drawn while the machine goes on. Nobody may see when they are done: neither a
//! program, nor somebody who saves a state in between.

use std::time::{Duration, Instant};

use nostyra_core_kit::{StateCodec, StateItem};

use crate::bus::Bus;
use crate::memory::MemoryBox;
use crate::pvr::{reg, Pvr};
use crate::scene::Scene;
use crate::texture::{Key, Source};
use crate::vram::Vram;

const REGIONS: u32 = 0x10_0000;
const BACKGROUND: u32 = 0x1000;
/// Where the picture goes, and its bytes from row to row.
const PICTURE: u32 = 0x20_0000;
const ROW: u32 = 1280;

/// Registers and lists for a picture of 640 by 480 dots that has nothing but a background,
/// whose colour is another one at each dot.
fn set_up(pvr: &mut Pvr, address: u32, row: u32) {
    for (register, value) in [
        (reg::REGIONS, REGIONS),
        // 16 bits.
        (reg::DRAW_CONTROL, 1),
        (reg::DRAW_STRIDE, row / 8),
        (reg::DRAW_1, address),
        (reg::CLIP_X, 639 << 16),
        (reg::CLIP_Y, 479 << 16),
        (reg::FORMAT, 1 << 21),
        (reg::BACK, 1 << 24 | (BACKGROUND / 4) << 3),
    ] {
        pvr.registers.set(register, value);
    }
    let tiles = (0..15).flat_map(|y| (0..20).map(move |x| y << 8 | x << 2));
    for (at, place) in (REGIONS..).step_by(24).zip(tiles) {
        let last = u32::from(place == (14 << 8 | 19 << 2)) << 31;
        pvr.vram.write32(at, last | place);
        for list in 1..6 {
            pvr.vram.write32(at + 4 * list, 1 << 31);
        }
    }
    let corners = [
        (0.0_f32, 0.0_f32, 0xFF00_0000),
        (640.0, 0.0, 0xFFFF_0000),
        (0.0, 480.0, 0xFF00_FFFF),
    ];
    let corners = corners.map(|(x, y, color)| [x.to_bits(), y.to_bits(), 1_f32.to_bits(), color]);
    let head = [1 << 23, 0x2010_0000, 0];
    for (at, word) in (BACKGROUND..)
        .step_by(4)
        .zip(head.iter().chain(corners.iter().flatten()))
    {
        pvr.vram.write32(at, *word);
    }
}

fn pvr(address: u32, row: u32) -> Pvr {
    let mut pvr = Pvr::new();
    set_up(&mut pvr, address, row);
    pvr
}

fn begin(pvr: &mut Pvr) {
    pvr.renderer.begin(&pvr.registers, &mut pvr.vram);
}

fn finish(pvr: &mut Pvr) {
    pvr.renderer.finish(&mut pvr.vram);
}

fn state(item: &mut impl StateItem) -> Vec<u8> {
    let mut size = StateCodec::measure(0, 1);
    item.sync(&mut size);
    let mut bytes = vec![0; size.position()];
    item.sync(&mut StateCodec::save(&mut bytes, 0, 1));
    bytes
}

/// The processor sees video memory as textures lie there, and in the other view, from here on.
const AS_TEXTURE: u32 = 0x0400_0000;
const AS_PICTURE: u32 = 0x0500_0000;

#[test]
fn a_picture_is_awaited_where_it_goes_and_nowhere_else() {
    let mut pvr = pvr(PICTURE, ROW);
    begin(&mut pvr);
    let covers = |pvr: &Pvr, place| pvr.renderer.covers(place, 4);
    let end = PICTURE + ROW * 480;
    assert!(covers(&pvr, AS_PICTURE + PICTURE));
    assert!(covers(&pvr, AS_PICTURE + end - 4));
    assert!(!covers(&pvr, AS_PICTURE + PICTURE - 4));
    assert!(!covers(&pvr, AS_PICTURE + end));
    // The other half of the chips, with the same rows.
    assert!(!covers(&pvr, AS_PICTURE + PICTURE + 0x40_0000));
    // Textures have two words of each row, of which one belongs to the picture.
    assert!(!covers(&pvr, AS_TEXTURE + PICTURE));
    assert!(covers(&pvr, AS_TEXTURE + 2 * PICTURE));
    assert!(covers(&pvr, AS_TEXTURE + 2 * end - 8));
    finish(&mut pvr);
    // A picture that will be a texture.
    pvr.registers.set(reg::DRAW_1, 1 << 24 | PICTURE);
    begin(&mut pvr);
    assert!(covers(&pvr, AS_TEXTURE + PICTURE));
    assert!(covers(&pvr, AS_TEXTURE + end - 4));
    assert!(!covers(&pvr, AS_TEXTURE + end));
    assert!(!covers(&pvr, AS_PICTURE + PICTURE));
    assert!(covers(&pvr, AS_PICTURE + PICTURE / 2));
    assert!(covers(&pvr, AS_PICTURE + PICTURE / 2 + 0x40_0000));
}

/// A program reads its own picture right after it was begun, and draws over it.
#[test]
fn a_program_sees_the_picture_that_it_has_begun() {
    let mut memory = MemoryBox::new();
    for address in [PICTURE, 1 << 24 | PICTURE] {
        let view = if address == PICTURE {
            0xA500_0000
        } else {
            0xA400_0000
        };
        let mut run = |is_saved: bool| {
            let mut bus = Bus::new();
            set_up(&mut bus.pvr, address, ROW);
            bus.write_pvr(reg::START, 1);
            if is_saved {
                finish(&mut bus.pvr);
            }
            let place = view + PICTURE + 100 * ROW + 600;
            let first = bus.read(memory.parts(), place, 4);
            bus.write(memory.parts(), place + 4, 4, 0x1234_5678);
            finish(&mut bus.pvr);
            (first, bus.read(memory.parts(), place + 4, 4))
        };
        let (first, own) = run(false);
        assert_ne!(first, 0);
        assert_eq!(own, 0x1234_5678);
        assert_eq!(run(true), (first, own));
    }
}

#[test]
fn tiles_go_to_memory_in_their_order() {
    // Rows that begin before the last one has ended.
    let draw = |threads: usize| {
        let mut pvr = pvr(PICTURE, 1024);
        pvr.renderer.set_threads(threads, &mut pvr.vram);
        begin(&mut pvr);
        if threads > 0 {
            std::thread::sleep(Duration::from_micros(300));
        }
        finish(&mut pvr);
        pvr.vram.data
    };
    let expected = draw(0);
    for _ in 0..12 {
        assert!(draw(3) == expected);
    }
}

#[test]
fn kept_lines_do_not_know_when_the_picture_was_done() {
    let draw = |is_early: bool| {
        let mut pvr = pvr(PICTURE, ROW);
        pvr.registers.set(reg::SYNC_CONTROL, 1 << 4);
        pvr.registers.set(reg::SCALER, 1 << 17 | 0x800);
        begin(&mut pvr);
        if is_early {
            finish(&mut pvr);
        }
        // Behind the 240 lines that go to memory, and between them.
        for place in [ROW * 250, ROW * 240 + 8] {
            let place = AS_PICTURE + PICTURE + place;
            assert!(!pvr.renderer.covers(place, 4));
            pvr.vram.write(place, 4, 0x1234_5678);
        }
        finish(&mut pvr);
        let kept = state(&mut pvr.vram.halves);
        (pvr.vram.data, kept)
    };
    let (late, early) = (draw(false), draw(true));
    assert!(late.0 == early.0);
    assert!(late.1 == early.1);
}

/// The texel in the middle of a texture of 8 by 8 with 16 bits, in rows.
fn texel(scene: &mut Scene, vram: &mut Vram, registers: &crate::pvr::Registers) -> u32 {
    const CONTROL: u32 = 1 << 27 | 1 << 26 | 0x40_0000 >> 3;
    scene.set(registers, vram);
    let source = Source {
        vram: &scene.vram,
        registers: &scene.registers,
        palettes: &scene.palettes,
        changed_at: &|from, to| scene.changed_at(from, to),
        now: scene.time,
    };
    let texture = scene.textures.get(Key::new(0, CONTROL, &source), &source);
    let texture = texture.get().map(|texture| {
        let level = &texture.levels[0];
        texture.texels[level.first + level.stride + 1]
    });
    texture.unwrap_or_default()
}

#[test]
fn a_texture_that_changes_after_each_picture_is_always_new() {
    for pictures in 1..4 {
        let (mut vram, mut scene, pvr) = (Vram::new(), Scene::new(), Pvr::new());
        for (value, color) in [
            (0xFFFF, 0xFFFF_FFFF),
            (0, 0xFF00_0000),
            (0xF800, 0xFFFF_0000),
            (0x001F, 0xFF00_00FF),
        ] {
            vram.write(0x40_0000, 2, value);
            for _ in 0..pictures {
                assert_eq!(texel(&mut scene, &mut vram, &pvr.registers), color);
            }
        }
    }
}

/// A film or lists that go where a picture is just being drawn come behind it.
#[test]
fn films_and_lists_wait_for_the_picture_below_them() {
    let run = |is_early: bool, order: &dyn Fn(&mut Pvr)| {
        let mut pvr = pvr(PICTURE, ROW);
        begin(&mut pvr);
        if is_early {
            finish(&mut pvr);
        }
        order(&mut pvr);
        finish(&mut pvr);
        pvr.vram.data
    };
    let film = |pvr: &mut Pvr| {
        pvr.registers.set(reg::YUV_BASE, 2 * PICTURE);
        for _ in 0..12 {
            pvr.take_yuv(&[0x55; 32]);
        }
    };
    // Three corners for each of 40 triangles, all in the first tile.
    let lists = |pvr: &mut Pvr, places: [u32; 3]| {
        let [base, first, data] = places;
        for (register, value) in [
            (reg::LISTS_BASE, base),
            (reg::LISTS_FIRST, first),
            (reg::LISTS_LIMIT, 0x7F_0000),
            (reg::DATA_BASE, data),
            (reg::DATA_LIMIT, 0x7F_0000),
            (reg::TILE_CLIP, 14 << 16 | 19),
            (reg::LISTS_CONTROL, 1),
        ] {
            pvr.registers.set(register, value);
        }
        pvr.start_tiles();
        pvr.tiles.push([0x8080_0000, 0, 0, 0, 0, 0, 0, 0]);
        for i in 0..120 {
            let control = 7 << 29 | u32::from(i % 3 == 2) << 28;
            let [x, y, z] = [(i % 3) as f32, (i % 2) as f32, 1.0].map(f32::to_bits);
            pvr.tiles.push([control, x, y, z, 0, 0, 0xFFFF_FFFF, 0]);
        }
        pvr.tiles.push([0; 8]);
        pvr.sort_tiles();
    };
    let orders: [&dyn Fn(&mut Pvr); 4] = [
        &film,
        &|pvr| lists(pvr, [PICTURE + 0x1000, 0x40_0000, 0x50_0000]),
        &|pvr| lists(pvr, [0x40_0000, PICTURE + 0x1000, 0x50_0000]),
        &|pvr| lists(pvr, [0x40_0000, 0x50_0000, PICTURE + 0x1000]),
    ];
    for order in orders {
        assert!(run(false, order) == run(true, order));
        // It did change something.
        assert!(run(true, order) != run(true, &|_| ()));
    }
}

#[test]
fn lists_without_an_end_do_not_take_long() {
    let mut pvr = Pvr::new();
    let check = |pvr: &mut Pvr| {
        let start = Instant::now();
        begin(pvr);
        finish(pvr);
        assert!(start.elapsed() < Duration::from_secs(3));
    };
    // Nothing but zeros: many passes of one tile, whose lists never end.
    check(&mut pvr);
    // The same with as many tiles as there can be.
    pvr.registers.set(reg::REGIONS, REGIONS);
    for i in 0..5000 {
        pvr.vram.write32(REGIONS + 20 * i, (i & 63) << 2);
    }
    check(&mut pvr);
}
