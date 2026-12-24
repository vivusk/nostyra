//! Compares with what real consoles do. The test programs and their logs are not part of
//! this repository: set `PSX_TEST_PROGRAMS` to a folder with a release of
//! github.com/JaCzekanski/ps1-tests. Without it there is nothing to do.
#![allow(clippy::unwrap_used)] // helpers outside #[test] functions

use std::path::PathBuf;

use crate::console::Console;
use crate::gte::Gte;

fn file(name: &str) -> Option<PathBuf> {
    let folder = std::env::var("PSX_TEST_PROGRAMS").ok()?;
    Some(PathBuf::from(folder).join(name))
}

/// Runs a program until it says that it is done, and returns what it printed.
fn output(name: &str) -> Option<String> {
    let program = std::fs::read(file(name)?).unwrap();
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
    Some(text)
}

/// Every command with random registers: 1150 results of a real GTE.
#[test]
fn gte_results_are_those_of_the_hardware() {
    let Some(path) = file("gte-fuzz/gte_valid_0xc0ffee_50.log") else {
        return;
    };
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
fn test_programs_pass() {
    let mut failed = Vec::new();
    for name in [
        "cpu/cop/cop.exe",
        "cpu/code-in-io/code-in-io.exe",
        "gte/test-all/test-all.exe",
        "dma/otc-test/otc-test.exe",
    ] {
        let Some(text) = output(name) else { return };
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
