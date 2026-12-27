//! Whatever is done to a card, its table and its folders stay whole: against a plain model
//! of files, with the card pulled out in the middle, and with damaged cards. Then whole
//! programs, whose right answers are those of the console's own modules.

use super::entry::Time;
use super::open::{Caller, Desk};
use super::volume::{result, Volume, CLUSTER, PAGE_BYTES};
use crate::console::{Console, Way};
use crate::side::card::{BYTES, PAGE};
use std::collections::BTreeMap;

const READ: u32 = 1;
const WRITE: u32 = 2;
const CREATE: u32 = 0x200;
const FOLDER: u32 = 0x40;
const NAME: u32 = 0x10;
const BY: Caller = Caller {
    new: true,
    port: 0,
    now: NOW,
};
const NOW: Time = [0, 1, 2, 3, 4, 5, 0xD6, 7];

/// What is on a card: folders have no content.
type Files = BTreeMap<String, Option<Vec<u8>>>;

struct Dice(u64);

impl Dice {
    fn throw(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % sides
    }

    fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| self.throw(256) as u8).collect()
    }
}

fn new_card() -> Vec<u8> {
    let mut card = vec![0xFF; BYTES];
    Desk::default().format(&mut card, BY);
    card
}

/// Makes a file, or puts something behind what it has.
fn write(desk: &mut Desk, volume: &mut Volume, path: &str, flags: u32, parts: &[&[u8]]) -> i32 {
    let mut all = || {
        let file = desk.open(volume, BY, path.as_bytes(), flags | WRITE)?;
        desk.seek(volume, file, 0, 2)?;
        for part in parts {
            desk.write(volume, BY, file, part)?;
        }
        desk.close(volume, BY, file)
    };
    all().map_or_else(|error| error, |done| done as i32)
}

fn read(volume: &mut Volume, path: &str) -> Vec<u8> {
    let mut desk = Desk::default();
    let file = desk.open(volume, BY, path.as_bytes(), READ);
    desk.read(volume, file.expect("opens"), 1 << 24)
        .expect("reads")
}

/// Walks through a card. Every cluster belongs to one file or folder; `lost` says whether
/// some may be used by nothing, as after a write that was cut off.
fn look_through(card: &mut [u8], lost: bool) -> Files {
    for page in card.chunks(PAGE) {
        for (i, part) in page[..PAGE_BYTES].chunks(128).enumerate() {
            let given = &page[PAGE_BYTES + i * 3..][..3];
            let is_empty = page.iter().all(|byte| *byte == 0xFF);
            assert!(is_empty || super::volume::checks(part) == given);
        }
    }
    let mut volume = Volume::open(card).expect("has a format");
    let mut files = Files::new();
    let mut used = vec![0; 8];
    let mut folders = vec![(0, String::new())];
    while let Some((folder, way)) = folders.pop() {
        let chain = volume.chain(folder).expect("a whole chain");
        used.extend(&chain);
        let children = volume.children(folder).expect("a whole folder");
        for (_, entry) in children {
            let path = format!("{way}/{}", String::from_utf8_lossy(entry.name()));
            let content = if entry.is_folder() {
                folders.push((entry.cluster(), path.clone()));
                None
            } else {
                let chain = volume.chain(entry.cluster()).expect("a whole chain");
                let wanted = (entry.length() as usize).div_ceil(CLUSTER);
                assert!(chain.len() == wanted || lost && chain.len() > wanted);
                used.extend(&chain);
                Some(read(&mut volume, &path))
            };
            assert!(files.insert(path, content).is_none(), "one of each name");
        }
    }
    let used = &mut used[8..];
    used.sort_unstable();
    assert!(used.windows(2).all(|two| two[0] != two[1]), "shared");
    let free = volume.free(usize::MAX).expect("a whole table");
    assert!(free
        .iter()
        .all(|cluster| used.binary_search(cluster).is_err()));
    assert!(lost || free.len() + used.len() == 8001);
    files
}

