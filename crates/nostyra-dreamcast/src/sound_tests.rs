//! The sound chip: its processor, and that nobody sees when it is brought up to date.

use nostyra_core_kit::{StateCodec, StateItem};

use crate::aica::Aica;
use crate::bus::CLOCK;

/// xorshift; the same numbers on every computer.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as u32
    }

    fn below(&mut self, limit: u32) -> u32 {
        self.next() % limit
    }
}

const SAMPLE: u64 = CLOCK / 44_100 + 1;

fn write_program(aica: &mut Aica, program: &[u32]) {
    for (i, word) in program.iter().enumerate() {
        aica.write_memory(i as u32 * 4, 4, *word, 0);
    }
}

fn start(aica: &mut Aica) {
    aica.write(0x2C00, 4, 0, 0);
}

fn state(aica: &mut Aica) -> Vec<u8> {
    let mut size = StateCodec::measure(0, 1);
    aica.sync(&mut size);
    let mut bytes = vec![0; size.position()];
    aica.sync(&mut StateCodec::save(&mut bytes, 0, 1));
    bytes
}

/// What a sound driver might do, without sense: channels start and stop, timers interrupt,
/// memory that is being played changes, and loops wait.
pub fn random_machine(seed: u64) -> Aica {
    let mut random = Random(seed * 0x9E37_79B9 + 1);
    let mut aica = Aica::new();
    for at in (0x2000..0x1_0000).step_by(4) {
        aica.write_memory(at, 4, random.next(), 0);
    }
    for voice in 0..64 {
        for register in 0..18 {
            let mut value = random.next() & 0xFFFF;
            match register {
                // Half of them start. They play a small piece in low memory.
                0 => value &= 0x4780,
                1 => value &= 0x7FFF,
                2 | 3 => value &= 0x3FFF,
                _ => {}
            }
            aica.write(voice * 0x80 + register * 4, 4, value, 0);
        }
    }
    aica.write(0x2800, 4, 0x000F, 0);
    // One that is always heard, and the word that starts them all.
    for (register, value) in [
        (3, 0x3FFF),
        (4, 0x1F),
        (5, 0),
        (9, 0xF00),
        (10, 0x20),
        (0, 0xC280),
    ] {
        aica.write(register * 4, 4, value, 0);
    }
    // Effects without sense, with a ring that nobody else uses.
    aica.write(0x2804, 4, random.below(4) << 13 | 0x40, 0);
    for at in (0x3000..0x3C00).step_by(4) {
        aica.write(at, 4, random.next() & 0xFFFF, 0);
    }
    for at in (0x2000..0x2040).step_by(4) {
        aica.write(at, 4, random.next() & 0xF1F, 0);
    }
    // Interrupts of the timers and by program, with levels.
    aica.write(0x289C, 4, 0x1E0, 0);
    for i in 0..3 {
        aica.write(0x28A8 + 4 * i, 4, random.next() & 0xFF, 0);
        aica.write(0x2890 + 4 * i, 4, random.next() & 0x3FF, 0);
    }
    let mut program = vec![
        0xEA00_000E, // b start
        0,
        0,
        0,
        0,
        0,
        0,
        // FIQ: ask which timer it was, wind it up again and clear it.
        0xE3A0_8502, // mov r8,#0x800000
        0xE288_8C28, // add r8,r8,#0x2800
        0xE598_90A0, // ldr r9,[r8,#0xA0]
        0xE588_90A4, // str r9,[r8,#0xA4]
        0xE588_9090, // str r9,[r8,#0x90]
        0xE28A_A001, // add r10,r10,#1
        0xE588_A500, // str r10,[r8,#0x500]
        0xE25E_F004, // subs pc,lr,#4
        0,
        // start: FIQ on, r1 = registers, r2 = data
        0xE321_F013, // msr cpsr_c,#0x13
        0xE3A0_1502, // mov r1,#0x800000
        0xE3A0_2A02, // mov r2,#0x2000
        0xE3A0_D902, // mov sp,#0x8000
    ];
    let first = program.len() as u32;
    for _ in 0..200 {
        let [d, n, m] = [
            3 + random.below(9),
            3 + random.below(9),
            3 + random.below(9),
        ];
        let condition = [0xE, 0xE, 0xE, 0, 1, 2, 8, 10][random.below(8) as usize] << 28;
        let op = match random.below(12) {
            // Any calculation, with any shift by a number or a register.
            0..=4 => {
                let which = random.below(16);
                let sets = u32::from((8..12).contains(&which)) | random.below(2);
                let shift = random.next() & 0xFF0;
                let shift = if shift & 0x90 == 0x90 {
                    shift & !0x80
                } else {
                    shift
                };
                let shift = if shift & 0x10 != 0 {
                    shift & 0x7F | m << 8
                } else {
                    shift
                };
                condition | which << 21 | sets << 20 | n << 16 | d << 12 | shift | m
            }
            5 => condition | 0x90 | random.below(4) << 20 | d << 16 | n << 12 | m << 8 | n,
            // Load and store words and bytes in data, and in registers of channels.
            6 => condition | 0x0592_0000 | random.below(2) << 22 | d << 12 | random.below(0x1000),
            7 | 8 => {
                condition | 0x0582_0000 | random.below(2) << 22 | d << 12 | random.below(0x1000)
            }
            9 => condition | 0x0581_0000 | d << 12 | random.below(0x1000) & 0xF7C,
            10 => 0xE92D_0000 | random.next() & 0x0FF8,
            // Wait a moment: subs r12; bne
            _ => {
                program.push(0xE3A0_C000 | random.below(256));
                program.push(0xE25C_C001);
                0x1AFF_FFFD
            }
        };
        program.push(op);
        if op >> 16 == 0xE92D {
            // What went onto the stack comes back.
            program.push(0xE8BD_0000 | op & 0xFFFF);
        }
    }
    // Half of them wait for a word that changes in an interrupt or never, then all again.
    if seed.is_multiple_of(2) {
        program.extend([0xE592_3000, 0xE353_0000, 0x1AFF_FFFC]);
    }
    let back = first.wrapping_sub(program.len() as u32 + 2) & 0x00FF_FFFF;
    program.push(0xEA00_0000 | back);
    write_program(&mut aica, &program);
    start(&mut aica);
    aica
}

