//! When both memory cards reach the disk, and how they pass between the two cores.

use super::*;

fn old_core() -> &'static CoreSpec {
    system_catalog::core(PSX.standard_core_id).unwrap()
}

/// Runs the test `name` of this file in a process of its own; `true` in that process.
/// PCSX ReARMed for macOS makes the process a traced one (`ptrace`, to be allowed its
/// recompiler). In such a process the end of any child stops everything, and other tests
/// start children.
fn in_own_process(name: &str) -> bool {
    const IS_THE_CHILD: &str = "NOSTYRA_TEST_IN_OWN_PROCESS";
    if std::env::var_os(IS_THE_CHILD).is_some() {
        return true;
    }
    let (_crate_name, module) = module_path!().split_once("::").unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([&format!("{module}::{name}"), "--exact", "--nocapture"])
        .env(IS_THE_CHILD, "1")
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
    let (result, errors) = (text(&output.stdout), text(&output.stderr));
    eprint!("{errors}");
    assert!(output.status.success(), "{result}");
    assert!(result.contains("1 passed"), "{result}");
    false
}

/// The app is flushed when it goes to the background and may be killed right after that:
/// nothing the core would do later counts.
#[test]
fn mobile_psx_every_flush_writes_both_cards() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSX)]) else {
        return;
    };
    let phone = Phone::new();
    let mut playing = phone.start(&NOSTYRA_PSX);
    playing.run(0, 30);
    playing.flush();
    assert!(!phone.saves.join(CARDS[1]).exists(), "nothing saved yet");
    for number in 1..=2 {
        playing.save_in_game();
        playing.flush();
        assert_eq!(phone.saved_numbers(), [number; 2], "before the core did it");
    }
    // The core writes the same again, and nothing is left behind.
    playing.run(0, 200);
    drop(playing);
    assert_eq!(phone.saved_numbers(), [2; 2]);
    let names = fs::read_dir(&phone.saves).unwrap();
    let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    assert!(!names.into_iter().any(|name| name.ends_with(".tmp")));
}

#[test]
fn mobile_psx_card_2_that_cannot_be_read_stays_as_it_is() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSX)]) else {
        return;
    };
    let phone = Phone::new();
    fs::create_dir_all(&phone.saves).unwrap();
    let card = phone.saves.join(CARDS[1]);
    fs::write(&card, b"damaged").unwrap();
    let mut playing = phone.start(&NOSTYRA_PSX);
    let messages = playing.session.take_core_messages().join("\n");
    assert!(
        messages.contains("pcsx-card2.mcd cannot be read"),
        "{messages}"
    );
    playing.save_in_game();
    playing.flush();
    drop(playing);
    assert_eq!(fs::read(&card).unwrap(), b"damaged");
    let first = fs::read(phone.saves.join(CARDS[0])).unwrap();
    assert_eq!(number_on(&first), 1, "card 1 is saved all the same");
}

/// Each core goes on where the other one stopped, on both cards, and the first time a core
/// finds the other one's cards it leaves a copy.
#[test]
fn mobile_psx_cards_pass_between_both_cores() {
    if !in_own_process("mobile_psx_cards_pass_between_both_cores") {
        return;
    }
    let cores = [old_core(), &NOSTYRA_PSX];
    let Some(_lock) = ready(&cores.map(library)) else {
        return;
    };
    let phone = Phone::new();
    for (number, core) in (1..).zip([cores[0], cores[1], cores[0], cores[1]]) {
        let mut playing = phone.start(core);
        // PCSX ReARMed starts slower.
        playing.run(0, 60);
        playing.save_in_game();
        playing.run(0, 60);
        playing.flush();
        drop(playing);
        assert_eq!(phone.saved_numbers(), [number; 2], "{}", core.id);
    }
    for card in CARDS {
        for (core, number) in [(cores[1], 1), (cores[0], 2)] {
            let copy = format!("{card}.before-import-{}", core.id);
            let copy = fs::read(phone.saves.join(&copy)).expect(&copy);
            assert_eq!(number_on(&copy), number, "{card} for {}", core.id);
        }
    }
}