#[test]
fn files_stay_what_they_are() {
    let mut dice = Dice(0x1234_5678_9ABC_DEF1);
    let mut card = new_card();
    let mut model = Files::new();
    let mut desk = Desk::default();
    for step in 0..600 {
        let mut volume = Volume::open(&mut card).expect("has a format");
        let folders = ["", "/A", "/B", "/A/C"];
        let folder = folders[dice.throw(4)];
        let path = format!("{folder}/{}", dice.throw(9));
        let there = model.contains_key(folder) || folder.is_empty();
        let size = dice.throw(5000);
        let data = dice.bytes(size);
        let (one, two) = data.split_at(size / 3);
        match dice.throw(8) {
            0 => {
                let done = desk.open(&mut volume, BY, folder.as_bytes(), FOLDER);
                let above = folder != "/A/C" || model.contains_key("/A");
                let right = !there && above;
                assert_eq!(done, if right { Ok(0) } else { Err(result::NO_ENTRY) });
                if right {
                    model.insert(folder.into(), None);
                }
            }
            1..=3 => {
                let done = write(&mut desk, &mut volume, &path, CREATE, &[one, two]);
                assert_eq!(done, if there { 0 } else { result::NO_ENTRY });
                if there {
                    model.insert(path, Some(data));
                }
            }
            4 => {
                let done = write(&mut desk, &mut volume, &path, 0, &[one, two]);
                if let Some(Some(old)) = model.get_mut(&path) {
                    old.extend(data);
                    assert_eq!(done, 0);
                } else {
                    assert_eq!(done, result::NO_ENTRY);
                }
            }
            5 => {
                // Into the middle, or behind the end.
                let Some(Some(old)) = model.get_mut(&path) else {
                    continue;
                };
                let at = dice.throw(old.len() + 3000);
                let file = desk.open(&mut volume, BY, path.as_bytes(), WRITE).unwrap();
                desk.seek(&volume, file, at as i32, 0).unwrap();
                desk.write(&mut volume, BY, file, &data).unwrap();
                desk.close(&mut volume, BY, file).unwrap();
                if !data.is_empty() {
                    old.resize(old.len().max(at + size), 0);
                    old[at..at + size].copy_from_slice(&data);
                }
            }
            6 => {
                let path = if dice.throw(6) == 0 { folder } else { &path };
                let inside = format!("{path}/");
                let empty = !model.keys().any(|name| name.starts_with(&inside));
                let right = match model.contains_key(path) {
                    false => Err(result::NO_ENTRY),
                    true if empty => Ok(0),
                    true => Err(result::NOT_EMPTY),
                };
                assert_eq!(desk.delete(&mut volume, BY, path.as_bytes()), right);
                if right.is_ok() {
                    model.remove(path);
                }
            }
            _ => {
                let name = dice.throw(9).to_string();
                let to = format!("{folder}/{name}");
                if !model.contains_key(&path) {
                    continue;
                }
                let right = !model.contains_key(&to);
                assert_eq!(rename(&mut desk, &mut volume, &path, &name).is_ok(), right);
                if right {
                    let content = model.remove(&path).unwrap();
                    model.insert(to, content);
                }
            }
        }
        if step % 40 == 39 {
            assert!(look_through(&mut card, false) == model, "step {step}");
        }
    }
}

fn rename(desk: &mut Desk, volume: &mut Volume, path: &str, name: &str) -> Result<u32, i32> {
    let mut to = [0; 64];
    to[32..32 + name.len()].copy_from_slice(name.as_bytes());
    desk.change(volume, BY, path.as_bytes(), NAME, &to)
}

