//! The same disc in every format, sector by sector.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code: panics are the failure signal

use std::path::PathBuf;

use super::*;
use crate::test_gd_images::{write_gdi, write_redump_gd_cue};
use crate::test_images::{ps1_sectors, to_iso, to_raw, write, US_LICENCE};
use crate::test_pbp_image::{eboot, packed_disc};

const PREGAP: usize = 150;
const SONG: usize = 20;

/// Raw sectors of a data track, then those of a song (no sector like another).
fn disc() -> (Vec<u8>, Vec<u8>) {
    let data = to_raw(
        &ps1_sectors(Some(US_LICENCE), "BOOT = cdrom:\\SLUS_012.34;1"),
        2,
    );
    let song = (0..SONG * RAW_BYTES)
        .map(|i| (i * 7 + i / RAW_BYTES) as u8)
        .collect();
    (data, song)
}

fn sheet(dir: &Path, name: &str, text: &str) -> PathBuf {
    write(dir, name, text.as_bytes())
}

/// Checks tracks and all sectors against what [`disc`] says.
fn check(path: &Path) {
    let (data, song) = disc();
    let sectors = (data.len() / RAW_BYTES) as u32;
    let mut images = open_cd_images(path).unwrap();
    assert_eq!(images.len(), 1);
    let image = &mut images[0];
    let song_start = 150 + sectors + PREGAP as u32;
    assert_eq!(
        image.tracks(),
        [
            CdTrack {
                number: 1,
                is_data: true,
                pregap: 150,
                start: 150
            },
            CdTrack {
                number: 2,
                is_data: false,
                pregap: 150 + sectors,
                start: song_start
            }
        ]
    );
    assert_eq!(image.lead_out(), song_start + SONG as u32);
    let mut disc = data;
    disc.resize(disc.len() + PREGAP * RAW_BYTES, 0);
    disc.extend(song);
    let mut sector = [1; RAW_BYTES];
    for (frame, expected) in (150..).zip(disc.as_chunks::<RAW_BYTES>().0) {
        image.read_raw(frame, &mut sector).unwrap();
        assert!(sector == *expected, "frame {frame}");
    }
    assert!(image.read_raw(image.lead_out(), &mut sector).is_err());
    assert_eq!(image.track_at(0).number, 1);
    assert_eq!(image.track_at(149 + sectors).number, 1);
    assert_eq!(image.track_at(150 + sectors).number, 2);
    assert_eq!(crate::serial(image).unwrap().as_deref(), Some("SLUS-01234"));
}

#[test]
fn a_cue_sheet_with_pregap_in_file_or_not_and_one_file_or_two() {
    let dir = tempfile::tempdir().unwrap();
    let (data, song) = disc();
    write(dir.path(), "1.bin", &data);
    write(dir.path(), "2.bin", &song);
    let mut with_pregap = vec![0; PREGAP * RAW_BYTES];
    with_pregap.extend(&song);
    write(dir.path(), "2p.bin", &with_pregap);
    write(dir.path(), "all.bin", &[&data[..], &with_pregap].concat());
    write(dir.path(), "short.bin", &[&data[..], &song].concat());
    let first = "TRACK 01 MODE2/2352\nINDEX 01 00:00:00\n";
    let end = data.len() / RAW_BYTES;
    let at = |frame: usize| {
        format!(
            "{:02}:{:02}:{:02}",
            frame / 4500,
            frame / 75 % 60,
            frame % 75
        )
    };
    for text in [
        format!("FILE 1.bin BINARY\n{first}FILE 2.bin BINARY\nTRACK 02 AUDIO\nPREGAP 00:02:00\nINDEX 01 00:00:00\n"),
        format!("FILE 1.bin BINARY\n{first}FILE 2p.bin BINARY\nTRACK 02 AUDIO\nINDEX 00 00:00:00\nINDEX 01 00:02:00\n"),
        format!("FILE all.bin BINARY\n{first}TRACK 02 AUDIO\nINDEX 00 {}\nINDEX 01 {}\n", at(end), at(end + PREGAP)),
        format!("FILE short.bin BINARY\n{first}TRACK 02 AUDIO\nPREGAP 00:02:00\nINDEX 01 {}\n", at(end)),
    ] {
        check(&sheet(dir.path(), "a.cue", &text));
    }
    let list = sheet(dir.path(), "a.m3u", "a.cue\na.cue\n");
    assert_eq!(open_cd_images(&list).unwrap().len(), 2);
    let list = sheet(dir.path(), "b.m3u", "a.cue\nb.cue\n");
    let error = open_cd_images(&list).err().unwrap().to_string();
    assert!(error.contains("b.cue"), "{error}");
}

#[test]
fn a_chd_holds_audio_the_other_way_round() {
    let dir = tempfile::tempdir().unwrap();
    let (data, mut song) = disc();
    song.as_chunks_mut::<2>()
        .0
        .iter_mut()
        .for_each(|pair| pair.swap(0, 1));
    let frames = data.len() / RAW_BYTES;
    let mut raw = data;
    raw.resize(frames.next_multiple_of(4) * RAW_BYTES, 0);
    let first = format!(
        "TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:{frames} PREGAP:0 PGTYPE:MODE1 PGSUB:RW POSTGAP:0"
    );
    let outside = [&raw[..], &song].concat();
    let inside = [&raw[..], &vec![0; PREGAP * RAW_BYTES], &song].concat();
    for (raw, frames, kind) in [(outside, SONG, "MODE1"), (inside, SONG + PREGAP, "VAUDIO")] {
        let second = format!(
            "TRACK:2 TYPE:AUDIO SUBTYPE:NONE FRAMES:{frames} PREGAP:150 PGTYPE:{kind} PGSUB:RW POSTGAP:0"
        );
        let metas = [(*b"CHT2", first.clone()), (*b"CHT2", second)];
        let chd = crate::test_gd_images::chd_v5(&raw, &metas);
        check(&write(dir.path(), "a.chd", &chd));
    }
}

