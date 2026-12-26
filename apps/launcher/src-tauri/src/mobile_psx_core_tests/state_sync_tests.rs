//! A slot saved by the desktop runner, through a whole cloud sync, into the account folder of
//! a phone, and one of the phone back. A state brings its two memory cards with it.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cloud_sync::providers::fake_cloud_provider::FakeCloudProvider;
use cloud_sync::{SyncOptions, SyncScope, SyncUnit};

use super::*;
use crate::cloud_provider_factory::scope_for_unit;
use crate::cloud_sync_jobs::{run_game_job, GameSyncRequest};
use crate::cloud_sync_state::JobKind;
use crate::cloud_test_harness::{fake_account, TestHost, SHA1_A};
use crate::cloud_unit_guard::mobile_save_dir;
use crate::mobile_library_scan_core::Document;
use crate::mobile_staged_game::StagedGame;

const ACCOUNT: &str = "drive-01ab";

/// A formatted-looking card that tells the two devices and slots apart.
fn card(number: u8) -> Vec<u8> {
    vec![number; 128 * 1024]
}

struct Device {
    host: TestHost,
    unit: SyncUnit,
    scope: SyncScope,
    saves: PathBuf,
}

impl Device {
    fn new(label: &'static str, is_phone: bool) -> Self {
        let host = TestHost::new(label);
        let mut saves = host.save_dir(&host.game(PSX.id, SHA1_A));
        if is_phone {
            saves = mobile_save_dir(saves, PSX.id, ACCOUNT);
        }
        fs::create_dir_all(&saves).unwrap();
        let unit = SyncUnit::game(PSX.id, SHA1_A, saves.clone()).unwrap();
        // "Also sync save states" as it is on a new phone, whatever it is there.
        let scope = SyncScope {
            android: is_phone,
            sync_states: !is_phone,
            ..SyncScope::default()
        };
        let scope = scope_for_unit(scope, &unit);
        Self {
            host,
            unit,
            scope,
            saves,
        }
    }

    fn put_cards(&self, numbers: [u8; 2]) {
        for (name, number) in CARDS.iter().zip(numbers) {
            fs::write(self.saves.join(name), card(number)).unwrap();
        }
    }

    fn cards(&self) -> [Vec<u8>; 2] {
        CARDS.map(|name| fs::read(self.saves.join(name)).unwrap())
    }

    fn has(&self, name: &str) -> bool {
        self.saves.join(name).is_file()
    }

