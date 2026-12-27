use super::*;
use crate::console::Way;
use crate::gs::memory::Pages;
use crate::gs::scene::Scene;
use crate::gs::Chip;
use content_file_source::{with_source, ContentFile, ContentFileSource};
use std::io;
use std::path::Path;
use std::rc::Rc;

/// Changes only together with `VERSION`: a released version keeps what it has.
const LAYOUT: u64 = 15_656_481_316_679_574_040;

/// In the program itself, as tests in WebAssembly have no files.
static TEST_DISC: &[u8] = include_bytes!("../../../../test-assets/roms/nostyra-test-ps2.iso");

struct TestDisc;

impl ContentFileSource for TestDisc {
    fn open(&self, _: &Path) -> io::Result<ContentFile> {
        Ok(Box::new(io::Cursor::new(TEST_DISC)))
    }

    fn len(&self, _: &Path) -> io::Result<u64> {
        Ok(TEST_DISC.len() as u64)
    }

    fn is_file(&self, _: &Path) -> bool {
        true
    }
}

fn start(way: Way) -> Console {
    let mut console = Console::new();
    console.way = way;
    with_source(Rc::new(TestDisc), || console.open(Path::new("test.iso")))
        .expect("the test disc starts");
    console.side.insert_card(0, None);
    console
}

/// Runs some fields. Gives what was heard.
fn run(console: &mut Console, fields: u32) -> Vec<i16> {
    let mut heard = Vec::new();
    for field in 0..fields {
        console.side.held[0].buttons = !(1 << (field % 16));
        console.run_field();
        heard.append(&mut console.take_sound());
    }
    heard
}

fn save(console: &mut Console) -> Vec<u8> {
    let mut state = vec![0; console.state_size()];
    assert!(console.save_state(&mut state));
    state
}

/// Makes the header fit a body that was changed.
fn seal(state: &mut [u8]) {
    let (header, body) = state.split_at_mut(HEADER);
    header[12..16].copy_from_slice(&(body.len() as u32).to_le_bytes());
    header[24..].copy_from_slice(&sum(body).to_le_bytes());
}

#[test]
fn a_released_layout_stays() {
    let mut console = Console::new();
    let mut codec = Codec::describe();
    console.sync(&mut codec);
    assert_eq!(codec.fingerprint(), LAYOUT, "raise VERSION");
}

#[test]
fn a_machine_goes_on_from_a_state_as_if_nothing_had_been() {
    let mut never = start(Way::Translated);
    run(&mut never, 20);
    let mut saved = start(Way::Interpreter);
    run(&mut saved, 20);
    let state = save(&mut saved);
    assert!(state == save(&mut never), "both ways are at the same place");
    let heard = run(&mut never, 20);
    let end = save(&mut never);
    assert!(run(&mut saved, 20) == heard && save(&mut saved) == end);
    for way in [Way::Interpreter, Way::Translated] {
        let mut new = start(way);
        // Programs of another moment are there and must not stay.
        run(&mut new, 3);
        let memory = new.memory.as_ptr();
        assert!(new.load_state(&state));
        assert_eq!(new.memory.as_ptr(), memory, "others look there");
        assert!(save(&mut new) == state);
        assert!(run(&mut new, 20) == heard);
        assert!(save(&mut new) == end);
    }
}

#[test]
fn what_is_no_state_of_this_game_changes_nothing() {
    let mut console = start(Way::Translated);
    run(&mut console, 5);
    let state = save(&mut console);
    run(&mut console, 5);
    let before = save(&mut console);
    for length in (0..=HEADER).chain([HEADER + 1, state.len() / 2, state.len() - 1]) {
        assert!(!console.load_state(&state[..length]), "{length} bytes");
        let mut short = state[..length].to_vec();
        if length >= HEADER {
            seal(&mut short);
            assert!(!console.load_state(&short), "{length} bytes, sealed");
        }
    }
    let places = (0..HEADER).chain([HEADER, state.len() / 2, state.len() - 1]);
    for at in places {
        let mut other = state.clone();
        other[at] ^= 0x10;
        assert!(!console.load_state(&other), "byte {at}");
    }
    let mut longer = state.clone();
    longer.push(0);
    seal(&mut longer);
    assert!(!console.load_state(&longer));
    assert!(save(&mut console) == before);
    // What a frontend leaves behind the end does not matter.
    let mut roomy = state.clone();
    roomy.resize(state.len() + 100, 7);
    assert!(console.load_state(&roomy));
    assert!(save(&mut console) == state);
}

#[test]
fn a_damaged_state_never_stops_the_core() {
    let mut console = start(Way::Translated);
    run(&mut console, 10);
    let state = save(&mut console);
    let mut seed = 0x1234_5678_9ABC_DEF1u64;
    let mut random = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) as usize % below
    };
    for _ in 0..40 {
        let mut broken = state.clone();
        for _ in 0..1 << random(7) {
            // Almost all bytes are memory that is 0 and may be anything.
            let at = HEADER + random(state.len() - HEADER);
            let used = state[at..].iter().position(|byte| *byte != 0);
            broken[at + used.unwrap_or(0)] = random(256) as u8;
        }
        seal(&mut broken);
        if console.load_state(&broken) {
            run(&mut console, 2);
        }
    }
    assert!(console.load_state(&state));
}

/// A graphics card whose answers come later, and are all 5.
#[derive(Default)]
struct Slow {
    asked: Vec<Pages>,
    waits: bool,
}

impl Chip for Slow {
    fn draw(&mut self, _: Scene) {}

    fn read(&mut self, _: &Pages) -> Option<Vec<u8>> {
        None
    }

    fn ask(&mut self, pages: &Pages) {
        self.asked.push(*pages);
        self.waits = true;
    }

    fn answer(&mut self) -> Option<(Pages, Option<Vec<u8>>)> {
        if std::mem::take(&mut self.waits) || self.asked.is_empty() {
            return None;
        }
        let pages = self.asked.remove(0);
        let count = (0..512).filter(|page| pages.has(*page)).count();
        Some((pages, Some(vec![5; count * 8192])))
    }

    fn forget(&mut self) {
        self.asked.clear();
    }
}

#[test]
fn a_state_waits_for_the_graphics_card() {
    let mut console = start(Way::Translated);
    let before = save(&mut console);
    console.gs.chip = Some(Box::new(Slow::default()));
    console.gs.stale[1] = 1;
    assert_eq!(console.state_size(), 0, "the card has yet to answer");
    assert!(!console.save_state(&mut vec![0; before.len() * 2]));
    let state = save(&mut console);
    assert_eq!(console.gs.memory[64 * 64], 0x0505_0505);
    assert!(state != before);

    // An answer from before does not come into what was loaded.
    console.gs.stale[1] = 1;
    assert_eq!(console.state_size(), 0);
    assert!(console.load_state(&before));
    assert!(save(&mut console) == before);
}
