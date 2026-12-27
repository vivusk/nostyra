//! Runs a disc twice at the same time, with the interpreter and with translated code, and
//! stops at the first difference.
//!
//! `lockstep <file> <fields> [exact from slice]`

use std::path::Path;
use std::time::{Duration, Instant};

use nostyra_gamecube_libretro::console::Console;
use nostyra_gamecube_libretro::cpu::Cpu;
use nostyra_gamecube_libretro::disc::Disc;
use nostyra_gamecube_libretro::jit::Jit;

fn start(path: &str) -> Result<Console, String> {
    let mut console = Console::new();
    if path.ends_with(".dol") {
        console.start_dol(&std::fs::read(path).map_err(|e| e.to_string())?)?;
    } else {
        console = nostyra_gamecube_libretro::wii::start(
            Disc::open(Path::new(path)).map_err(|e| e.to_string())?,
        )?;
    }
    Ok(console)
}

/// Numbers that are not numbers count as equal.
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || cfg!(target_arch = "aarch64") && a.is_nan() && b.is_nan()
}

fn differences(a: &Cpu, b: &Cpu) -> Vec<String> {
    let mut list = Vec::new();
    let mut word = |name: String, a: u32, b: u32| {
        if a != b {
            list.push(format!("{name} {a:08X} {b:08X}"));
        }
    };
    for i in 0..32 {
        word(format!("r{i}"), a.gpr[i], b.gpr[i]);
    }
    word("cr".into(), a.cr(), b.cr());
    word("xer".into(), a.xer(), b.xer());
    word("pc".into(), a.pc, b.pc);
    word("lr".into(), a.lr, b.lr);
    word("ctr".into(), a.ctr, b.ctr);
    word("msr".into(), a.msr, b.msr);
    word("fpscr".into(), a.fpscr, b.fpscr);
    word("slice".into(), a.slice as u32, b.slice as u32);
    for i in 0..32 {
        for j in 0..2 {
            if !same(a.ps[i][j], b.ps[i][j]) {
                list.push(format!("f{i}.{j} {:?} {:?}", a.ps[i][j], b.ps[i][j]));
            }
        }
    }
    list
}

fn main() -> Result<(), String> {
    let mut arguments = std::env::args().skip(1);
    let path = arguments.next().ok_or("which file?")?;
    let mut number = || arguments.next().and_then(|n| n.parse::<u64>().ok());
    let fields = number().unwrap_or(100);
    let exact = number().unwrap_or(u64::MAX);
    let (mut slow, mut fast) = (start(&path)?, start(&path)?);
    // Skipping rounds must change nothing.
    slow.rounds.off = true;
    fast.jit = Some(Box::new(
        Jit::of(fast.hw.model).ok_or("no memory for code")?,
    ));
    let mut times = [Duration::ZERO; 2];
    let mut slices = 0u64;
    let mut field = 0;
    while slow.fields < fields {
        if slices == exact {
            (slow.longest_slice, fast.longest_slice) = (1, 1);
        }
        let before = slow.cpu.clone();
        for (console, time) in [&mut slow, &mut fast].into_iter().zip(&mut times) {
            let start = Instant::now();
            console.run_slice();
            *time += start.elapsed();
        }
        slices += 1;
        let mut list = differences(&slow.cpu, &fast.cpu);
        // Memory at every field, or after every block of the exact part.
        if slow.fields != field || slices > exact && slices.is_multiple_of(64) {
            field = slow.fields;
            if slow.ram != fast.ram {
                let at = slow.ram.iter().zip(&fast.ram).position(|(a, b)| a != b);
                list.push(format!("memory at {:08X}", at.unwrap_or(0) | 0x8000_0000));
            }
        }
        if !list.is_empty() {
            println!("slice {slices}, field {field}: {}", list.join(", "));
            println!("started at {:08X} lr {:08X}", before.pc, before.lr);
            for i in 0..40 {
                let pc = before.pc + i * 4;
                println!("{pc:08X} {:08X}", slow.code_at(pc).unwrap_or(0));
            }
            println!("before r {:08X?}", before.gpr);
            return Err("the two differ".into());
        }
    }
    println!(
        "{field} fields, {slices} slices, {} instructions: the same; interpreter {:.2} ms, translated {:.2} ms a field; {:?}",
        slow.counts.instructions,
        times[0].as_secs_f64() * 1000.0 / fields as f64,
        times[1].as_secs_f64() * 1000.0 / fields as f64,
        fast.jit.as_ref().map(|jit| jit.work),
    );
    Ok(())
}