#[test]
fn nobody_sees_when_the_chip_is_brought_up_to_date() {
    for seed in 0..24 {
        let mut random = Random(seed + 77);
        let end = 3000 * SAMPLE;
        let mut at_once = random_machine(seed);
        at_once.finish(end);
        // In pieces, with looks at things that change nothing.
        let mut in_pieces = random_machine(seed);
        let mut each_sample = random_machine(seed);
        let mut now = 0;
        while now < end {
            in_pieces.catch_up(now);
            match random.below(4) {
                0 => _ = in_pieces.read(0x2814, now),
                1 => _ = in_pieces.read_memory(0x2000 + 0x2_0000 * random.below(2), 4, now),
                2 => in_pieces.finish(now),
                _ => {}
            }
            now += u64::from(random.below(200)) * SAMPLE / 3;
        }
        in_pieces.finish(end);
        for i in 0..3000 {
            each_sample.finish(i * SAMPLE);
        }
        each_sample.finish(end);
        let expected = state(&mut at_once);
        assert!(
            expected == state(&mut each_sample),
            "seed {seed}, each sample"
        );
        assert!(expected == state(&mut in_pieces), "seed {seed}, in pieces");
        assert!(at_once.chip.heard == each_sample.chip.heard, "seed {seed}");
        assert!(at_once.chip.heard == in_pieces.chip.heard, "seed {seed}");
        assert!(at_once.chip.heard.iter().any(|&sample| sample != 0));
    }
}

