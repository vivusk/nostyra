//! Sidecar parsing without a core (with one: `save_state_slots_core_tests`).

#![allow(clippy::unwrap_used)] // test code: panics are the failure signal
use super::*;

fn sidecar(name: &str, version: &str) -> StateSidecar {
    StateSidecar {
        core_name: name.into(),
        core_version: version.into(),
        created_at: 1,
        ..StateSidecar::default()
    }
}

#[test]
fn malformed_sidecar_fails_to_parse() {
    assert!(serde_json::from_slice::<StateSidecar>(b"{\"core_name\": 5}").is_err());
    let json = serde_json::to_vec(&sidecar("Snes9x", "1")).unwrap();
    assert_eq!(
        serde_json::from_slice::<StateSidecar>(&json).unwrap(),
        sidecar("Snes9x", "1")
    );
}