#[test]
fn eboots_with_one_disc_and_with_two() {
    let dir = tempfile::tempdir().unwrap();
    let (data, song) = disc();
    let raw = [&data[..], &vec![0; PREGAP * RAW_BYTES], &song].concat();
    let song_start = 150 + (data.len() / RAW_BYTES + PREGAP) as u32;
    let disc = packed_disc(&raw, Some(song_start));
    let one = eboot(std::slice::from_ref(&disc));
    check(&write(dir.path(), "a.pbp", &one));

    let two = eboot(&[disc.clone(), disc.clone()]);
    let path = write(dir.path(), "b.pbp", &two);
    let mut images = open_cd_images(&path).unwrap();
    assert_eq!(images.len(), 2);
    let mut sector = [0; RAW_BYTES];
    images[1].read_raw(song_start, &mut sector).unwrap();
    assert!(sector == song[..RAW_BYTES]);

    let mut encrypted = one.clone();
    let list = one.len() - disc.len() + 0x400;
    encrypted[list..list + 4].copy_from_slice(b"\0PGD");
    let path = write(dir.path(), "c.pbp", &encrypted);
    let error = open_cd_images(&path).err().unwrap().to_string();
    assert!(error.contains("encrypted"), "{error}");
}

#[test]
fn images_of_user_data_get_their_headers_back() {
    let dir = tempfile::tempdir().unwrap();
    let sectors = ps1_sectors(Some(US_LICENCE), "BOOT = cdrom:\\SLUS_012.34;1");
    let iso = write(dir.path(), "a.iso", &to_iso(&sectors));
    let raw = write(dir.path(), "a.bin", &to_raw(&sectors, 2));
    let mut iso = open_cd_images(&iso).unwrap().remove(0);
    let mut raw = open_cd_images(&raw).unwrap().remove(0);
    assert_eq!(iso.lead_out(), raw.lead_out());
    let (mut a, mut b) = ([0; RAW_BYTES], [0; RAW_BYTES]);
    for frame in 150..iso.lead_out() {
        iso.read_raw(frame, &mut a).unwrap();
        raw.read_raw(frame, &mut b).unwrap();
        assert!(a[..16] == b[..16] && a[24..] == b[24..], "frame {frame}");
        assert_eq!(a[16..24], [0, 0, 8, 0, 0, 0, 8, 0]);
    }
}

#[test]
fn damaged_images_are_refused_or_read_as_far_as_they_go() {
    let dir = tempfile::tempdir().unwrap();
    let (data, song) = disc();
    write(dir.path(), "1.bin", &data[..RAW_BYTES * 3 + 5]);
    let text = "FILE 1.bin BINARY\nTRACK 01 MODE2/2352\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nINDEX 01 98:00:00\n";
    let mut image = open_cd_images(&sheet(dir.path(), "a.cue", text)).unwrap();
    assert_eq!(image[0].lead_out(), 153);
    assert!(image[0].read_raw(u32::MAX, &mut [0; RAW_BYTES]).is_err());
    for text in [
        "",
        "FILE 1.bin BINARY\n",
        "FILE no.bin BINARY\nTRACK 01 MODE2/2352\n",
    ] {
        assert!(open_cd_images(&sheet(dir.path(), "a.cue", text)).is_err());
    }
    let packed = packed_disc(&[&data[..], &song].concat(), Some(400));
    for cut in [0, 4, 0x28, 0x1000, 0x10_0000] {
        let mut pbp = b"\0PBP".to_vec();
        pbp.resize(0x24, 0);
        pbp.extend(0x28u32.to_le_bytes());
        pbp.extend(&packed[..cut]);
        // Cut behind the lists, only the sectors are missing.
        if let Ok(mut images) = open_cd_images(&write(dir.path(), "a.pbp", &pbp)) {
            assert!(images[0].read_raw(200, &mut [0; RAW_BYTES]).is_err());
        }
    }
}

#[test]
fn the_second_area_of_a_gd_rom_is_where_the_drive_expects_it() {
    let dir = tempfile::tempdir().unwrap();
    let gdi = write_gdi(dir.path(), "game", "T-1234", true);
    let cue = write_redump_gd_cue(dir.path(), "game2", "T-1234");
    for path in [gdi, cue] {
        let mut image = open_cd_images(&path).unwrap().remove(0);
        assert_eq!(image.tracks()[2].start, HIGH_DENSITY_FRAME);
        assert!(image.lead_out() > HIGH_DENSITY_FRAME);
        let boot = image.read_user_data(45_000).unwrap();
        assert!(boot.starts_with(b"SEGA SEGAKATANA"));
        // Between the areas there is silence.
        let mut sector = [1; RAW_BYTES];
        image.read_raw(40_000, &mut sector).unwrap();
        assert!(sector.iter().all(|&byte| byte == 0) || image.track_at(40_000).is_data);
    }
}