#[test]
fn a_loaded_chip_goes_on_like_the_one_it_came_from() {
    for seed in 0..24 {
        let middle = (700 + 13 * seed) * SAMPLE;
        let end = 2 * middle;
        let mut machine = random_machine(seed);
        machine.finish(middle);
        let mut saved = state(&mut machine);
        let mut other = Aica::new();
        other.sync(&mut StateCodec::load(&saved, 0, 1));
        other.after_loading(middle);
        assert!(saved == state(&mut other), "seed {seed}, loaded");
        machine.finish(end);
        other.finish(end);
        saved = state(&mut machine);
        assert!(saved == state(&mut other), "seed {seed}, later");
    }
}

/// Runs a program that ends in a loop, and gives the words it left at 0x1000.
fn results<const N: usize>(program: &[u32]) -> [u32; N] {
    let mut aica = Aica::new();
    write_program(&mut aica, program);
    start(&mut aica);
    let now = 100 * SAMPLE;
    aica.catch_up(now);
    std::array::from_fn(|i| aica.read_memory(0x1000 + 4 * i as u32, 4, now))
}

#[test]
fn its_processor_calculates() {
    let found: [u32; 8] = results(&[
        0xE3A0_0A01, // mov r0,#0x1000
        0xE3E0_1000, // mvn r1,#0
        0xE291_2001, // adds r2,r1,#1        0, carry
        0xE2A2_2000, // adc r2,r2,#0         1
        0xE480_2004, // str r2,[r0],#4
        0xE1A0_3FA1, // mov r3,r1,lsr #31    1
        0xE1A0_4063, // mov r4,r3,rrx
        0xE480_4004, // str r4,[r0],#4
        0xE3A0_5007, // mov r5,#7
        0xE006_0595, // mul r6,r5,r5         49
        0xE026_5595, // mla r6,r5,r5,r5      56
        0xE480_6004, // str r6,[r0],#4
        0xE255_7008, // subs r7,r5,#8        -1, borrow
        0x4287_7003, // addmi r7,r7,#3       2
        0x2287_7064, // addcs r7,r7,#100     not done
        0xE480_7004, // str r7,[r0],#4
        0xE1A0_800F, // mov r8,pc            address + 8
        0xE480_8004, // str r8,[r0],#4
        0xE1A0_9C41, // mov r9,r1,asr #24    -1
        0xE5C0_9001, // strb r9,[r0,#1]
        0xE590_A001, // ldr r10,[r0,#1]      turned
        0xE280_0004, // add r0,r0,#4
        0xE480_A004, // str r10,[r0],#4
        0xE92D_0000, // stmfd sp!,{}         nothing
        0xE880_00A0, // stmia r0,{r5,r7}
        0xEAFF_FFFE, // b .
    ]);
    // The carry is set by ADDS and stays until RRX.
    assert_eq!(found[0], 1);
    assert_eq!(found[1], 0x8000_0000);
    assert_eq!(found[2], 56);
    assert_eq!(found[3], 2);
    assert_eq!(found[4], 16 * 4 + 8);
    assert_eq!(found[5], 0x0000_FF00);
    assert_eq!(found[6], 0x0000_00FF);
    assert_eq!(found[7], 7);
}

/// A tone of 16 bits at the pitch of the chip, with nothing that changes it.
#[test]
fn a_channel_plays_what_is_in_memory() {
    let mut aica = Aica::new();
    for i in 0..64 {
        let value = if i % 2 == 0 { 0x4000_u32 } else { 0xC000 };
        aica.write_memory(0x1000 + 2 * i, 2, value, 0);
    }
    aica.write(0x2800, 4, 0xF, 0);
    let registers = [
        (1, 0x1000),
        (2, 0),
        (3, 64),
        (4, 0x1F),
        (5, 0x3C00),
        (6, 0),
        (9, 0x0F00),
        (10, 0x20),
        // Loops, and starts.
        (0, 0xC200),
    ];
    for (register, value) in registers {
        aica.write(register * 4, 4, value, 0);
    }
    aica.finish(200 * SAMPLE);
    let heard = &aica.chip.heard;
    assert_eq!(heard.len(), 400);
    for (i, [left, right]) in heard.as_chunks::<2>().0.iter().enumerate().skip(1) {
        let expected = if i % 2 == 0 { 0x4000 } else { -0x4000 };
        assert_eq!([*left, *right], [expected; 2], "sample {i}");
    }
}

