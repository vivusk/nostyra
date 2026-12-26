use nostyra_core_kit::SavedState;

use super::super::dialog_tests::call;
use super::super::idle_console;
use super::*;
use crate::clock::PICTURE;

const SAMPLES: u32 = 0x0891_0000;
const LEVEL: i16 = 8000;

fn console() -> Console {
    let mut c = idle_console();
    let samples = LEVEL.to_le_bytes().repeat(2 * 65_472);
    c.write_bytes(SAMPLES, &samples);
    c
}

/// Plays for so many pictures. Returns the left side.
fn listen(c: &mut Console, pictures: usize) -> Vec<i16> {
    let mut heard = Vec::new();
    for _ in 0..pictures {
        c.run_picture(false);
        heard.extend(c.audio.iter().step_by(2));
    }
    heard
}

#[test]
fn wrong_calls_get_the_errors_of_a_console() {
    let mut c = console();
    let c = &mut c;
    for (name, arguments, result) in [
        ("sceAudioOutput", &[0, 0x8000, SAMPLES][..], 0x8026_0001),
        ("sceAudioOutput", &[9, 0x8000, SAMPLES], 0x8026_0003),
        ("sceAudioOutput", &[0, 0x1_0000, SAMPLES], 0x8026_000B),
        ("sceAudioChRelease", &[0], 0x8026_0008),
        ("sceAudioSetChannelDataLen", &[0, 64], 0x8026_0001),
        ("sceAudioChangeChannelConfig", &[0, 0], 0x8026_0008),
        ("sceAudioChReserve", &[8, 64, 0], 0x8026_0003),
        ("sceAudioChReserve", &[1, 65, 0], 0x8026_0006),
        ("sceAudioChReserve", &[1, 64, 5], 0x8026_0007),
        ("sceAudioChReserve", &[0, 64, 0], 0),
        ("sceAudioChReserve", &[0, 64, 0], 0x8026_0003),
        ("sceAudioOutput2Release", &[], 0x8026_0008),
        ("sceAudioOutput2ChangeLength", &[1024], 0x8026_0008),
        ("sceAudioOutput2OutputBlocking", &[0, SAMPLES], 0x8026_0008),
        ("sceAudioOutput2GetRestSample", &[], 0x8026_0008),
        ("sceAudioOutput2Reserve", &[16], 0x8000_0104),
        ("sceAudioSRCChReserve", &[1024, 44_100, 1], 0x8000_0104),
        ("sceAudioSRCChReserve", &[1024, 44_100, 4], 0x8000_0003),
        ("sceAudioSRCChReserve", &[1024, 44_101, 2], 0x8026_000A),
        ("sceAudioOutput2Reserve", &[1024], 0),
        ("sceAudioOutput2Reserve", &[1024], 0x8026_8002),
        ("sceAudioOutput2ChangeLength", &[16], 0x8026_0006),
        ("sceAudioOutput2ChangeLength", &[4112], 0x8026_0006),
        ("sceAudioOutput2ChangeLength", &[0x4000_0000], 0x8026_0006),
        ("sceAudioOutput2ChangeLength", &[4111], 0),
        ("sceAudioOutput2OutputBlocking", &[0x8000, SAMPLES], 4111),
        ("sceAudioOutput2Release", &[], 0x8026_8002),
    ] {
        assert_eq!(call(c, name, arguments), result, "{name} {arguments:x?}");
    }
    for number in (1..8).rev() {
        assert_eq!(call(c, "sceAudioChReserve", &[u32::MAX, 64, 0]), number);
    }
    let none = call(c, "sceAudioChReserve", &[u32::MAX, 64, 0]);
    assert_eq!(none, 0x8026_0005);
}

#[test]
fn pieces_of_every_rate_follow_each_other() {
    for rate in RATES {
        let mut c = console();
        call(&mut c, "sceAudioSRCChReserve", &[1000, rate, 2]);
        let mut heard = Vec::new();
        for _ in 0..200 {
            while c.kernel.channels[WHOLE].free_at > c.clock + PICTURE {
                heard.extend(listen(&mut c, 1));
            }
            // As a thread does it that is always in time.
            let mut channel = c.kernel.channels[WHOLE];
            let begins = channel.free_at.max(c.clock);
            c.send(&channel, SAMPLES, begins);
            channel.free_at = begins + channel.duration();
            c.kernel.channels[WHOLE] = channel;
        }
        let first = heard.iter().position(|&sample| sample != 0);
        let first = first.expect("there is sound");
        assert!(
            heard[first..].iter().all(|&sample| sample == LEVEL),
            "{rate}"
        );
        assert!(heard.len() - first > 100 * 1000 * 44_100 / rate as usize);
    }
}

#[test]
fn a_state_has_what_is_heard_next() {
    let mut c = console();
    assert_eq!(call(&mut c, "sceAudioChReserve", &[0, 7936, 0]), 0);
    call(&mut c, "sceAudioOutput", &[0, 0x8000, SAMPLES]);
    listen(&mut c, 3);
    let mut state = vec![0; c.state_size()];
    assert!(c.save_state(&mut state));
    let straight = listen(&mut c, 20);
    assert!(straight.contains(&LEVEL) && straight.ends_with(&[0]));
    let mut again = console();
    assert!(again.load_state(&state));
    assert_eq!(listen(&mut again, 20), straight);
}

#[test]
fn nothing_is_heard_after_a_reset() {
    let mut c = console();
    listen(&mut c, 50);
    assert_eq!(call(&mut c, "sceAudioChReserve", &[0, 65_472, 0]), 0);
    call(&mut c, "sceAudioOutput", &[0, 0x8000, SAMPLES]);
    c.reset();
    let heard = listen(&mut c, 60);
    assert!(heard.iter().all(|&sample| sample == 0));
    assert!((44_100..44_300).contains(&heard.len()));
}