/// Does something and pulls the card out after every single block of it. Nothing but
/// `path` may be different then, and that is as it was, as it is to be, or on its way.
fn pull_out(card: &[u8], path: &str, action: impl Fn(&mut Desk, &mut Volume)) {
    let mut before = look_through(&mut card.to_vec(), true);
    let old = before.remove(path);
    let mut done = card.to_vec();
    action(&mut Desk::default(), &mut Volume::open(&mut done).unwrap());
    let new = look_through(&mut done, true).remove(path);
    assert!(old != new);
    for blocks in 0.. {
        let mut card = card.to_vec();
        let mut volume = Volume::open(&mut card).unwrap();
        volume.blocks_left = blocks;
        action(&mut Desk::default(), &mut volume);
        let is_done = volume.blocks_left > 0;
        let mut now = look_through(&mut card, true);
        let is = now.remove(path);
        let on_its_way = match (&is, &new) {
            (Some(Some(is)), Some(Some(new))) => new.starts_with(is),
            _ => false,
        };
        assert!(is == old || is == new || on_its_way, "{blocks} blocks");
        assert!(now == before, "{blocks} blocks");
        // The card works as before.
        let mut volume = Volume::open(&mut card).unwrap();
        let again = write(&mut Desk::default(), &mut volume, "/new", CREATE, &[b"x"]);
        assert_eq!(again, 0);
        assert_eq!(look_through(&mut card, true)["/new"], Some(b"x".to_vec()));
        if is_done {
            assert!(blocks > 0 && is == new);
            break;
        }
    }
}

#[test]
fn a_card_that_is_pulled_out_loses_nothing_old() {
    let mut dice = Dice(77);
    let mut card = new_card();
    let mut volume = Volume::open(&mut card).unwrap();
    let mut desk = Desk::default();
    desk.open(&mut volume, BY, b"/A", FOLDER).unwrap();
    for name in ["/A/1", "/A/2", "/3"] {
        let data = dice.bytes(9000);
        assert_eq!(write(&mut desk, &mut volume, name, CREATE, &[&data]), 0);
    }
    let data = &dice.bytes(40_000);
    pull_out(&card, "/B", |desk, volume| {
        let _ = desk.open(volume, BY, b"/B", FOLDER);
    });
    pull_out(&card, "/A/new", |desk, volume| {
        write(desk, volume, "/A/new", CREATE, &[data, data]);
    });
    pull_out(&card, "/A/1", |desk, volume| {
        write(desk, volume, "/A/1", 0, &[data]);
    });
    pull_out(&card, "/A/2", |desk, volume| {
        let _ = desk.delete(volume, BY, b"/A/2");
    });
    // A file that gets another name has one of the two.
    for blocks in 0..3 {
        let mut card = card.clone();
        let mut before = look_through(&mut card, false);
        let mut volume = Volume::open(&mut card).unwrap();
        volume.blocks_left = blocks;
        let _ = rename(&mut Desk::default(), &mut volume, "/3", "4");
        let mut now = look_through(&mut card, false);
        let content = now.remove("/3").or_else(|| now.remove("/4"));
        assert!(content == before.remove("/3") && now == before);
    }
}

#[test]
fn a_full_card_says_so() {
    let mut card = new_card();
    let mut volume = Volume::open(&mut card).unwrap();
    let mut desk = Desk::default();
    let all = vec![7; 9 << 20];
    assert_eq!(
        write(&mut desk, &mut volume, "/A", CREATE, &[&all]),
        result::FULL
    );
    assert_eq!(volume.free(1), Ok(vec![]));
    // One entry fits next to the first one's; its content does not.
    assert_eq!(
        write(&mut desk, &mut volume, "/B", CREATE, &[b"x"]),
        result::FULL
    );
    assert_eq!(desk.open(&mut volume, BY, b"/C", FOLDER), Err(result::FULL));
    assert_eq!(desk.delete(&mut volume, BY, b"/A"), Ok(0));
    assert_eq!(look_through(&mut card, false).len(), 1);
}

