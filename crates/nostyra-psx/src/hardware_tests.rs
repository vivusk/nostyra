//! Compares with what real consoles do. The test programs and their logs are not part of
//! this repository: set `PSX_TEST_PROGRAMS` to a folder with a release of
//! github.com/JaCzekanski/ps1-tests, and run the tests with `--ignored`.
#![allow(clippy::unwrap_used, clippy::expect_used)] // helpers outside #[test] functions

use std::path::PathBuf;

use crate::console::Console;
use crate::gte::Gte;

fn file(name: &str) -> PathBuf {
    let folder = std::env::var("PSX_TEST_PROGRAMS").expect("PSX_TEST_PROGRAMS is not set");
    PathBuf::from(folder).join(name)
}

/// Runs a program until it says that it is done, and returns what it printed.
fn output(name: &str) -> String {
    let program = std::fs::read(file(name)).unwrap();
    let mut console = Console::new(false);
    console.printed = Some(Vec::new());
    assert!(console.start_program(&program));
    for _ in 0..3000 {
        console.run_frame();
        if console.printed.as_ref().unwrap().ends_with(b"Done.\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(console.printed.as_ref().unwrap()).into_owned();
    if std::env::var("PSX_TEST_SHOW").is_ok() {
        println!("{text}");
    }
    text
}

/// Every command with random registers: 1150 results of a real GTE.
#[test]
#[ignore = "needs the test programs, see above"]
fn gte_results_are_those_of_the_hardware() {
    let path = file("gte-fuzz/gte_valid_0xc0ffee_50.log");
    let mut gte = Gte::default();
    let mut wrong = Vec::new();
    let mut name = String::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let register = |line: &str| {
            let (register, value) = line.split_once("] = 0x").unwrap();
            let register = register.split_once('[').unwrap().1.parse::<u8>().unwrap();
            (register, u32::from_str_radix(value.trim(), 16).unwrap())
        };
        if line.starts_with("> ") {
            let (register, value) = register(line);
            gte.write(register, value);
        } else if let Some(command) = line.strip_prefix("GTE 0x") {
            name = line.to_owned();
            let field = |name: &str| {
                let at = command.find(name).unwrap() + name.len() + 1;
                command[at..at + 1].parse::<u32>().unwrap()
            };
            let opcode = u32::from_str_radix(&command[..2], 16).unwrap()
                | field("sf") << 19
                | field("mx") << 17
                | field("vx") << 15
                | field("tx") << 13
                | field("lm") << 10;
            gte.run(opcode);
        } else if line.starts_with("< ") {
            let (register, value) = register(line);
            let ours = gte.read(register);
            if ours != value {
                wrong.push(format!("{name}: {register} is {ours:#x}, not {value:#x}"));
            }
        }
    }
    let shown = &wrong[..wrong.len().min(40)];
    assert!(wrong.is_empty(), "{} wrong: {shown:#?}", wrong.len());
}

/// Programs that judge themselves.
#[test]
#[ignore = "needs the test programs, see above"]
fn test_programs_pass() {
    let mut failed = Vec::new();
    for name in [
        "cpu/cop/cop.exe",
        "cpu/code-in-io/code-in-io.exe",
        "gte/test-all/test-all.exe",
        "dma/otc-test/otc-test.exe",
    ] {
        let text = output(name);
        failed.extend(
            text.lines()
                .filter(|line| line.contains("fail"))
                .map(|line| format!("{name}: {line}")),
        );
        if !text.contains("Done.") {
            failed.push(format!("{name}: not finished: {text}"));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// Video memory after programs that draw. The numbers were taken when a comparison with the
/// `vram.png` of each program, from a real console, showed no difference but these: `lines`
/// has 64 pixels of other colours, in pieces of a line that starts with colour 0, and in
/// `transparency` the console's memory is white where the program draws nothing.
#[test]
#[ignore = "needs the test programs, see above"]
fn pictures_are_those_of_the_hardware() {
    let mut wrong = Vec::new();
    for (name, expected) in [
        ("triangle", 0xa1c558a466507d56),
        ("quad", 0x6f3c652377236b65),
        ("lines", 0x802df69519a0ccc8),
        ("rectangles", 0x36ae789d0f519b54),
        ("clipping", 0xd2848b88ad6376a5),
        ("transparency", 0x1d8d521c86b6c325),
        ("uv-interpolation", 0xb61825f4d5bba173),
        ("texture-flip", 0xbfdca026d129668f),
        ("texture-overflow", 0x7096f4fdf06e3ed9),
        ("clut-cache", 0x40ad1698e04168a7),
        ("vram-to-vram-overlap", 0xca5c06cda89f505d),
    ] {
        let path = file(&format!("gpu/{name}/{name}.exe"));
        let mut console = Console::new(false);
        assert!(console.start_program(&std::fs::read(path).unwrap()));
        for _ in 0..200 {
            console.run_frame();
        }
        let hash = console
            .vram()
            .iter()
            .fold(0xCBF2_9CE4_8422_2325_u64, |hash, &pixel| {
                (hash ^ u64::from(pixel)).wrapping_mul(0x100_0000_01B3)
            });
        if hash != expected {
            wrong.push(format!("(\"{name}\", {hash:#x}),"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
