//! Desktop-compatible numbered slots and resume points. `prefix`: the core's
//! `state_stem_prefix`, which keeps the files of two cores apart.
use ipc_protocol::{
    pack_state, state_file_for, unpack_state, StateSidecar, StateSlotId, MAX_STATE_SLOT,
    SIDECAR_FILE_EXT, STATE_FILE_EXT, THUMBNAIL_FILE_EXT,
};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};
const DAMAGED: &str = "This save state is damaged.";
const DETAILS: &str = "This save state has no readable details.";

pub fn write(
    dir: &Path,
    prefix: &str,
    slot: StateSlotId,
    header: &StateSidecar,
    state: &[u8],
) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_vec_pretty(header).map_err(|e| e.to_string())?;
    for (ext, data) in [
        (SIDECAR_FILE_EXT, json.as_slice()),
        (STATE_FILE_EXT, &pack_state(state)),
    ] {
        config_layers::write_atomically(&state_file_for(dir, prefix, slot, ext), data)
            .map_err(|_| "Could not write the state file.")?;
    }
    let _ = fs::remove_file(thumbnail(dir, prefix, slot));
    Ok(())
}
/// The picture of a slot: written by the native game screen after the state.
pub fn thumbnail(dir: &Path, prefix: &str, slot: StateSlotId) -> PathBuf {
    state_file_for(dir, prefix, slot, THUMBNAIL_FILE_EXT)
}
pub fn read(
    dir: &Path,
    prefix: &str,
    slot: StateSlotId,
    max: usize,
) -> Result<(StateSidecar, Vec<u8>), String> {
    let file =
        File::open(state_file_for(dir, prefix, slot, STATE_FILE_EXT)).map_err(|e| {
            match e.kind() {
                io::ErrorKind::NotFound => format!("Slot {slot} is empty."),
                _ => "Could not open the state file.".into(),
            }
        })?;
    let meta =
        File::open(state_file_for(dir, prefix, slot, SIDECAR_FILE_EXT)).map_err(|_| DETAILS)?;
    let header: StateSidecar =
        serde_json::from_reader(io::BufReader::new(meta.take(4 * 1024 * 1024)))
            .map_err(|_| DETAILS)?;
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| DAMAGED)?;
    let bytes = unpack_state(bytes, max as u64).map_err(|_| DAMAGED)?;
    if bytes.is_empty()
        || header.state_len != Some(bytes.len() as u64)
        || header.state_crc32 != Some(crc32fast::hash(&bytes))
    {
        return Err(DAMAGED.into());
    }
    Ok((header, bytes))
}
pub fn occupied(dir: &Path, prefix: &str) -> i32 {
    (0..=MAX_STATE_SLOT)
        .filter(|s| {
            state_file_for(dir, prefix, StateSlotId::Numbered(*s), STATE_FILE_EXT).is_file()
        })
        .fold(0, |mask, s| mask | (1 << s))
}
#[test]
fn desktop_slots() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assert_eq!(
        read(dir, "", StateSlotId::Numbered(0), 3).unwrap_err(),
        "Slot 0 is empty."
    );
    let body = b"abc";
    let header = StateSidecar {
        sram_crc32: Some(1),
        state_len: Some(3),
        state_crc32: Some(crc32fast::hash(body)),
        ..Default::default()
    };
    fs::write(dir.join("slot3.png"), body).unwrap();
    for slot in [0, 3] {
        write(dir, "", StateSlotId::Numbered(slot), &header, body).unwrap()
    }
    assert!(!dir.join("slot3.png").exists());
    write(dir, "", StateSlotId::Auto, &header, body).unwrap();
    assert!(dir.join("auto.state").is_file());
    assert!(dir.join("auto.json").is_file());
    assert_eq!(read(dir, "", StateSlotId::Auto, 3).unwrap().1, body);
    assert_eq!(occupied(dir, ""), 9);
    let (meta, state) = read(dir, "", StateSlotId::Numbered(3), 3).unwrap();
    assert_eq!(meta.sram_crc32, Some(1));
    assert!(meta.build.is_none());
    assert_eq!(state, body);
    assert_eq!(
        read(dir, "", StateSlotId::Numbered(3), 2).unwrap_err(),
        DAMAGED
    );
    for bad in ["abd", "ab"] {
        fs::write(dir.join("slot3.state"), bad).unwrap();
        assert_eq!(
            read(dir, "", StateSlotId::Numbered(3), 3).unwrap_err(),
            DAMAGED
        );
    }
    fs::remove_file(dir.join("slot3.json")).unwrap();
    assert_eq!(
        read(dir, "", StateSlotId::Numbered(3), 3).unwrap_err(),
        DETAILS
    );
}

