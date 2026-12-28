//! `netplay_launch::prepare`: CLI / env checks, registry eligibility and the room
//! size every role applies before the load (F21).

use std::path::Path;

use clap::Parser;
use netplay_session::room_api_types::IceServer;
use system_catalog::{
    port_devices_for, GENESIS, GENESIS_PLUS_GX, HANDY, MUPEN64PLUS_NEXT, NOSTYRA_LYNX,
    PCSX_REARMED, PSX, SNES, SNES9X,
};

use super::*;
use crate::runner_core_options::resolve_for_players;

fn env(role: SeatRole, max_players: u8) -> String {
    NetplaySessionEnv {
        server_ws_url: "ws://127.0.0.1:3536/v1/ws".into(),
        room_id: "abcd1234".into(),
        code: None,
        token: "tok.sig".into(),
        role,
        max_players,
        ice_servers: vec![IceServer {
            urls: vec!["stun:127.0.0.1:3478".into()],
            username: None,
            credential: None,
        }],
        expires_at: 1,
    }
    .to_json()
    .unwrap()
}

fn args(extra: &[&str]) -> RunnerCliArgs {
    let base = ["nostyra-runner", "--core", "c", "--rom", "r"];
    RunnerCliArgs::try_parse_from(base.iter().chain(extra)).unwrap()
}

fn code_of(err: &anyhow::Error) -> u8 {
    crate::runner_exit_codes::exit_code_for(err)
}

#[test]
fn guest_applies_the_room_size_before_load() {
    let reporter = SessionReporter::new(false, Path::new("r"));
    let join = args(&["--netplay", "join"]);
    let launch = prepare(&join, &SNES9X, Some(env(SeatRole::Player, 4)), &reporter)
        .unwrap()
        .expect("netplay launch");
    assert_eq!(players(Some(&launch)), 4);
    assert_eq!(
        port_devices_for(&SNES9X, SNES.id, players(Some(&launch))),
        [1, 257],
        "multitap on port 2"
    );
    assert_eq!(
        port_devices_for(&GENESIS_PLUS_GX, GENESIS.id, 4)[0],
        1537,
        "Team Player on port A"
    );
    let psx = prepare(
        &join,
        &PCSX_REARMED,
        Some(env(SeatRole::Player, 4)),
        &reporter,
    )
    .unwrap();
    let options = resolve_for_players(&PCSX_REARMED, &PSX, players(psx.as_ref()), &[]);
    let multitap = ("pcsx_rearmed_multitap".to_owned(), "port 1".to_owned());
    assert!(options.contains(&multitap), "multitap option sent at load");
    let two = prepare(&join, &SNES9X, Some(env(SeatRole::Player, 2)), &reporter).unwrap();
    assert!(
        port_devices_for(&SNES9X, SNES.id, players(two.as_ref())).is_empty(),
        "defaults"
    );
    assert_eq!(players(None), LOCAL_PLAYERS);
}

#[test]
fn usage_and_eligibility_refusals() {
    let reporter = SessionReporter::new(false, Path::new("r"));
    let host3 = args(&["--netplay", "host", "--netplay-players", "3"]);
    let err = prepare(&host3, &SNES9X, Some(env(SeatRole::Host, 4)), &reporter)
        .err()
        .unwrap();
    assert_eq!(code_of(&err), 2, "--netplay-players differs from the room");
    let join = args(&["--netplay", "join"]);
    for bad in [None, Some("{".to_owned()), Some(env(SeatRole::Host, 2))] {
        let err = prepare(&join, &SNES9X, bad, &reporter).err().unwrap();
        assert_eq!(code_of(&err), 2, "missing / malformed env or wrong seat");
    }
    let err = prepare(
        &join,
        &MUPEN64PLUS_NEXT,
        Some(env(SeatRole::Player, 2)),
        &reporter,
    )
    .err()
    .unwrap();
    assert_eq!(
        i32::from(code_of(&err)),
        ipc_protocol::EXIT_NETPLAY_INELIGIBLE,
        "GL core"
    );
    // Two cores of one system: the loaded core decides, not the system's standard core.
    let lynx = |core| prepare(&join, core, Some(env(SeatRole::Player, 2)), &reporter);
    let err = lynx(&HANDY).err().unwrap();
    assert_eq!(
        i32::from(code_of(&err)),
        ipc_protocol::EXIT_NETPLAY_INELIGIBLE,
        "Handy"
    );
    assert!(lynx(&NOSTYRA_LYNX).unwrap().is_some(), "our core");
    let local = prepare(
        &args(&[]),
        &SNES9X,
        Some(env(SeatRole::Player, 2)),
        &reporter,
    );
    assert!(local.unwrap().is_none(), "no --netplay: local play");
}

#[test]
fn only_local_play_and_the_host_use_this_devices_saves() {
    let reporter = SessionReporter::new(false, Path::new("r"));
    assert!(plays_own_saves(None));
    for (mode, role, own) in [
        (
            &["host", "--netplay-players", "2"][..],
            SeatRole::Host,
            true,
        ),
        (&["join"], SeatRole::Player, false),
        (&["watch"], SeatRole::Spectator, false),
    ] {
        let args = args(&[&["--netplay"], mode].concat());
        let launch = prepare(&args, &SNES9X, Some(env(role, 2)), &reporter).unwrap();
        assert!(launch.is_some());
        assert_eq!(plays_own_saves(launch.as_ref()), own, "{mode:?}");
    }
}
