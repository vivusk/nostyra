//! The analog switch, the motors, and states that do not fit.

use super::*;

/// The mode of the pad is a byte of the state.
#[test]
fn mobile_psx_analog_switch_and_the_mode_in_a_state() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSX)]) else {
        return;
    };
    let mut playing = Phone::new().start(&NOSTYRA_PSX);
    playing.run(0, 60);
    let mut pad = AnalogPad::of_core(NOSTYRA_PSX.id).unwrap();
    let session = &mut playing.session;
    let plug_in = |session: &mut CoreSession, device| {
        session.set_controller_port_devices(&[device]);
    };
    let off = session.serialize().unwrap();
    pad.switch(true, |device| plug_in(session, device));
    let on = session.serialize().unwrap();
    let changed = on.iter().zip(&off).filter(|(on, off)| on != off).count();
    assert_eq!(changed, 1, "the sticks, and nothing else");

    let mut mode_after = |pad: &mut AnalogPad, state: &[u8]| {
        session.unserialize(state).unwrap();
        pad.state_loaded(|device| plug_in(session, device));
        session.serialize().unwrap()
    };
    assert!(
        mode_after(&mut pad, &off) == on,
        "switched on, they stay on"
    );
    assert!(mode_after(&mut pad, &on) == on);
    pad.switch(false, |device| assert_eq!(device, RETRO_DEVICE_JOYPAD));
    assert!(mode_after(&mut pad, &on) == on, "what the game had chosen");
    assert!(mode_after(&mut pad, &off) == off);
}

#[test]
fn mobile_psx_motor_turns_while_the_game_wants_it() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSX)]) else {
        return;
    };
    let mut playing = Phone::new().start(&NOSTYRA_PSX);
    for (buttons, expected) in [(0, [0; 2]), (CROSS, [0, u16::MAX]), (0, [0; 2])] {
        playing.run(buttons, 60);
        assert_eq!(playing.session.rumble(0), expected);
    }
}

/// The player reads why, not that the app needs an update, and the game goes on.
#[test]
fn mobile_psx_refused_state_shows_the_reason_of_the_core() {
    let Some(_lock) = ready(&[library(&NOSTYRA_PSX)]) else {
        return;
    };
    let program = Phone::new();
    let mut playing = program.start(&NOSTYRA_PSX);
    playing.save_in_game();
    playing.slots.save(3, &mut playing.session).unwrap();
    drop(playing);

    let mut phone = Phone::new();
    phone.rom = repo("test-assets/roms/nostyra-test-psx.cue");
    let mut playing = phone.start(&NOSTYRA_PSX);
    playing.run(0, 60);
    let before = playing.session.serialize().unwrap();
    for name in ["nostyra-slot3.state", "nostyra-slot3.json"] {
        fs::copy(program.saves.join(name), phone.saves.join(name)).unwrap();
    }
    let refused = playing.slots.load(3, &mut playing.session);
    let reason = "This save state was made with another disc.";
    assert_eq!(refused, Err(reason.to_owned()));
    assert!(playing.session.serialize().unwrap() == before, "untouched");
    playing.run(0, 60);

    // Nothing to say about a state that is only cut short.
    playing.slots.save(4, &mut playing.session).unwrap();
    let file = phone.saves.join("nostyra-slot4");
    let state = fs::read(file.with_extension("state")).unwrap();
    let state = ipc_protocol::unpack_state(state, u64::MAX).unwrap();
    let state = &state[..1000];
    let header = fs::read(file.with_extension("json")).unwrap();
    let mut header: ipc_protocol::StateSidecar = serde_json::from_slice(&header).unwrap();
    header.state_len = Some(state.len() as u64);
    header.state_crc32 = Some(crc32fast::hash(state));
    fs::write(file.with_extension("state"), state).unwrap();
    fs::write(
        file.with_extension("json"),
        serde_json::to_vec(&header).unwrap(),
    )
    .unwrap();
    let refused = playing.slots.load(4, &mut playing.session).unwrap_err();
    assert!(refused.contains("update Nostyra"), "{refused}");
}
