//! Runs a disc or a program: `play <file> [fields] [every n fields a line]`.

use std::path::Path;
use std::time::Instant;

use nostyra_gamecube::console::Console;
use nostyra_gamecube::disc::Disc;

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let file = args.next().ok_or("which file?")?;
    let fields: u64 = args.next().and_then(|n| n.parse().ok()).unwrap_or(600);
    let every: u64 = args.next().and_then(|n| n.parse().ok()).unwrap_or(60);
    let mut console = Console::new();
    if file.ends_with(".dol") {
        console.start_dol(&std::fs::read(&file).map_err(|e| e.to_string())?)?;
    } else {
        console.start_disc(Disc::open(Path::new(&file)).map_err(|e| e.to_string())?)?;
    }
    let (mut counts, mut load) = (console.counts, console.gx.load);
    let mut start = Instant::now();
    for field in 1..=fields {
        console.run_field();
        if field % every == 0 {
            let (c, l) = (console.counts, console.gx.load);
            let per = |a: u64, b: u64| (a - b) as f64 / every as f64;
            println!(
                "{field:5} pc {:08X} {:6.2} M ins, idle {:3.0} %, {:4.1} int, {:6.0} draws {:7.0} vert {:7.0} tri {:4.1} copies, {:.1} ms",
                console.cpu.pc,
                per(c.instructions, counts.instructions) / 1e6,
                per(c.idle_cycles, counts.idle_cycles) / 81_081.0,
                per(c.interrupts, counts.interrupts),
                per(l.draws, load.draws),
                per(l.vertices, load.vertices),
                per(l.triangles, load.triangles),
                per(l.copies + l.texture_copies, load.copies + load.texture_copies),
                start.elapsed().as_secs_f64() * 1000.0 / every as f64,
            );
            (counts, load) = (c, l);
            start = Instant::now();
        }
    }
    for note in &console.notes {
        println!("note: {note}");
    }
    for lost in &console.gx.lost {
        println!("not a command: {lost}");
    }
    // `RAM=file` keeps the memory for a look at it.
    if let Ok(path) = std::env::var("RAM") {
        std::fs::write(path, &console.ram).map_err(|e| e.to_string())?;
        let cpu = &console.cpu;
        println!(
            "pc {:08X} lr {:08X} msr {:08X} gpr {:08X?}",
            cpu.pc, cpu.lr, cpu.msr, cpu.gpr
        );
        let mut frame = cpu.gpr[1];
        for _ in 0..12 {
            let back = console.read32(frame);
            print!(" <- {:08X}", console.read32(back.wrapping_add(4)));
            if back == 0 || back == u32::MAX {
                break;
            }
            frame = back;
        }
        println!();
        println!("{}", console.gx.describe());
        let hw = |at: u32| console.hw.get32(at);
        println!(
            "PI {:08X} mask {:08X} PE {:04X}",
            hw(0x3000),
            hw(0x3004),
            console.hw.get(0x100A)
        );
        println!(
            "CP {:04X?}",
            (0..32).map(|i| console.hw.get(i * 2)).collect::<Vec<_>>()
        );
    }
    println!("text: {}", console.exi.text);
    let log = &console.dsp.log;
    println!(
        "{} words to the DSP: {:08X?}",
        log.len(),
        &log[..log.len().min(60)]
    );
    println!("stages: {:?}", console.gx.load.stages);
    Ok(())
}