/// A channel that plays 100 samples of 16 bits at the pitch of the chip, as loud as it can.
fn set_up_voice(aica: &mut Aica, voice: u32, now: u64) {
    for i in 0..256 {
        aica.write_memory(0x1000 + 2 * i, 2, 0x4000, now);
    }
    aica.write(0x2800, 4, 0xF, now);
    for (register, value) in [
        (1, 0x1000),
        (3, 100),
        (4, 0x1F),
        (5, 0x3C00),
        (9, 0x0F00),
        (10, 0x20),
    ] {
        aica.write(voice * 0x80 + register * 4, 4, value, now);
    }
}

const KEY_DOWN: u32 = 1 << 14;
const MOVE_KEYS: u32 = 1 << 15;

/// Whether something was heard since the last time somebody asked.
fn is_heard(aica: &mut Aica, now: u64) -> bool {
    aica.finish(now);
    let heard = std::mem::take(&mut aica.chip.heard);
    // What was heard up to the time when a key moves is not wanted here.
    heard.iter().rev().take(20).any(|&sample| sample != 0)
}

#[test]
fn a_sound_that_has_ended_waits_for_its_key() {
    let mut aica = Aica::new();
    let at = |sample: u64| sample * SAMPLE;
    set_up_voice(&mut aica, 3, 0);
    aica.write(3 * 0x80, 4, KEY_DOWN | MOVE_KEYS, 0);
    assert!(is_heard(&mut aica, at(50)));
    assert!(!is_heard(&mut aica, at(200)));
    // Another channel moves its key. This one is still down, and that does nothing.
    aica.write(9 * 0x80, 4, KEY_DOWN | MOVE_KEYS, at(200));
    assert!(!is_heard(&mut aica, at(250)));
    aica.write(3 * 0x80, 4, KEY_DOWN | MOVE_KEYS, at(300));
    assert!(!is_heard(&mut aica, at(350)));
    // Up and down again.
    aica.write(3 * 0x80, 4, MOVE_KEYS, at(400));
    aica.write(3 * 0x80, 4, KEY_DOWN, at(400));
    assert!(!is_heard(&mut aica, at(450)));
    aica.write(9 * 0x80, 4, KEY_DOWN | MOVE_KEYS, at(500));
    assert!(is_heard(&mut aica, at(550)));
}

#[test]
fn a_new_sound_has_not_ended_yet() {
    let mut aica = Aica::new();
    set_up_voice(&mut aica, 0, 0);
    aica.write(0, 4, KEY_DOWN | MOVE_KEYS, 0);
    let now = 300 * SAMPLE;
    aica.catch_up(now);
    // Nobody has asked how the first one ended.
    aica.write(0, 4, MOVE_KEYS, now);
    aica.write(0, 4, KEY_DOWN | MOVE_KEYS, now);
    let has_ended = |aica: &mut Aica, now| aica.read(0x2810, now) >> 15 & 1 != 0;
    assert!(!has_ended(&mut aica, now + 50 * SAMPLE));
    assert!(has_ended(&mut aica, now + 200 * SAMPLE));
    assert!(!has_ended(&mut aica, now + 200 * SAMPLE));
}

#[test]
fn a_byte_changes_only_its_half_of_a_register() {
    let mut aica = Aica::new();
    aica.write(0x04, 4, 0x1234, 0);
    aica.write(0x05, 1, 0x56, 0);
    assert_eq!(aica.read(0x04, 0) & 0xFFFF, 0x5634);
    aica.write(0x04, 1, 0x78, 0);
    assert_eq!(aica.read(0x04, 0) & 0xFFFF, 0x5678);
}