    fn sync(&self, cloud: &Arc<FakeCloudProvider>) {
        let request = GameSyncRequest {
            game_id: 1,
            account: fake_account(cloud),
            scope: self.scope,
            units: vec![self.unit.clone()],
            options: SyncOptions::both(),
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        let stop = Arc::new(AtomicBool::new(false));
        run_game_job(&self.host, JobKind::Push, deadline, stop, &request);
    }
}

/// The runner as it is on computers, without a window.
fn run_on_the_computer(computer: &Device, runner: &Path, arguments: &[&str]) -> String {
    let game = computer.host.game(PSX.id, SHA1_A);
    // Its name decides the save folder, as in the library.
    let rom = computer.host.root().join(&game.rom_path);
    let rom = rom.with_extension("cue");
    if !rom.exists() {
        fs::create_dir_all(rom.parent().unwrap()).unwrap();
        for ext in ["cue", "bin"] {
            let file = format!("nostyra-test-psx.{ext}");
            let source = repo("test-assets/roms").join(&file);
            let target = match ext {
                "cue" => rom.clone(),
                _ => rom.with_file_name(&file),
            };
            fs::copy(source, target).unwrap();
        }
    }
    let output = Command::new(runner)
        .arg("--core")
        .arg(library(&NOSTYRA_PSX))
        .arg("--rom")
        .arg(&rom)
        .arg("--data-dir")
        .arg(computer.host.root())
        .args(["--system", PSX.id, "--content-sha1", SHA1_A])
        .args(["--headless-frames", "90"])
        .args(arguments)
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The game as the app copies it out of the ROM folder of the phone.
fn staged_disc(folder: &Path) -> StagedGame {
    let document = Document {
        uri: "content://bin".into(),
        name: "nostyra-test-psx.bin".into(),
        size: None,
        parent: None,
    };
    let siblings = [("nostyra-test-psx.bin", &document)].into();
    let copy = |uri: &str, _: u64| {
        let ext = uri.trim_start_matches("content://");
        let copy = folder.join(format!("staged-{ext}"));
        let source = repo(&format!("test-assets/roms/nostyra-test-psx.{ext}"));
        fs::copy(source, &copy).map_err(|error| error.to_string())?;
        Ok(copy)
    };
    StagedGame::new("content://cue", "cue", false, &siblings, &copy).unwrap()
}

#[test]
fn mobile_psx_states_sync_between_a_computer_and_a_phone() {
    let runner = built(crate::runner_binary_path::RUNNER_FILE_NAME);
    let Some(_lock) = ready(&[library(&NOSTYRA_PSX), runner.clone()]) else {
        return;
    };
    let cloud = Arc::new(FakeCloudProvider::new());
    let (computer, on_phone) = (Device::new("computer", false), Device::new("phone", true));

    computer.put_cards([1, 2]);
    run_on_the_computer(&computer, &runner, &["--headless-save-slot", "1"]);
    run_on_the_computer(&computer, &runner, &["--headless-save-slot", "auto"]);
    for name in ["nostyra-slot1.state", "nostyra-auto.state"] {
        assert!(computer.has(name), "{name}");
    }
    computer.sync(&cloud);

    on_phone.sync(&cloud);
    assert!(on_phone.cards() == [card(1), card(2)]);
    assert!(on_phone.has("nostyra-slot1.state") && on_phone.has("nostyra-slot1.json"));
    assert!(!on_phone.has("nostyra-auto.state"), "stays on the computer");

    // The game went on: a state brings back the cards of its time, in memory and on disk.
    on_phone.put_cards([3, 4]);
    let staging = tempfile::tempdir().unwrap();
    let disc = staged_disc(staging.path());
    let phone = Phone {
        root: tempfile::tempdir().unwrap(),
        rom: disc.rom.clone(),
        saves: on_phone.saves.clone(),
    };
    let mut playing = phone.start(&NOSTYRA_PSX);
    playing.run(0, 60);
    playing.slots.load(1, &mut playing.session).unwrap();
    assert!(playing.session.save_ram_mut().unwrap() == card(1));
    assert!(playing.session.save_file().unwrap() == card(2));
    playing.run(0, 1);
    playing.flush();
    assert!(on_phone.cards() == [card(1), card(2)]);
    drop(playing);

    // And back, with other cards.
    on_phone.put_cards([5, 6]);
    let mut playing = phone.start(&NOSTYRA_PSX);
    playing.run(0, 200);
    playing.slots.save(2, &mut playing.session).unwrap();
    playing
        .slots
        .save(RESUME_POINT, &mut playing.session)
        .unwrap();
    drop(playing);
    let phones_resume_point = fs::read(on_phone.saves.join("nostyra-auto.state")).unwrap();
    on_phone.sync(&cloud);
    computer.sync(&cloud);
    assert!(computer.has("nostyra-slot2.state") && computer.has("nostyra-slot2.json"));
    let resume_point = fs::read(computer.saves.join("nostyra-auto.state")).unwrap();
    assert!(resume_point != phones_resume_point, "stays on the phone");

    computer.put_cards([7, 8]);
    let result = run_on_the_computer(&computer, &runner, &["--load-state", "2"]);
    assert!(result.contains("loaded=true"), "{result}");
    assert!(computer.cards() == [card(5), card(6)]);
}
