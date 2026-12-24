//! Runs the public "SingleStepTests" vectors, which are not part of this repository:
//! `NOSTYRA_68000_VECTORS=<folder with the .json.gz files> cargo test --release
//! -p nostyra-sega m68000_vectors -- --ignored`

use std::io::Read;

use serde_json::Value;

use super::{M68k, M68kBus, Time, CYCLE, SP};

struct TestBus {
    memory: Vec<u8>,
}

impl M68kBus for TestBus {
    fn fetch(&mut self, address: u32, time: &mut Time) -> u16 {
        self.read16(address, time)
    }
    fn read8(&mut self, address: u32, _: &mut Time) -> u8 {
        self.memory[address as usize & 0xFF_FFFF]
    }
    fn read16(&mut self, address: u32, time: &mut Time) -> u16 {
        let address = address & !1;
        u16::from_be_bytes([self.read8(address, time), self.read8(address | 1, time)])
    }
    fn write8(&mut self, address: u32, value: u8, _: &mut Time) {
        self.memory[address as usize & 0xFF_FFFF] = value;
    }
    fn write16(&mut self, address: u32, value: u16, time: &mut Time) {
        let [high, low] = value.to_be_bytes();
        self.write8(address & !1, high, time);
        self.write8(address | 1, low, time);
    }
    fn interrupt_level(&self) -> u8 {
        0
    }
    fn interrupt_taken(&mut self, _: u8) {}
    fn start_watch(&mut self) {}
    fn stable_until(&self) -> Option<i32> {
        None
    }
}

fn load(state: &Value) -> M68k {
    let number = |name: &str| state[name].as_u64().unwrap() as u32;
    let mut cpu = M68k::default();
    for at in 0..15 {
        let kind = if at < 8 { "d" } else { "a" };
        cpu.r[at] = number(&format!("{kind}{}", at % 8));
    }
    cpu.supervisor = true;
    (cpu.r[SP], cpu.other_sp) = (number("ssp"), number("usp"));
    cpu.set_sr(number("sr") as u16);
    cpu.pc = number("pc");
    cpu
}

/// Single tests with damaged data, and one that returns to the wrong address after a division
/// by zero.
const DAMAGED: [&str; 3] = [
    "e502 [ASL.b Q, D2] 1583",
    "e502 [ASL.b Q, D2] 1761",
    "80ef [DIVU (d16, A7), D0] 5745",
];

/// Where the vectors contradict Motorola's manual: bits of SR to ignore, and whether to
/// ignore the time.
fn known_errors(name: &str, before: &M68k, after: &M68k, opcode: u16) -> (u16, bool) {
    let count = before.r[usize::from(opcode >> 9 & 7)] & 63;
    let by_register = opcode & 0x20 != 0 && opcode & 0xC0 != 0xC0;
    let bits = 8 << (opcode >> 6 & 3);
    if name.contains("[ASR") && by_register && count > bits {
        // They shift out zeros after the last copy of the sign.
        return (0x11, false);
    }
    // ADDQ.L and SUBQ.L to an address register take 8 cycles, not 6. A DIVS that overflows
    // late takes as long as one that does not.
    let quick = opcode & 0xF0F8 == 0x5088 || opcode & 0xF0F8 == 0x5188;
    let overflow = name.contains("[DIVS") && after.sr() & 2 != 0;
    (0, quick && opcode & 0xC0 == 0x80 || overflow)
}

/// `None` if the test ends in an address error, which is not emulated.
fn check(test: &Value, bus: &mut TestBus) -> Option<Result<(), String>> {
    let (initial, end) = (&test["initial"], &test["final"]);
    // The only reason to read the vector of address errors as data.
    let odd = |step: &Value| step[0] == "r" && step[2] == 5 && step[3] == 12;
    if test["transactions"].as_array().unwrap().iter().any(odd) {
        return None;
    }
    let mut cpu = load(initial);
    let cells = |state: &Value| -> Vec<(usize, u8)> {
        let cells = state["ram"].as_array().unwrap().iter();
        cells
            .map(|c| {
                (
                    c[0].as_u64().unwrap() as usize,
                    c[1].as_u64().unwrap() as u8,
                )
            })
            .collect()
    };
    let (before, after) = (cells(initial), cells(end));
    for &(address, value) in &before {
        bus.memory[address] = value;
    }
    for (word, value) in initial["prefetch"].as_array().unwrap().iter().enumerate() {
        let address = cpu.pc + word as u32 * 2;
        bus.write16(
            address,
            value.as_u64().unwrap() as u16,
            &mut Time::default(),
        );
    }
    let name = test["name"].as_str().unwrap();
    let opcode = bus.read16(cpu.pc, &mut Time::default());
    if DAMAGED.contains(&name) {
        return None;
    }
    let start = cpu.clone();
    cpu.step(bus);
    let (flags, any_time) = known_errors(name, &start, &cpu, opcode);
    let wanted = load(end);
    let seen = |c: &M68k| (c.r, c.other_sp, c.pc & 0xFF_FFFF, c.sr() & !flags);
    let mut result = Ok(());
    if seen(&cpu) != seen(&wanted) {
        result = Err(format!("{:X?}\n  not {:X?}", seen(&cpu), seen(&wanted)));
    }
    let tas = name.contains("[TAS");
    for &(address, value) in &after {
        if bus.memory[address] != value && !tas {
            let found = bus.memory[address];
            result = Err(format!("{address:06X} is {found:02X}, not {value:02X}"));
        }
    }
    let (cycles, length) = (cpu.time.clock / CYCLE, test["length"].as_i64().unwrap());
    if i64::from(cycles) != length && result.is_ok() && !any_time {
        result = Err(format!("{cycles} cycles, not {length}"));
    }
    for &(address, _) in before.iter().chain(&after) {
        bus.memory[address] = 0;
    }
    for at in 0..4 {
        bus.memory[(initial["pc"].as_u64().unwrap() + at) as usize & 0xFF_FFFF] = 0;
    }
    Some(result)
}

#[test]
#[ignore = "needs the vectors"]
fn m68000_vectors() {
    let folder = std::env::var("NOSTYRA_68000_VECTORS").unwrap();
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "gz"))
        .collect();
    files.sort();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                let mut bus = TestBus {
                    memory: vec![0; 0x100_0000],
                };
                loop {
                    let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(path) = files.get(at) else { break };
                    let mut text = Vec::new();
                    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
                        .read_to_end(&mut text)
                        .unwrap();
                    let tests: Value = serde_json::from_slice(&text).unwrap();
                    let results: Vec<_> = (tests.as_array().unwrap().iter())
                        .filter_map(|test| Some((test, check(test, &mut bus)?)))
                        .collect();
                    let mut bad = results.iter().filter(|(_, result)| result.is_err());
                    let count = bad.clone().count();
                    if let Some((test, Err(error))) = bad.next() {
                        let name = path.file_name().unwrap().display();
                        let line = format!(
                            "{name}: {count} of {}: {} {error}",
                            results.len(),
                            test["name"]
                        );
                        failures.lock().unwrap().push(line);
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    for failure in &failures {
        println!("{failure}");
    }
    assert!(
        failures.is_empty(),
        "{} of {} files",
        failures.len(),
        files.len()
    );
}
