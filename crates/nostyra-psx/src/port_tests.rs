//! Controllers and the adaptor for four of them, byte by byte.

use nostyra_core_kit::{Input, Machine, Outputs, SavedState, MAX_PORTS};

use crate::pad::Kind;
use crate::port::Port;
use crate::test_programs::{console_with_discs, state};

/// Sends bytes until nobody listens any more.
fn talk(port: &mut Port, sent: &[u8]) -> Vec<u8> {
    port.rest();
    let mut answers = Vec::new();
    for i in 0..64 {
        let (answer, goes_on) = port.exchange(sent.get(i).copied().unwrap_or(0));
        answers.push(answer);
        if !goes_on {
            break;
        }
    }
    answers
}

fn port(kind: Kind, has_adaptor: bool) -> Port {
    let mut port = Port::new();
    port.plug(kind, has_adaptor);
    for (n, pad) in (0..).zip(&mut port.pads) {
        pad.buttons = 0xFFF0 + n;
        pad.sticks = [1, 2, 3, 4];
    }
    port
}

#[test]
fn games_turn_the_sticks_on() {
    let mut port = port(Kind::DualShock, false);
    // The buttons under the sticks do not count without them.
    assert_eq!(talk(&mut port, &[1, 0x42]), [0xFF, 0x41, 0x5A, 0xF6, 0xFF]);
    assert_eq!(talk(&mut port, &[1, 0x44]), [0xFF, 0x41]);
    assert_eq!(talk(&mut port, &[1, 0x43, 0, 1]).len(), 5);
    assert_eq!(
        talk(&mut port, &[1, 0x45]),
        [0xFF, 0xF3, 0x5A, 1, 2, 0, 2, 1, 0]
    );
    talk(&mut port, &[1, 0x44, 0, 1, 3]);
    assert_eq!(talk(&mut port, &[1, 0x45])[5], 1);
    for (command, asked, answer) in [
        (0x46, 0, [0, 0, 1, 2, 0, 10]),
        (0x46, 1, [0, 0, 1, 1, 1, 20]),
        (0x47, 0, [0, 0, 2, 0, 1, 0]),
        (0x48, 1, [0, 0, 0, 0, 1, 0]),
        (0x4C, 0, [0, 0, 0, 4, 0, 0]),
        (0x4C, 1, [0, 0, 0, 7, 0, 0]),
        (0x4B, 1, [0; 6]),
    ] {
        assert_eq!(talk(&mut port, &[1, command, 0, asked])[3..], answer);
    }
    assert_eq!(talk(&mut port, &[1, 0x43])[1], 0xF3);
    assert_eq!(
        talk(&mut port, &[1, 0x42]),
        [0xFF, 0x73, 0x5A, 0xF0, 0xFF, 1, 2, 3, 4]
    );
}

#[test]
fn motors_turn_in_the_old_way_and_the_new_one() {
    let mut port = port(Kind::DualShock, false);
    let motors = |port: &Port| (port.pads[0].large_motor, port.pads[0].small_motor);
    talk(&mut port, &[1, 0x42, 0, 0x40, 1]);
    assert_eq!(motors(&port), (0, true));
    talk(&mut port, &[1, 0x42, 0, 0, 1]);
    assert_eq!(motors(&port), (0, false));
    talk(&mut port, &[1, 0x43, 0, 1]);
    let old = talk(&mut port, &[1, 0x4D, 0, 0, 1, 0xFF, 0xFF, 0xFF, 0xFF]);
    assert_eq!(old[3..], [0xFF; 6]);
    assert_eq!(
        talk(&mut port, &[1, 0x4D, 0, 0, 1, 0xFF, 0xFF, 0xFF, 0xFF])[3..5],
        [0, 1]
    );
    talk(&mut port, &[1, 0x43]);
    talk(&mut port, &[1, 0x42, 0, 1, 0x80]);
    assert_eq!(motors(&port), (0x80, true));
    talk(&mut port, &[1, 0x42, 0, 0x40, 0]);
    assert_eq!(motors(&port), (0, false));
}

#[test]
fn a_digital_controller_knows_no_other_command() {
    let mut port = port(Kind::Digital, false);
    assert_eq!(talk(&mut port, &[1, 0x43, 0, 1]), [0xFF, 0x41]);
    talk(&mut port, &[1, 0x42, 0, 0x40, 1]);
    assert!(!port.pads[0].small_motor);
    port.pads[0].is_connected = false;
    assert_eq!(talk(&mut port, &[1, 0x42]), [0xFF]);
}