#[test]
fn damaged_cards_are_no_trouble() {
    let mut dice = Dice(99);
    let mut good = new_card();
    let mut volume = Volume::open(&mut good).unwrap();
    let mut desk = Desk::default();
    desk.open(&mut volume, BY, b"/A", FOLDER).unwrap();
    for name in ["/A/1", "/A/2", "/A/3"] {
        write(&mut desk, &mut volume, name, CREATE, &[&[1; 3000]]);
    }
    // The first page, the table and the first folders.
    let places = [0..0x180, 16 * PAGE..19 * PAGE, 82 * PAGE..92 * PAGE];
    for _ in 0..300 {
        let mut card = good.clone();
        for _ in 0..1 + dice.throw(12) {
            let place = places[dice.throw(3)].clone();
            let at = place.start + dice.throw(place.len());
            card[at] = [0, 1, 0x7F, 0xFF, dice.throw(256) as u8][dice.throw(5)];
        }
        let Ok(mut volume) = Volume::open(&mut card) else {
            continue;
        };
        let mut desk = Desk::default();
        let _ = volume.free(usize::MAX);
        let _ = desk.enter(&volume, BY, b"/A");
        let _ = desk.list(&volume, BY, b"/A/*", false, 100);
        let _ = desk.places_left(&volume, BY, b"/A");
        write(&mut desk, &mut volume, "/A/1", 0, &[&[2; 3000]]);
        write(&mut desk, &mut volume, "/A/4", CREATE, &[&[2; 3000]]);
        let _ = rename(&mut desk, &mut volume, "/A/2", "5");
        let _ = desk.delete(&mut volume, BY, b"/A/3");
        let _ = desk.open(&mut volume, BY, b"/B", FOLDER);
    }
    // Something else than this file system stays as it is, and is not offered to be
    // formatted; what was never used is.
    let mut other = good.clone();
    other[0x28] = 1;
    assert!(Volume::open(&mut other).is_err_and(|error| error != result::NO_FORMAT));
    let empty = Volume::open(&mut vec![0xFF; BYTES]).err();
    assert_eq!(empty, Some(result::NO_FORMAT));
}

/// In the tests themselves, as tests in WebAssembly have no files.
static NEW: &[u8] = include_bytes!("../../../../../test-assets/roms/nostyra-test-ps2-cards.elf");
static OLD: &[u8] =
    include_bytes!("../../../../../test-assets/roms/nostyra-test-ps2-cards-old.elf");

/// Runs a program until it is done. Gives its card, and which order gave a wrong answer.
fn play(program: &[u8], way: Way, card: Option<Vec<u8>>, state_at: usize) -> (Vec<u8>, u32) {
    let start = |card| {
        let mut console = Console::new();
        console.way = way;
        assert!(console.side.insert_card(0, card));
        let entry = console.load_program_file(program).expect("a program");
        console.start_program(entry, 0, Vec::new());
        console
    };
    let mut console = start(card);
    let word = |console: &Console, i: usize| {
        let at = 0x0010_8000 + i * 4;
        u32::from_le_bytes(std::array::from_fn(|k| console.memory[at + k]))
    };
    let mut last = (0, 0);
    for field in 0..1500 {
        console.run_field();
        if field == state_at {
            let mut state = vec![0; console.state_size()];
            assert!(console.save_state(&mut state));
            console = start(None);
            assert!(console.load_state(&state));
        }
        let order = word(&console, 2);
        last = if order == last.0 {
            (order, last.1 + 1)
        } else {
            (order, 0)
        };
        if last.1 == 120 {
            break;
        }
    }
    assert_eq!(word(&console, 0).to_le_bytes(), *b"NSTY");
    assert!(last.0 > 0 && last.1 == 120, "it stands still at its end");
    let wrong = if word(&console, 3) == 0 {
        0
    } else {
        word(&console, 4) + 1
    };
    (console.side.card(0).expect("a card").to_vec(), wrong)
}

#[test]
fn programs_get_the_answers_of_the_built_in_modules() {
    for program in [NEW, OLD] {
        let (mut card, wrong) = play(program, Way::Interpreter, None, usize::MAX);
        assert_eq!(wrong, 0);
        let files = look_through(&mut card, false);
        assert_eq!(
            files.keys().collect::<Vec<_>>(),
            ["/NOSTYRA-TEST", "/NOSTYRA-TEST/data"]
        );
        // With translated code, and with a state while files are open.
        let (other, wrong) = play(program, Way::Translated, None, 90);
        assert!(wrong == 0 && other == card);
        // It leaves a card alone that has something on it.
        let (other, wrong) = play(program, Way::Translated, Some(card.clone()), usize::MAX);
        assert!(wrong != 0 && other == card);
    }
}
