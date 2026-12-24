//! Runs a PS-X EXE without a disc and shows what it prints:
//! `cargo run --release -p nostyra-psx --example run_program -- <file.exe> [frames]`.

use nostyra_psx_libretro::console::Console;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args
        .first()
        .ok_or("usage: run_program <file.exe> [frames]")?;
    let frames = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(600);
    let mut console = Console::new(false);
    console.keep_printed_text();
    if !console.start_program(&std::fs::read(path)?) {
        return Err("not an executable".into());
    }
    for _ in 0..frames {
        console.run_frame();
        print!("{}", console.printed_text());
    }
    Ok(())
}
