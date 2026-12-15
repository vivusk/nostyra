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

pub(crate) fn check_shared_state_fixtures(
    session: &mut CoreSession,
    scratch: &Path,
    core: &str,
    header_len: usize,
) {
    let root = repo("test-assets/states").join(core);
    // Diagnose version drift before the sidecar CRC or core can reject the state.
    let android = fs::read(root.join("android/slot1.state")).unwrap();
    let current = session.serialize().unwrap();
    let (desktop, pinned) = (&current[..header_len], &android[..header_len]);
    assert!(desktop <= pinned, "Snes9x snapshot version changed upstream: rebuild the Android core and regenerate test-assets/states/snes9x (docs/deployment-guide.md, \"Keeping shared cores in step\")");
    assert_eq!(desktop, pinned, "Desktop Snes9x core is older than the Android core: run scripts/fetch-snes9x-core.sh (docs/deployment-guide.md, \"Keeping shared cores in step\")");

    for source in ["android", "desktop"] {
        let dir = scratch.join(source);
        fs::create_dir_all(&dir).unwrap();
        for file in ["slot1.state", "slot1.json"] {
            fs::copy(root.join(source).join(file), dir.join(file)).unwrap();
        }
        session.save_ram_mut().unwrap()[0] = 1;
        SaveStateSlots::new(dir, CAP).load(session, SLOT).unwrap();
        assert_eq!(session.save_ram_mut().unwrap()[0], 0x41, "{source}");
        run(session, 30);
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
    SaveStateSlots::new(repo("test-assets/states/snes9x/desktop"), CAP)
        .save(&mut session, SLOT, None)
        .unwrap();
}