#[test]
fn mobile_state_files_are_packed_and_plain_ones_still_load() {
    let temp = tempfile::tempdir().unwrap();
    let (dir, slot) = (temp.path(), StateSlotId::Numbered(1));
    let state = vec![7; 5000];
    let header = StateSidecar {
        state_len: Some(5000),
        state_crc32: Some(crc32fast::hash(&state)),
        ..Default::default()
    };
    write(dir, "", slot, &header, &state).unwrap();
    let file = dir.join("slot1.state");
    assert!(fs::metadata(&file).unwrap().len() < 100);
    assert_eq!(read(dir, "", slot, 5000).unwrap().1, state);
    assert_eq!(read(dir, "", slot, 4999).unwrap_err(), DAMAGED);
    fs::write(&file, &state).unwrap(); // as written by 0.7
    assert_eq!(read(dir, "", slot, 5000).unwrap().1, state);
}

#[test]
fn mobile_states_of_two_cores_do_not_overwrite_each_other() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let default = system_catalog::standard_core_for_system(system_catalog::SNES.id).unwrap();
    let cores = [default, &system_catalog::NOSTYRA_SNES];
    let body = |core: &system_catalog::CoreSpec| core.id.as_bytes().to_vec();
    for slot in [StateSlotId::Numbered(2), StateSlotId::Auto] {
        for core in cores {
            let state = body(core);
            let header = StateSidecar {
                core_name: core.id.into(),
                state_len: Some(state.len() as u64),
                state_crc32: Some(crc32fast::hash(&state)),
                ..Default::default()
            };
            write(dir, core.state_stem_prefix, slot, &header, &state).unwrap();
        }
        for core in cores {
            let (header, state) = read(dir, core.state_stem_prefix, slot, 64).unwrap();
            assert_eq!((header.core_name.as_str(), state), (core.id, body(core)));
        }
    }
    for name in ["slot2", "nostyra-slot2", "auto", "nostyra-auto"] {
        for ext in ["state", "json"] {
            assert!(dir.join(format!("{name}.{ext}")).is_file(), "{name}.{ext}");
        }
    }
    fs::remove_file(dir.join("slot2.state")).unwrap();
    assert_eq!(occupied(dir, ""), 0);
    assert_eq!(occupied(dir, cores[1].state_stem_prefix), 1 << 2);
    // A new state drops the picture of the old one, and only its own.
    for name in ["slot3.png", "nostyra-slot3.png"] {
        fs::write(dir.join(name), b"png").unwrap();
    }
    let slot = StateSlotId::Numbered(3);
    write(dir, "nostyra-", slot, &StateSidecar::default(), b"x").unwrap();
    assert!(dir.join("slot3.png").is_file() && !dir.join("nostyra-slot3.png").exists());
    for (core, names) in cores.iter().zip([
        ["slot3.png", "auto.png"],
        ["nostyra-slot3.png", "nostyra-auto.png"],
    ]) {
        let picture = |slot| thumbnail(dir, core.state_stem_prefix, slot);
        assert_eq!(
            [slot, StateSlotId::Auto].map(picture),
            names.map(|name| dir.join(name))
        );
    }
}
