use super::*;

/// One with something in every list.
fn wii() -> Wii {
    let mut wii = Wii::default();
    wii.registers[5] = 0x1234_5678;
    wii.mailbox.orders.push_back((9, 0x8000_1000));
    wii.mailbox.answers.push(Answer {
        due: 1 << 40,
        order: 7,
        result: -4,
    });
    let ios = &mut wii.ios;
    ios.hold(Open::File {
        path: "/a/b".into(),
        position: 3,
        mode: 1,
    });
    ios.hold(Open::Radio);
    ios.hold(Open::WorldTime);
    ios.release(1);
    let done = ios.nand.put("/a/b", Rights::ALL, &[1, 2, 3, 4]);
    assert!(done.is_ok());
    ios.nand.make_all("/empty");
    ios.drive.trouble = 0x5_2000;
    ios.buttons = Some(0x8000_2000);
    ios.done.push((5, -6));
    ios.radio.events.packets.push_back(vec![1, 2, 3]);
    let span = Span { at: 8, bytes: 9 };
    ios.radio.data.orders.push_back((4, span));
    for link in &mut ios.radio.links {
        link.state = State::Away;
    }
    let link = &mut ios.radio.links[2];
    link.state = State::Connected;
    link.message = vec![7; 9];
    link.remote.held = Some(Held {
        buttons: 8,
        pointer: Some([0.5, -0.25]),
        nunchuk: Some(Nunchuk::default()),
        ..Held::default()
    });
    link.remote.answers.push_back(vec![0x22, 0, 0, 0x16, 0]);
    wii.hands[1] = Hand {
        points: true,
        pointer: [1.0, -1.0],
        shaken: [4, 7],
        ..Hand::default()
    };
    wii
}

const DUE: [u64; 2] = [77, u64::MAX];

/// Once this is released, a change here means that states of players can no longer be read.
const LAYOUT: u64 = 0x6588_05D1_689B_EBEF;

#[test]
fn everything_comes_back() {
    let state = wii().save(DUE);
    let (mut new, due) = Wii::default().load(&state).expect("a state");
    assert_eq!(due, DUE);
    assert_eq!(new.ios.nand.file("/a/b"), Some(&[1, 2, 3, 4][..]));
    assert!(new.ios.is_open("/a/b"));
    assert!(new.save(due) == state);
}

#[test]
fn a_released_layout_stays() {
    let state = wii().save(DUE);
    let sum = state.iter().fold(0xCBF2_9CE4_8422_2325u64, |sum, byte| {
        (sum ^ u64::from(*byte)).wrapping_mul(0x100_0000_01B3)
    });
    assert_eq!(sum, LAYOUT, "{sum:#X}");
}

#[test]
fn damaged_states_are_refused_or_harmless() {
    let state = wii().save(DUE);
    for end in (0..state.len()).step_by(7) {
        assert!(Wii::default().load(&state[..end]).is_none());
    }
    let mut longer = state.clone();
    longer.push(0);
    assert!(Wii::default().load(&longer).is_none());
    for at in 0..state.len() {
        for bit in [0, 3, 7] {
            let mut bad = state.clone();
            bad[at] ^= 1 << bit;
            if let Some((mut new, due)) = Wii::default().load(&bad) {
                new.ios.radio.moment(&[]);
                new.save(due);
            }
        }
    }
}
