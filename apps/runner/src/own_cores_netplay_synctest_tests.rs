//! The rollback check of `netplay_synctest_core_tests` for our own cores
//! (`crates/nostyra-*`), on every system they play. Stricter than for the downloaded
//! cores: a core that was not built fails, and a core or a multitap that the registry
//! offers online must show 0 mismatches. What is not offered is only reported.
//!
//! Rooms of four use the multitap of the system's standard core: the numbers our cores
//! understand, too. They come from that core's table, not from our core's own one, so
//! that the multitap is really plugged in before our core has an entry for it. Only the
//! PlayStation has no such numbers: a core option of each core's own plugs it in.
//!
//! `cargo build -p nostyra-snes -p nostyra-nes -p nostyra-gb -p nostyra-gba -p nostyra-sega
//! -p nostyra-atari -p nostyra-lynx -p nostyra-psx -p nostyra-nds -p nostyra-n64
//! -p nostyra-dreamcast -p nostyra-psp`, then
//! `NOSTYRA_NETPLAY_SYNCTEST=1 cargo test -p nostyra-runner own_cores_netplay_synctest -- --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use system_catalog::{
    analog_sticks_for, multitap_for, multitap_options_for, port_devices_for,
    standard_core_for_system, AnalogSticks, CoreSpec, NetplaySupport, NOSTYRA_ATARI,
    NOSTYRA_DREAMCAST, NOSTYRA_GB, NOSTYRA_GBA, NOSTYRA_LYNX, NOSTYRA_N64, NOSTYRA_NDS,
    NOSTYRA_NES, NOSTYRA_PSP, NOSTYRA_PSX, NOSTYRA_SEGA, NOSTYRA_SNES,
};

use crate::netplay_synctest_core_tests::{run_synctest, synctest_wanted, SynctestRoom};
use crate::real_core_session_loader::{core_path, how_to_get};
use crate::runner_core_options;

/// `(system, test ROM)` for every system of `core`; those in `four` also with four players.
fn synctest(core: &CoreSpec, roms: &[(&str, &str)], four: &[&str]) {
    if !synctest_wanted() {
        return;
    }
    assert!(core_path(core.id).exists(), "{}", how_to_get(core.id));
    let systems: Vec<_> = roms.iter().map(|&(system, _)| system).collect();
    assert_eq!(systems, core.systems, "every system of {}", core.id);
    for &(system, rom) in roms {
        two_players(core, system, rom);
        if four.contains(&system) {
            four_players(core, system, rom);
        }
    }
}

fn two_players(core: &CoreSpec, system: &str, rom: &str) {
    let room = SynctestRoom {
        players: 2,
        devices: core.port_devices,
        options: &runner_core_options::resolve(core, &[]),
        analog: is_analog(core, system),
    };
    let mismatches = report(core, system, rom, &room);
    if core.netplay != NetplaySupport::No {
        assert_eq!(mismatches, 0, "{} desyncs under rollback", core.id);
    }
}

/// Consoles that need no multitap for four players.
const FOUR_PORTS: &[&str] = &["n64"];

fn four_players(core: &CoreSpec, system: &str, rom: &str) {
    let default = standard_core_for_system(system).unwrap();
    let devices = port_devices_for(default, system, 4);
    let by_option = !multitap_options_for(default, system, 4).is_empty();
    if FOUR_PORTS.contains(&system) {
        assert!(devices.is_empty() && !by_option, "{system}: a multitap");
    } else {
        assert_ne!(by_option, !devices.is_empty(), "{system}: no multitap");
    }
    let own_option = !multitap_options_for(core, system, 4).is_empty();
    assert_eq!(own_option, by_option, "{system}: not plugged in");
    let spec = system_catalog::system(system).unwrap();
    let room = SynctestRoom {
        players: 4,
        devices,
        options: &runner_core_options::resolve_for_players(core, spec, 4, &[]),
        analog: is_analog(core, system),
    };
    let mismatches = report(core, system, rom, &room);
    if multitap_for(core, system).is_some_and(|entry| entry.max_players == 4) {
        assert_eq!(mismatches, 0, "{}: four players desync", core.id);
        let offered = port_devices_for(core, system, 4);
        assert_eq!(offered, devices, "{}: not the multitap tested", core.id);
    }
}

fn is_analog(core: &CoreSpec, system: &str) -> bool {
    let system = system_catalog::system(system).unwrap();
    analog_sticks_for(system, core) != AnalogSticks::None
}

fn report(core: &CoreSpec, system: &str, rom: &str, room: &SynctestRoom) -> u32 {
    let mismatches = run_synctest(core, rom, room).mismatches;
    eprintln!(
        "SYNCTEST core={} system={system} players={} devices={:?} options={:?} mismatches={mismatches}",
        core.id, room.players, room.devices, room.options
    );
    mismatches
}

#[test]
fn own_cores_netplay_synctest_snes() {
    synctest(&NOSTYRA_SNES, &[("snes", "nostyra-test.sfc")], &["snes"]);
}

#[test]
fn own_cores_netplay_synctest_nes() {
    synctest(&NOSTYRA_NES, &[("nes", "nostyra-test.nes")], &["nes"]);
}

#[test]
fn own_cores_netplay_synctest_gb() {
    let roms = [("gb", "nostyra-test.gb"), ("gbc", "nostyra-test.gbc")];
    synctest(&NOSTYRA_GB, &roms, &[]);
}

#[test]
fn own_cores_netplay_synctest_gba() {
    synctest(&NOSTYRA_GBA, &[("gba", "nostyra-test.gba")], &[]);
}

#[test]
fn own_cores_netplay_synctest_sega() {
    let roms = [
        ("genesis", "nostyra-test.gen"),
        ("sms", "nostyra-test.sms"),
        ("gg", "nostyra-test.gg"),
        ("sg1000", "nostyra-test.sg"),
    ];
    synctest(&NOSTYRA_SEGA, &roms, &["genesis", "sms"]);
}

#[test]
fn own_cores_netplay_synctest_atari() {
    let roms = [
        ("atari2600", "nostyra-test.a26"),
        ("atari7800", "nostyra-test.a78"),
    ];
    synctest(&NOSTYRA_ATARI, &roms, &[]);
}

#[test]
fn own_cores_netplay_synctest_lynx() {
    synctest(&NOSTYRA_LYNX, &[("lynx", "nostyra-test.lnx")], &[]);
}

#[test]
fn own_cores_netplay_synctest_psx() {
    synctest(&NOSTYRA_PSX, &[("psx", "nostyra-test-psx.cue")], &["psx"]);
}

/// Offered online: no, whatever this says. The pen is not sent to the other player, and the
/// core follows the clock of each computer.
#[test]
fn own_cores_netplay_synctest_nds() {
    synctest(&NOSTYRA_NDS, &[("nds", "nostyra-test.nds")], &[]);
}

/// Offered online: no. Only reported.
#[test]
fn own_cores_netplay_synctest_dreamcast() {
    let discs = [("dreamcast", "nostyra-test-dc.gdi")];
    synctest(&NOSTYRA_DREAMCAST, &discs, &[]);
}

/// Offered online: no. Only reported.
#[test]
fn own_cores_netplay_synctest_psp() {
    synctest(&NOSTYRA_PSP, &[("psp", "nostyra-test-psp.iso")], &[]);
}

#[test]
fn own_cores_netplay_synctest_n64() {
    synctest(&NOSTYRA_N64, &[("n64", "nostyra-test.z64")], &["n64"]);
}
