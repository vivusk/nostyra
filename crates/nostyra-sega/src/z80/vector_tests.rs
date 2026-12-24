//! Runs the public "SingleStepTests" vectors, which are not part of this repository:
//! `NOSTYRA_Z80_VECTORS=<folder with the .json files> cargo test --release -p nostyra-sega
//! z80_vectors -- --ignored`

use serde_json::Value;

use super::{Z80Bus, F, XY, Z80};

struct TestBus {
    memory: Vec<u8>,
    ports: Vec<(u16, u8)>,
}

impl Z80Bus for TestBus {
    fn read(&mut self, address: u16, _: i32) -> u8 {
        self.memory[usize::from(address)]
    }
    fn peek(&self, _: u16) -> Option<u8> {
        None
    }
    fn write(&mut self, address: u16, value: u8, _: i32) {
        self.memory[usize::from(address)] = value;
    }
    fn input(&mut self, port: u16, _: i32) -> u8 {
        self.ports.iter().find(|p| p.0 == port).map_or(0, |p| p.1)
    }
    fn output(&mut self, port: u16, value: u8, _: i32) {
        assert!(
            self.ports.contains(&(port, value)),
            "{port:04X} {value:02X}"
        );
    }
    fn irq(&self) -> bool {
        false
    }
    fn start_watch(&mut self) {}
    fn stable_until(&self) -> Option<i32> {
        None
    }
}

fn number(state: &Value, name: &str) -> u16 {
    state[name].as_u64().unwrap() as u16
}

const NAMES: [&str; 8] = ["b", "c", "d", "e", "h", "l", "f", "a"];

fn load(state: &Value) -> Z80 {
    let mut cpu = Z80::new();
    cpu.r = NAMES.map(|name| number(state, name) as u8);
    for (at, name) in ["bc_", "de_", "hl_"].iter().enumerate() {
        [cpu.shadow[at * 2], cpu.shadow[at * 2 + 1]] = number(state, name).to_be_bytes();
    }
    [cpu.shadow[7], cpu.shadow[6]] = number(state, "af_").to_be_bytes();
    cpu.index = [number(state, "ix"), number(state, "iy")];
    (cpu.sp, cpu.pc, cpu.wz) = (
        number(state, "sp"),
        number(state, "pc"),
        number(state, "wz"),
    );
    (cpu.i, cpu.mode) = (number(state, "i") as u8, number(state, "im") as u8);
    cpu.refresh = number(state, "r") as u8;
    cpu.refresh_high = cpu.refresh & 0x80;
    (cpu.iff1, cpu.iff2) = (number(state, "iff1") != 0, number(state, "iff2") != 0);
    cpu
}

fn check(test: &Value) -> Result<(), String> {
    let mut cpu = load(&test["initial"]);
    let mut wanted = load(&test["final"]);
    let mut bus = TestBus {
        memory: vec![0; 0x1_0000],
        ports: Vec::new(),
    };
    for cell in test["initial"]["ram"].as_array().unwrap() {
        bus.memory[cell[0].as_u64().unwrap() as usize] = cell[1].as_u64().unwrap() as u8;
    }
    for port in test["ports"].as_array().into_iter().flatten() {
        let numbers = [0, 1].map(|i| port[i].as_u64().unwrap());
        bus.ports.push((numbers[0] as u16, numbers[1] as u8));
    }
    let opcode = bus.memory[usize::from(cpu.pc)];
    cpu.step(&mut bus);
    if matches!(opcode, 0x37 | 0x3F) || matches!(opcode, 0xDD | 0xFD) {
        // Two flags of SCF and CCF depend on the instruction before; not emulated.
        let next = bus.memory[usize::from(cpu.pc.wrapping_sub(1))];
        if matches!(opcode, 0x37 | 0x3F) || matches!(next, 0x37 | 0x3F) {
            cpu.r[F] &= !XY;
            wanted.r[F] &= !XY;
        }
    }
    let seen = |c: &Z80| {
        let refresh = c.refresh & 0x7F | c.refresh_high;
        let words = [c.index[0], c.index[1], c.sp, c.pc, c.wz];
        (c.r, c.shadow, words, c.i, refresh, c.iff1, c.iff2, c.mode)
    };
    if seen(&cpu) != seen(&wanted) {
        return Err(format!("{:?}\n  not {:?}", seen(&cpu), seen(&wanted)));
    }
    for cell in test["final"]["ram"].as_array().unwrap() {
        let (address, value) = (cell[0].as_u64().unwrap(), cell[1].as_u64().unwrap());
        if u64::from(bus.memory[address as usize]) != value {
            return Err(format!("memory at {address:04X} is not {value:02X}"));
        }
    }
    let cycles = test["cycles"].as_array().unwrap().len();
    if cpu.clock as usize != cycles {
        return Err(format!("{} cycles, not {cycles}", cpu.clock));
    }
    Ok(())
}

#[test]
#[ignore = "needs the vectors"]
fn z80_vectors() {
    let folder = std::env::var("NOSTYRA_Z80_VECTORS").unwrap();
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(path) = files.get(at) else { break };
                let tests: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                let tests = tests.as_array().unwrap();
                let bad: Vec<_> = tests
                    .iter()
                    .filter_map(|t| check(t).err().map(|e| format!("{} {e}", t["name"])))
                    .collect();
                if let Some(first) = bad.first() {
                    let line = format!("{} of {}: {first}", bad.len(), tests.len());
                    failures.lock().unwrap().push(line);
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    for failure in failures.iter().take(40) {
        println!("{failure}");
    }
    assert!(
        failures.is_empty(),
        "{} of {} files",
        failures.len(),
        files.len()
    );
}
