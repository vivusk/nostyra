//! The functions of the BIOS for the drive, as the libraries of games use them.

use std::path::Path;

use nostyra_core_kit::{Input, Machine, Outputs};

use super::*;
use crate::bios::serve_drive;
use crate::console::Console;
use crate::disc_kit::{write_disc, Folder};

const PARAMETERS: u32 = 0x8C10_0000;
const RESULTS: u32 = 0x8C10_0010;
const TARGET: u32 = 0x8C10_0800;

const REQUEST: u32 = 0;
const ASK: u32 = 1;
const SERVE: u32 = 2;
const ABORT: u32 = 8;

struct Program {
    console: Console,
    folder: Folder,
}

impl Program {
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        write_disc(&folder.0, 1);
        let program = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../test-assets/roms/nostyra-test-dc-load.elf"
        );
        let mut console = Console::open(Path::new(program)).expect("program");
        console.bus.drive.discs = Discs::open(&folder.0.join("disc1.cue")).expect("disc");
        Self {
            console,
            folder,
        }
    }

    fn call(&mut self, function: u32, a: u32, b: u32) -> u32 {
        let memory = self.console.memory.parts();
        serve_drive(&mut self.console.bus, memory, function, a, b)
    }

    /// Asks for sectors. 0 if the drive takes nothing now.
    fn request(&mut self, command: u32, parameters: [u32; 4]) -> u32 {
        for (at, value) in (PARAMETERS..).step_by(4).zip(parameters) {
            self.console.memory.parts().write32(at, value);
        }
        self.call(REQUEST, command, PARAMETERS)
    }

    /// How it goes, and whether something is on its way.
    fn ask(&mut self, request: u32) -> (u32, u32) {
        let answer = self.call(ASK, request, RESULTS);
        (answer, self.console.memory.parts().read32(RESULTS + 12))
    }

    /// Long enough for each command here.
    fn wait(&mut self) {
        let outputs = Outputs {
            video: false,
            audio: false,
        };
        (0..15).for_each(|_| self.console.step(&Input::NONE, outputs));
    }
}

/// Two parts of a game use the drive: one waits for its sectors and looks now and then, the
/// other one tries until the drive takes its command. Shenmue does so at the first door.
#[test]
fn nobody_gets_the_drive_before_the_last_one_knows_how_it_went() {
    let mut program = Program::new("news");
    let first = program.request(command::READ_DMA, [150, 1, TARGET, 0]);
    assert_ne!(first, 0);
    program.call(SERVE, 0, 0);
    assert_eq!(program.request(command::STATUS, [0; 4]), 0, "it runs");
    program.wait();
    assert_eq!(program.request(command::STATUS, [0; 4]), 0, "nobody knows");
    assert_eq!(program.ask(first + 1).0, progress::NONE);
    assert_eq!(program.request(command::STATUS, [0; 4]), 0, "another one");
    assert_eq!(program.ask(first), (progress::DONE, 0));
    assert_eq!(program.ask(first).0, progress::NONE, "said only once");
    assert_ne!(program.request(command::STATUS, [0; 4]), 0);
}

/// Black-Matrix stops its voices in the middle of a sector when somebody reads faster than
/// they speak. The library looks whether something is on its way, ends that, and waits to hear
/// that it is over.
#[test]
fn a_command_that_is_ended_early_has_an_end() {
    for command in [command::READ, command::READ_DMA, command::STREAM_DMA] {
        let mut program = Program::new(&format!("abort{command}"));
        let first = program.request(command, [150, 2, TARGET, 0]);
        assert_eq!(program.ask(first), (progress::RUNNING, 0), "not begun");
        program.call(SERVE, 0, 0);
        assert_eq!(program.ask(first), (progress::RUNNING, 1));
        program.call(ABORT, first + 1, 0);
        assert_eq!(program.ask(first), (progress::RUNNING, 1), "another one");
        program.call(ABORT, first, 0);
        assert_eq!(program.ask(first), (progress::DONE, 0));
        // Nothing arrives any more, and the drive is free.
        program.wait();
        assert_eq!(program.console.memory.parts().read32(TARGET + 0x80), 0);
        assert_eq!(program.ask(first).0, progress::NONE);
        assert_ne!(program.request(command::STATUS, [0; 4]), 0);
    }
}

#[test]
fn ending_what_is_over_changes_nothing() {
    let mut program = Program::new("over");
    let first = program.request(command::READ, [150, 1, TARGET, 0]);
    program.call(SERVE, 0, 0);
    program.wait();
    program.call(ABORT, first, 0);
    assert_eq!(program.ask(first), (progress::DONE, 0));
    program.call(ABORT, first, 0);
    assert_eq!(program.ask(first).0, progress::NONE);
}

/// A phone's card with the disc on it is pulled out: the game hears that there is no disc, and
/// everything goes on when it is back.
#[test]
fn sectors_that_cannot_be_read_end_the_command() {
    let mut program = Program::new("gone");
    let file = program.folder.0.join("data1.bin");
    let all = std::fs::read(&file).expect("data");
    let cut = || {
        let file = std::fs::File::options().write(true).open(&file);
        file.and_then(|file| file.set_len(0)).expect("size");
    };
    for command in [command::READ, command::READ_DMA] {
        cut();
        let first = program.request(command, [150, 1, TARGET, 0]);
        program.call(SERVE, 0, 0);
        program.wait();
        assert_eq!(program.ask(first).0, progress::FAILED);
        let trouble = program.console.memory.parts().read32(RESULTS);
        assert_eq!(trouble, trouble::NO_DISC);

        std::fs::write(&file, &all).expect("data");
        let next = program.request(command, [150, 1, TARGET, 0]);
        program.call(SERVE, 0, 0);
        program.wait();
        assert_eq!(program.ask(next).0, progress::DONE);
    }
}
