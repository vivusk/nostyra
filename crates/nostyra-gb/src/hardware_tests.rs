//! Runs test programs that others wrote to check emulators against real consoles.
//!
//! None of them are in the repository. Point `NOSTYRA_GB_TEST_ROMS` at a folder with the
//! suites (mooneye, gbmicrotest, blargg); without it these tests only leave a note:
//! `NOSTYRA_GB_TEST_ROMS=<dir> cargo test --release -p nostyra-gb hardware -- --nocapture`

use std::path::{Path, PathBuf};

use crate::cartridge::Cartridge;
use crate::console::Console;

fn folder(name: &str) -> Option<PathBuf> {
    let Some(root) = std::env::var_os("NOSTYRA_GB_TEST_ROMS") else {
        eprintln!("skipped: NOSTYRA_GB_TEST_ROMS is not set");
        return None;
    };
    Some(Path::new(&root).join(name))
}

fn roms(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(roms(&path));
        } else if path.extension().is_some_and(|e| e == "gb" || e == "gbc") {
            found.push(path);
        }
    }
    found.sort();
    found
}

fn console(path: &Path, color: bool) -> Option<Console> {
    let mut cartridge = Cartridge::parse(&std::fs::read(path).unwrap()).ok()?;
    cartridge.color = color;
    Some(Console::new(&cartridge))
}

/// Mooneye programs send six numbers over the link port: Fibonacci's if all went well.
fn mooneye(path: &Path, color: bool) -> bool {
    let Some(mut console) = console(path, color) else {
        return false;
    };
    for _ in 0..60 * 20 {
        console.run_frame(0, false);
        if console.bus.serial.sent.len() >= 6 {
            break;
        }
    }
    console.bus.serial.sent.ends_with(&[3, 5, 8, 13, 21, 34])
}

/// Is a program meant for this console? Names end in the models they are for.
fn fits(name: &str, color: bool) -> bool {
    let Some((_, models)) = name.rsplit_once('-') else {
        return true;
    };
    let models = models.trim_end_matches(".gb");
    let has = |c| models.contains(c);
    if color {
        models.starts_with("cgb") && !models.ends_with("cgb0")
            || models == "C"
            || !has('G') && !has('S') && !has('g')
    } else {
        models.contains("dmgABC")
            || models == "GS"
            || models == "G"
            || models == "dmgABCmgb"
            || !(has('C') || has('S') || has('A') || has('g'))
    }
}

fn report(name: &str, results: &[(String, bool)]) {
    let failed: Vec<&str> = results
        .iter()
        .filter(|r| !r.1)
        .map(|r| r.0.as_str())
        .collect();
    println!(
        "{name}: {} of {} pass",
        results.len() - failed.len(),
        results.len()
    );
    for name in failed {
        println!("    fails: {name}");
    }
}

#[test]
fn hardware_mooneye() {
    let Some(folder) = folder("mooneye-test-suite") else {
        return;
    };
    for color in [false, true] {
        for part in ["acceptance", "emulator-only", "misc"] {
            let root = folder.join(part);
            let results: Vec<(String, bool)> = roms(&root)
                .iter()
                .filter(|path| fits(&path.file_name().unwrap().to_string_lossy(), color))
                .map(|path| {
                    let name = path.strip_prefix(&root).unwrap().display().to_string();
                    (name, mooneye(path, color))
                })
                .collect();
            report(&format!("mooneye {part}, color {color}"), &results);
        }
    }
}

#[test]
fn hardware_gbmicrotest() {
    let Some(folder) = folder("gbmicrotest") else {
        return;
    };
    let results: Vec<(String, bool)> = roms(&folder)
        .iter()
        .filter_map(|path| {
            let mut console = console(path, false)?;
            for _ in 0..30 {
                console.run_frame(0, false);
            }
            let [found, expected, verdict] = [0, 1, 2].map(|i| console.bus.hram[i]);
            let name = path.file_name().unwrap().to_string_lossy();
            // Some programs only show something.
            (verdict != 0).then(|| {
                (
                    format!("{name}: {found:#04x}, not {expected:#04x}"),
                    verdict == 1,
                )
            })
        })
        .collect();
    report("gbmicrotest", &results);
}

/// Text on the screen, for programs that print with ASCII tiles.
fn screen_text(console: &Console) -> String {
    let map = &console.bus.ppu.vram[0x1800..0x1C00];
    map.chunks(32)
        .take(18)
        .map(|row| {
            row[..20]
                .iter()
                .map(|&t| {
                    if (32..127).contains(&t) {
                        t as char
                    } else {
                        ' '
                    }
                })
                .collect::<String>()
        })
        .map(|row| row.trim_end().to_owned())
        .filter(|row| !row.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

#[test]
fn hardware_blargg() {
    let Some(folder) = folder("blargg") else {
        return;
    };
    for path in roms(&folder) {
        let name = path.strip_prefix(&folder).unwrap().display().to_string();
        for color in [false, true] {
            if name.contains("dmg") && color || name.contains("cgb") && !color {
                continue;
            }
            let Some(mut console) = console(&path, color) else {
                continue;
            };
            for _ in 0..60 * 60 {
                console.run_frame(0, false);
            }
            let text = screen_text(&console);
            let ram: String = console
                .battery_ram()
                .iter()
                .skip(4)
                .take_while(|&&b| b != 0 && b < 128)
                .map(|&b| if b == b'\n' { ' ' } else { b as char })
                .collect();
            println!("{name} (color {color}): {text} {ram}");
        }
    }
}