#[test]
fn an_adaptor_tells_about_all_four() {
    let mut port = port(Kind::DualShock, true);
    port.pads[2].is_connected = false;
    assert_eq!(talk(&mut port, &[1, 0x42, 1]).len(), 5);
    let mut all = vec![0xFF, 0x80, 0x5A];
    for n in 0..4 {
        let low = (0xF0 + n) | 6;
        all.extend(match n {
            2 => [0xFF; 8],
            _ => [0x41, 0x5A, low, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF],
        });
    }
    assert_eq!(talk(&mut port, &[1, 0x42]), all);
    // Not asked for, so the first one alone.
    assert_eq!(talk(&mut port, &[1, 0x42, 1])[1], 0x41);
    assert_eq!(talk(&mut port, &[1, 0x42, 1]), all);
    // Asking every time gives nonsense every other time.
    assert_eq!(talk(&mut port, &[1, 0x42, 1]), [0xFF, 0x80, 0x5A, 0x41]);
    assert_eq!(talk(&mut port, &[1, 0x42]), all);
    // One of them by its number.
    assert_eq!(talk(&mut port, &[4, 0x42])[3], 0xF7);
    assert_eq!(talk(&mut port, &[3, 0x42]), [0xFF]);
    // Commands reach the controllers on this way, too.
    talk(&mut port, &[1, 0x42, 1]);
    let mut sent = vec![1, 0x42, 1];
    sent.extend([0x43, 0, 1, 0, 0, 0, 0, 0].repeat(4));
    talk(&mut port, &sent);
    assert_eq!([0, 1, 3].map(|n| port.pads[n].id()), [0xF3; 3]);
}

#[test]
fn players_sit_where_the_adaptors_are() {
    for (adaptors, seats) in [
        ([false; 2], &[(0, 0), (1, 0)][..]),
        ([true, false], &[(0, 0), (0, 1), (0, 2), (0, 3), (1, 0)]),
        ([false, true], &[(0, 0), (1, 0), (1, 1), (1, 2), (1, 3)]),
        (
            [true; 2],
            &[
                (0, 0),
                (0, 1),
                (0, 2),
                (0, 3),
                (1, 0),
                (1, 1),
                (1, 2),
                (1, 3),
            ],
        ),
    ] {
        let mut console = console_with_discs(false);
        console.plug(Kind::Analog, adaptors);
        let mut input = Input::NONE;
        for player in 0..MAX_PORTS {
            // The button A of libretro is the circle.
            input.pads[player] = 1 << 8 | (player as u16 & 1) << 4;
            input.sticks[player] = [i16::MIN, -1, 0, i16::MAX - player as i16 * 0x100];
        }
        let outputs = Outputs {
            video: false,
            audio: false,
        };
        console.step(&input, outputs);
        for (player, &(port, slot)) in seats.iter().enumerate() {
            let pad = &mut console.ports[port].pads[slot];
            let up = (player as u16 & 1) << 4;
            assert_eq!(pad.buttons, !(1 << 13 | up), "{adaptors:?} {player}");
            assert_eq!(pad.sticks, [0x80, 0xFF - player as u8, 0, 0x7F]);
            pad.large_motor = 0x80 + player as u8;
            pad.small_motor = player == 1;
        }
        let rumble = console.rumble();
        for (player, motors) in rumble[..seats.len()].iter().enumerate() {
            let strong = (0x80 + player as u16) * 0x101;
            assert_eq!(*motors, [strong, if player == 1 { 0xFFFF } else { 0 }]);
        }
        assert!(rumble[seats.len()..].iter().all(|&motors| motors == [0; 2]));

        // A state does not change what the user has plugged in.
        let saved = state(&mut console);
        let mut other = console_with_discs(false);
        other.plug(Kind::Digital, [true, false]);
        assert!(other.load_state(&saved));
        assert!(other.ports[0].has_adaptor && !other.ports[1].has_adaptor);
        assert!(other.ports[0].pads[0].is(Kind::Digital));
        assert!(console.load_state(&saved));
        assert!(state(&mut console) == saved);
    }
}
