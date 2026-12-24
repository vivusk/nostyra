//! Runs hardware test ROMs that are not part of this repository: set `GBA_TEST_ROMS` to a
//! folder with github.com/jsmolka/gba-tests. Without it there is nothing to do.

use std::path::Path;

use crate::cartridge::Cartridge;
use crate::console::Console;

/// They leave the number of the test that failed in R12.
#[test]
fn hardware_test_roms_pass() {
    let Ok(folder) = std::env::var("GBA_TEST_ROMS") else {
        return;
    };
    // Missing: "nes", which writes over the instructions that come next and expects the
    // old ones to run, and "save/none": whatever does not name its memory gets SRAM.
    let names = [
        "arm/arm",
        "thumb/thumb",
        "memory/memory",
        "bios/bios",
        "unsafe/unsafe",
        "save/sram",
        "save/flash64",
        "save/flash128",
    ];
    let failed = names.map(|name| {
        let path = Path::new(&folder).join(format!("{name}.gba"));
        let rom = std::fs::read(&path).expect("no such ROM");
        let mut console = Console::new(&Cartridge::parse(&rom).expect("no ROM"));
        for _ in 0..30 {
            console.run_frame(0, false);
        }
        (name, console.cpu.r[12])
    });
    assert_eq!(failed, names.map(|name| (name, 0)));
}