/// The transfer starts itself again and again if it may write to its own registers.
#[test]
fn a_transfer_to_its_own_registers_ends() {
    let mut memory = crate::memory::MemoryBox::new();
    let mut bus = crate::bus::Bus::new();
    for i in 0..64 {
        memory.parts().write32(0x1000 + 4 * i, 1);
    }
    for (offset, value) in [
        (0x7800, 0x005F_7800),
        (0x7804, 0x0C00_1000),
        (0x7808, 0x100),
        (0x780C, 0),
        (0x7814, 1),
        (0x7818, 1),
    ] {
        bus.write(memory.parts(), 0xA05F_0000 + offset, 4, value);
    }
    assert_eq!(bus.read(memory.parts(), 0xA05F_7808, 4), 0x100);
    // To the memory of the chip it goes as ever.
    bus.write(memory.parts(), 0xA05F_7800, 4, 0x0080_2000);
    bus.write(memory.parts(), 0xA05F_7818, 4, 1);
    assert_eq!(bus.read(memory.parts(), 0xA080_20FC, 4), 1);
}

/// A click comes back from the ring as often as the program reads it, and as loud as it says.
#[test]
fn an_echo_comes_after_its_time() {
    let mut aica = Aica::new();
    aica.write(0x2800, 4, 0xF, 0);
    // One sample of 16 bits, then silence, to lane 3 of the effects and not to the speakers.
    aica.write_memory(0x1000, 2, 0x4000, 0);
    for (register, value) in [
        (1, 0x1000),
        (3, 100),
        (4, 0x1F),
        (5, 0x3C00),
        (8, 0xF3),
        (10, 0x20),
    ] {
        aica.write(register * 4, 4, value, 0);
    }
    // The ring begins at 0x10_0000 and has 8192 places. The program: lane 3 times -1; its
    // opposite into the ring. What went in 1000 samples ago, times a half, to result 5.
    aica.write(0x2804, 4, 0x200, 0);
    // Silence. All bits 0 would be something loud.
    for at in 0..0x2000 {
        aica.write_memory(0x10_0000 + 2 * at, 2, 0x6000, 0);
    }
    aica.write(0x3200 + 4, 4, 1000, 0);
    for (step, words) in [
        (0, [0, 0xA000 | 0x23 << 7, 2, 0]),
        (1, [0, 0, 1 << 14, 0]),
        (3, [0, 0, 1 << 13, 1 << 9]),
        (5, [0, 1 << 6 | 7 << 1, 0, 0]),
        (6, [0, 0xA000 | 7 << 7, 2, 0]),
        (7, [0, 0, 1 << 12 | 5 << 8, 0]),
    ] {
        for (i, word) in (0..).zip(words) {
            aica.write(0x3400 + 16 * step + 4 * i, 4, word, 0);
        }
    }
    aica.write(0x3000, 4, 0x8000, 0);
    aica.write(0x3000 + 4 * 6, 4, 0xC000, 0);
    aica.write(0x2000 + 4 * 5, 4, 0xF00, 0);
    aica.write(0, 4, KEY_DOWN | MOVE_KEYS, 0);
    aica.finish(3000 * SAMPLE);
    let (heard, _) = aica.chip.heard.as_chunks::<2>();
    let is_loud = |(_, sample): &(i32, &[i16; 2])| **sample != [0; 2];
    let loud: Vec<_> = (0..).zip(heard).filter(is_loud).take(3).collect();
    assert_eq!(loud, [(1000, &[0x2000; 2])]);
    // The other processor sees what is in the ring by now.
    let now = 3000 * SAMPLE;
    let count = 0_u32.wrapping_sub(3000);
    let place = 0x10_0000 + 2 * ((count + 1) & 0x1FFF);
    aica.write_memory(place - 2, 2, 0x1234, now);
    assert_eq!(aica.read_memory(place - 2, 2, now), 0x1234);
    assert_eq!(aica.read_memory(place - 2, 2, now + 2 * SAMPLE), 0x6000);
}
