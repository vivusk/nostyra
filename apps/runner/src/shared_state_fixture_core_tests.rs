//! Cross-platform state compatibility with bundled Android cores.
#![allow(clippy::unwrap_used)]

use crate::runner_real_core_suite::{load_session, repo, scratch, CORE_LOCK};
use crate::save_state_slots::{SaveStateSlots, StateSlotId};
use libretro_host::{CoreSession, NullAudioSink, NullInputSource, NullVideoSink};
use std::{fs, path::Path};

const SLOT: StateSlotId = StateSlotId::Numbered(1);
const CAP: u64 = 4 * 1024 * 1024;

fn run(session: &mut CoreSession, frames: usize) {
    let mut video = NullVideoSink::default();
    let mut audio = NullAudioSink::default();
    for _ in 0..frames {
        session
            .run_frame(&mut video, &mut audio, &mut NullInputSource)
            .unwrap();
    }
}

const DRIFT: &str = "Genesis Plus GX state layout changed upstream: rebuild the Android core and regenerate test-assets/states/genesis_plus_gx (docs/deployment-guide.md, \"Keeping shared cores in step\")";

enum Marker {
    SramByte0(u8),
    FrameCounter(u8),
}

fn fixture(ext: &str) -> (&'static str, usize, Marker) {
    match ext {
        "sfc" => ("snes9x", 14, Marker::SramByte0(0x41)),
        "gen" => ("genesis_plus_gx/gen", 16, Marker::FrameCounter(59)),
        "sms" => ("genesis_plus_gx/sms", 16, Marker::FrameCounter(59)),
        _ => panic!("unknown fixture: {ext}"),
    }
}

pub(crate) fn check_shared_state_fixtures(session: &mut CoreSession, scratch: &Path, ext: &str) {
    let (core, header_len, marker) = fixture(ext);
    let root = repo("test-assets/states").join(core);
    // Diagnose version drift before the sidecar CRC or core can reject the state.
    let android = fs::read(root.join("android/slot1.state")).unwrap();
    let current = session.serialize().unwrap();
    let (desktop, pinned) = (&current[..header_len], &android[..header_len]);
    if matches!(marker, Marker::FrameCounter(_)) {
        assert_eq!(desktop, pinned, "{DRIFT}");
    } else {
        assert!(desktop <= pinned, "Snes9x snapshot version changed upstream: rebuild the Android core and regenerate test-assets/states/snes9x (docs/deployment-guide.md, \"Keeping shared cores in step\")");
        assert_eq!(desktop, pinned, "Desktop Snes9x core is older than the Android core: run scripts/fetch-snes9x-core.sh (docs/deployment-guide.md, \"Keeping shared cores in step\")");
    }
    for source in ["android", "desktop"] {
        let dir = scratch.join(source);
        fs::create_dir_all(&dir).unwrap();
        for file in ["slot1.state", "slot1.json"] {
            fs::copy(root.join(source).join(file), dir.join(file)).unwrap();
        }
        let slots = SaveStateSlots::new(dir, CAP, "");
        match marker {
            Marker::SramByte0(byte) => {
                session.save_ram_mut().unwrap()[0] = 1;
                slots.load(session, SLOT).unwrap();
                assert_eq!(session.save_ram_mut().unwrap()[0], byte, "{source}");
                run(session, 30);
            }
            Marker::FrameCounter(counter) => {
                assert!(slots.load(session, SLOT).is_ok(), "{DRIFT}");
                assert_eq!(
                    session.system_ram().map(|ram| ram[0]),
                    Some(counter),
                    "{DRIFT}"
                );
                run(session, 30);
                assert_eq!(
                    session.system_ram().map(|ram| ram[0]),
                    Some(counter.wrapping_add(30)),
                    "{DRIFT}"
                );
            }
        }
    }
}

#[test]
#[ignore = "regenerates the desktop fixture"]
fn write_snes9x_desktop_state_fixture() {
    let _lock = CORE_LOCK.lock().unwrap();
    let temp = scratch("fixture");
    let mut session = load_session(
        "snes9x",
        &repo("test-assets/roms/nostyra-test.sfc"),
        temp.path(),
    );
    let ram = session.save_ram_mut().unwrap();
    assert_eq!(ram.len(), 2048);
    ram.fill(0);
    ram[0] = 0x40;
    run(&mut session, 60);
    assert_eq!(session.save_ram_mut().unwrap()[0], 0x41);
    SaveStateSlots::new(repo("test-assets/states/snes9x/desktop"), CAP, "")
        .save(&mut session, SLOT, None)
        .unwrap();
}

fn write_sega(ext: &str) {
    let _lock = CORE_LOCK.lock().unwrap();
    let temp = scratch("fixture");
    let mut session = load_session(
        "genesis_plus_gx",
        &repo(&format!("test-assets/roms/nostyra-test.{ext}")),
        temp.path(),
    );
    run(&mut session, 60);
    let (path, _, Marker::FrameCounter(counter)) = fixture(ext) else {
        unreachable!()
    };
    assert_eq!(session.system_ram().unwrap()[0], counter);
    SaveStateSlots::new(repo(&format!("test-assets/states/{path}/desktop")), CAP, "")
        .save(&mut session, SLOT, None)
        .unwrap();
}
#[test]
#[ignore = "regenerates desktop fixture"]
fn write_genesis_plus_gx_gen() {
    write_sega("gen")
}
#[test]
#[ignore = "regenerates desktop fixture"]
fn write_genesis_plus_gx_sms() {
    write_sega("sms")
}
