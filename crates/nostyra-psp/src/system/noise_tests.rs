//! Every function gets numbers and structures that no program would give it.

use super::desk::{Desk, DATA};
use super::table::FUNCTIONS;
use super::{status, THREADS};
use crate::cpu::reg;

const STRANGE: [u32; 14] = [
    0,
    1,
    2,
    16,
    0xFFFF,
    0x7FFF_FFFF,
    0x8000_0000,
    0xFFFF_FFF0,
    0xFFFF_FFFC,
    u32::MAX,
    0x0A00_0000 - 4,
    0x0420_0000 - 4,
    0x0001_3FF0,
    0x0880_0000,
];
/// Structures are read from here and written to here.
const AREA: u32 = 0x4000;

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn below(&mut self, most: u32) -> u32 {
        self.next() % most
    }

    fn number(&mut self, desk: &Desk) -> u32 {
        match self.below(8) {
            0..=2 => STRANGE[self.below(STRANGE.len() as u32) as usize],
            3 => self.next(),
            4 => self.below(70),
            5 => {
                let known: Vec<_> = desk.console.kernel.objects().iter().collect();
                let place = self.below(known.len().max(1) as u32) as usize;
                known.get(place).map_or(0, |object| object.uid)
            }
            _ => DATA + (self.below(AREA) & !3),
        }
    }

    fn fill(&mut self, desk: &mut Desk) {
        for _ in 0..40 {
            let at = DATA + (self.below(AREA + 0x800) & !3);
            let value = self.number(desk);
            desk.console.write_word(at, value);
        }
        let texts: [&[u8]; 6] = [
            b"ms0:/A/B.DAT\0",
            b"ms0:/PSP/SAVEDATA\0",
            b"disc0:/\0",
            b"TEST00001\0",
            b"umd0:\0",
            &[0xFF; 40],
        ];
        let text = texts[self.below(6) as usize];
        let at = DATA + (self.below(AREA) & !3);
        desk.console.write_bytes(at, text);
    }
}

fn play(seed: u32, calls: u32) {
    let mut noise = Noise(seed.wrapping_mul(0x9E37_79B9) | 1);
    let mut desk = Desk::new();
    for _ in 0..calls {
        let kernel = &desk.console.kernel;
        let current = kernel.current as usize;
        if current >= THREADS || kernel.threads[current].status == status::FREE {
            let is_full = kernel.threads.iter().all(|it| it.status != status::FREE);
            if is_full {
                desk = Desk::new();
            }
            let uid = desk.thread(0x20);
            desk.become_thread(uid);
        }
        noise.fill(&mut desk);
        let function = &FUNCTIONS[noise.below(FUNCTIONS.len() as u32) as usize];
        let arguments = [0; 8].map(|_| noise.number(&desk));
        for i in 12..16 {
            desk.console.cpu.f[i] = noise.next();
        }
        desk.console.cpu.r[reg::SP] = DATA + AREA;
        desk.console.kernel.pad[0] = noise.next() & noise.next();
        desk.call(function.name, &arguments);
        if noise.below(8) == 0 {
            desk.pass(noise.below(40_000).into());
        }
    }
}

#[test]
fn no_function_falls_over_strange_numbers() {
    let rounds = std::env::var("NOISE").ok().and_then(|it| it.parse().ok());
    for seed in 0..rounds.unwrap_or(20) {
        play(seed + 1, 3000);
    }
}
