//! Single-file Android beta states.
use ipc_protocol::{state_slot_file, StateSidecar, STATE_FILE_EXT};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
};
pub const SLOT_COUNT: u8 = 5;
const MAGIC: &[u8] = b"NSTYA\x01";
pub const MAX_STATE: usize = 32 * 1024 * 1024;
const MAX_HEADER: usize = 64 * 1024;

pub fn encode(sidecar: &StateSidecar, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let header = serde_json::to_vec(&sidecar).map_err(|error| error.to_string())?;
    let header_size = u32::try_from(header.len()).map_err(|error| error.to_string())?;
    let mut file = Vec::with_capacity(MAGIC.len() + 4 + header.len() + bytes.len());
    file.extend_from_slice(MAGIC);
    file.extend_from_slice(&header_size.to_le_bytes());
    file.extend_from_slice(&header);
    file.extend_from_slice(bytes);
    Ok(file)
}
fn read_file(path: &Path, slot: impl std::fmt::Display) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!("Slot {slot} is empty."),
        _ => "Could not open the state file.".into(),
    })?;
    let mut bytes = Vec::new();
    file.take((MAX_HEADER + MAX_STATE + MAGIC.len() + 5) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read the state file.")?;
    Ok(bytes)
}
pub fn read(path: &Path, slot: impl std::fmt::Display) -> Result<(StateSidecar, Vec<u8>), String> {
    let bytes = read_file(path, slot)?;
    let (header, state) = decode(&bytes).ok_or("This save state is damaged.")?;
    Ok((header, state.to_vec()))
}
fn decode(file: &[u8]) -> Option<(StateSidecar, &[u8])> {
    let file = file.strip_prefix(MAGIC)?;
    let (size, payload) = file.split_first_chunk::<4>()?;
    let size = u32::from_le_bytes(*size) as usize;
    if size > MAX_HEADER {
        return None;
    }
    let (header, state) = payload.split_at_checked(size)?;
    let header: StateSidecar = serde_json::from_slice(header).ok()?;
    (!state.is_empty()
        && state.len() <= MAX_STATE
        && header.state_len == Some(state.len() as u64)
        && header.state_crc32 == Some(crc32fast::hash(state)))
    .then_some((header, state))
}

pub fn legacy_notice(dir: &Path, current: &str) -> Option<String> {
    let marker = dir.join("legacy-notice-shown");
    if marker.exists() {
        return None;
    }
    let mut count = 0;
    let mut name = None;
    for slot in 0..=SLOT_COUNT {
        let path = state_slot_file(dir, slot, STATE_FILE_EXT);
        if !path.is_file() {
            continue;
        }
        count += 1;
        if name.is_none() {
            name = read_file(&path, slot)
                .ok()
                .and_then(|bytes| decode(&bytes).map(|(header, _)| header.core_name));
        }
    }
    if count == 0 {
        return None;
    }
    let _ = fs::write(marker, []);
    let name = name.as_deref().unwrap_or("another core");
    Some(format!("{count} save state(s) from an earlier beta were made with {name} and cannot be loaded with {current}. In-game saves are not affected."))
}

#[test]
fn notices_once() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    assert!(legacy_notice(dir, "new").is_none());
    let body = b"abc";
    let header = StateSidecar {
        core_name: "Beetle Supafaust".into(),
        state_len: Some(3),
        state_crc32: Some(crc32fast::hash(body)),
        ..Default::default()
    };
    for slot in 1..=2 {
        fs::write(
            state_slot_file(dir, slot, STATE_FILE_EXT),
            encode(&header, body).unwrap(),
        )
        .unwrap();
    }
    assert_eq!(read(&dir.join("slot1.state"), 1).unwrap().1, body);
    let msg = legacy_notice(dir, "new").unwrap();
    assert!(msg.starts_with("2 ") && msg.contains("Beetle Supafaust"));
    assert!(legacy_notice(dir, "new").is_none());
    let bad = tempfile::tempdir().unwrap();
    fs::write(bad.path().join("slot1.state"), body).unwrap();
    assert!(legacy_notice(bad.path(), "new")
        .unwrap()
        .contains("another core"));
}
