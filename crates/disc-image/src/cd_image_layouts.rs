//! Which sectors lie where, for each image format that [`crate::cd_image`] opens.

use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use chd::metadata::Metadata;
use chd::Chd;
use content_file_source::stream_len;

use crate::cd_image::{
    Area, CdImage, CdTrack, Layout, Pack, Place, Sources, FIRST_FRAME, HIGH_DENSITY_FRAME,
    PACKED_SECTORS, RAW_BYTES,
};
use crate::chd_gd_tracks::{is_data, track_field, track_table};
use crate::chd_track_reader::CHD_FRAME_BYTES;
use crate::cue_sheet::{CueSheet, TrackArea, TrackMode};
use crate::disc_sector_reader::{open_track_file, SYNC};
use crate::DiscError;

const MAX_HUNK_BYTES: u32 = 1024 * 1024;

pub(crate) fn to_u32(value: u64) -> Result<u32, DiscError> {
    u32::try_from(value).map_err(|_| DiscError::Format("image too large for a CD"))
}

pub(crate) fn track_number(number: u32) -> Result<u8, DiscError> {
    u8::try_from(number)
        .ok()
        .filter(|n| (1..=99).contains(n))
        .ok_or(DiscError::Format("track number out of range"))
}

/// A `.bin` or `.iso` without a sheet: one data track.
pub(crate) fn bare_image(path: &Path) -> Result<CdImage, DiscError> {
    let mut file = content_file_source::open(path)?;
    let mut head = [0; 12];
    let is_raw = file.read_exact(&mut head).is_ok() && head == SYNC;
    let layout = if is_raw {
        Layout::Raw
    } else {
        Layout::UserData(2)
    };
    let count = to_u32(stream_len(file.as_mut())? / layout.bytes() as u64)?;
    let track = CdTrack {
        number: 1,
        is_data: true,
        pregap: FIRST_FRAME,
        start: FIRST_FRAME,
    };
    let area = Area {
        start: FIRST_FRAME,
        count,
        layout,
        place: Place::File { file: 0, offset: 0 },
    };
    let sources = Sources {
        files: vec![file],
        ..Sources::default()
    };
    CdImage::new(vec![track], vec![area], sources)
}

pub(crate) fn cue_image(path: &Path) -> Result<CdImage, DiscError> {
    let sheet = CueSheet::read(path)?;
    let (mut tracks, mut areas, mut sources) = (Vec::new(), Vec::new(), Sources::default());
    // Where the disc goes on.
    let mut frame = FIRST_FRAME;
    let mut is_high = false;
    for (cue_file, file_path) in sheet.files.iter().zip(sheet.referenced_paths(path)) {
        let mut file = open_track_file(&file_path)?;
        let length = stream_len(file.as_mut())?;
        sources.files.push(file);
        let file = sources.files.len() - 1;
        let mut offset = 0;
        for (i, track) in cue_file.tracks.iter().enumerate() {
            let layout = match track.mode {
                TrackMode::Mode1Raw | TrackMode::Mode2Raw | TrackMode::Audio => Layout::Raw,
                TrackMode::Mode1Cooked => Layout::UserData(2),
                TrackMode::Other => return Err(DiscError::Format("track mode not supported")),
            };
            let index1 = track.index01.unwrap_or(0);
            // What is in the file in front of the first track belongs to it.
            let first = if i == 0 {
                0
            } else {
                track.index00.unwrap_or(index1).min(index1)
            };
            let stored_pregap = index1 - first;
            if tracks.is_empty() {
                // The two seconds in front of the first track are there in any case.
                frame -= stored_pregap.min(frame);
            }
            if track.area == TrackArea::High && !is_high {
                // The second area of a GD-ROM begins at a fixed place.
                is_high = true;
                frame = frame.max(HIGH_DENSITY_FRAME - stored_pregap.min(HIGH_DENSITY_FRAME));
            }
            let pregap = frame;
            if !tracks.is_empty() && track.pregap > 0 {
                areas.push(Area {
                    start: frame,
                    count: track.pregap,
                    layout: Layout::Raw,
                    place: Place::Nowhere,
                });
                frame += track.pregap;
            }
            let bytes = layout.bytes() as u64;
            let available = length.saturating_sub(offset) / bytes;
            let next = cue_file
                .tracks
                .get(i + 1)
                .and_then(|next| next.index00.or(next.index01));
            let count = match next {
                Some(next) => u64::from(next.saturating_sub(first)).min(available),
                None => available,
            };
            let count = to_u32(count)?;
            tracks.push(CdTrack {
                number: track_number(track.number)?,
                is_data: track.mode.is_data(),
                pregap,
                start: frame + stored_pregap,
            });
            areas.push(Area {
                start: frame,
                count,
                layout,
                place: Place::File { file, offset },
            });
            frame = frame
                .checked_add(count)
                .ok_or(DiscError::Format("image too large for a CD"))?;
            offset += u64::from(count) * bytes;
        }
    }
    CdImage::new(tracks, areas, sources)
}

pub(crate) fn chd_image(path: &Path) -> Result<CdImage, DiscError> {
    let mut chd = Chd::open(BufReader::new(content_file_source::open(path)?), None)?;
    let hunk_bytes = chd.header().hunk_size();
    if hunk_bytes == 0
        || hunk_bytes > MAX_HUNK_BYTES
        || u64::from(hunk_bytes) % CHD_FRAME_BYTES != 0
    {
        return Err(DiscError::Format("CHD is not a CD image (hunk size)"));
    }
    let metas: Vec<Metadata> = chd.metadata_refs().try_into()?;
    let (mut tracks, mut areas) = (Vec::new(), Vec::new());
    let mut frame = u64::from(FIRST_FRAME);
    for entry in track_table(&metas) {
        let number = |key| {
            track_field(&entry.text, key)
                .and_then(|v| v.parse::<u32>().ok())
                .map_or(0, u64::from)
        };
        let layout = match track_field(&entry.text, "TYPE") {
            Some("AUDIO") => Layout::Swapped,
            Some("MODE1_RAW" | "MODE2_RAW") => Layout::Raw,
            Some("MODE1") => Layout::UserData(1),
            Some("MODE2_FORM1") => Layout::UserData(2),
            Some("MODE2" | "MODE2_FORM_MIX") => Layout::Headless,
            _ => return Err(DiscError::Format("CHD track type not supported")),
        };
        let (pregap, frames) = (number("PREGAP"), number("FRAMES"));
        let is_stored = track_field(&entry.text, "PGTYPE").is_some_and(|t| t.starts_with('V'));
        if tracks.is_empty() {
            // The two seconds in front of the first track are there in any case.
            frame = frame.saturating_sub(pregap);
        }
        let start = frame + pregap;
        tracks.push(CdTrack {
            number: track_number(entry.number)?,
            is_data: is_data(&entry),
            pregap: to_u32(frame)?,
            start: to_u32(start)?,
        });
        let mut push = |from: u64, count: u64, place| -> Result<(), DiscError> {
            if count > 0 {
                areas.push(Area {
                    start: to_u32(from)?,
                    count: to_u32(count)?,
                    layout,
                    place,
                });
            }
            Ok(())
        };
        let stored_from = if is_stored {
            frame
        } else {
            push(frame, pregap, Place::Nowhere)?;
            start
        };
        push(stored_from, frames, Place::Chd(entry.first_frame))?;
        frame = stored_from + frames;
        push(frame, number("POSTGAP"), Place::Nowhere)?;
        frame += number("POSTGAP");
    }
    let sources = Sources {
        chd: Some(chd),
        ..Sources::default()
    };
    CdImage::new(tracks, areas, sources)
}

/// Offsets of the discs inside the game data of an eboot.
const DISC_LIST: u64 = 0x200;
const MAX_DISCS: usize = 5;
/// Places inside a disc.
const GAME_ID: usize = 0x400;
const TRACK_LIST: usize = 0x800;
const PACK_LIST: usize = 0x4000;
const PACKS: u64 = 0x10_0000;

/// Every disc of an `EBOOT.PBP`.
pub(crate) fn pbp_images(path: &Path) -> Result<Vec<CdImage>, DiscError> {
    let mut file = content_file_source::open(path)?;
    let mut read = |at: u64, bytes: usize| -> Result<Vec<u8>, DiscError> {
        let mut data = vec![0; bytes];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut data)
            .map_err(|_| DiscError::Format("PBP is cut short"))?;
        Ok(data)
    };
    let header = read(0, 0x28)?;
    if !header.starts_with(b"\0PBP") {
        return Err(DiscError::Format("not a PBP file"));
    }
    let psar = u64::from(word(&header, 0x24));
    let magic = read(psar, 16)?;
    let mut discs = Vec::new();
    if magic.starts_with(b"PSTITLEIMG") {
        let list = read(psar + DISC_LIST, 4 * MAX_DISCS)?;
        discs.extend(
            (0..MAX_DISCS)
                .map(|i| u64::from(word(&list, 4 * i)))
                .take_while(|&offset| offset != 0)
                .map(|offset| psar + offset),
        );
    } else {
        discs.push(psar);
    }
    discs
        .into_iter()
        .map(|disc| {
            let head = read(disc, PACKS as usize)?;
            let file = content_file_source::open(path)?;
            pbp_disc(&head, disc, file)
        })
        .collect()
}

fn pbp_disc(
    head: &[u8],
    disc: u64,
    file: content_file_source::ContentFile,
) -> Result<CdImage, DiscError> {
    if !head.starts_with(b"PSISOIMG") {
        return Err(DiscError::Format("PBP holds no PlayStation disc"));
    }
    if head[GAME_ID..].starts_with(b"\0PGD") {
        return Err(DiscError::Format("PBP is encrypted"));
    }
    let largest = PACKED_SECTORS * RAW_BYTES as u32;
    let packs: Vec<Pack> = head[PACK_LIST..]
        .as_chunks::<32>()
        .0
        .iter()
        .map(|entry| Pack {
            offset: disc + PACKS + u64::from(word(entry, 0)),
            // The upper half has other uses.
            bytes: word(entry, 4) & 0xFFFF,
        })
        .take_while(|pack| (1..=largest).contains(&pack.bytes))
        .collect();
    let mut count = packs.len() as u32 * PACKED_SECTORS;
    let mut tracks = Vec::new();
    for entry in head[TRACK_LIST..TRACK_LIST + 0xA00].as_chunks::<10>().0 {
        let position = |at: usize| {
            let [m, s, f] = [entry[at], entry[at + 1], entry[at + 2]].map(from_bcd);
            (m * 60 + s) * 75 + f
        };
        let (index0, index1) = (position(3), position(7));
        let point = entry[2];
        if point == 0xA2 && (FIRST_FRAME..FIRST_FRAME + count).contains(&index1) {
            // The end of the disc; the last block is filled up.
            count = index1 - FIRST_FRAME;
        }
        if (1..=0x99).contains(&point) {
            let start = if index1 == 0 { index0 } else { index1 };
            tracks.push(CdTrack {
                number: track_number(from_bcd(point))?,
                is_data: entry[0] & 0x40 != 0,
                pregap: if index0 == 0 || index0 > start {
                    start
                } else {
                    index0
                },
                start,
            });
        }
    }
    tracks.sort_by_key(|track| track.number);
    // Lists name the first track twice: at first by mistake as audio.
    tracks.reverse();
    tracks.dedup_by_key(|track| track.number);
    tracks.reverse();
    if let Some(first) = tracks.first_mut() {
        first.is_data = true;
    }
    let area = Area {
        start: FIRST_FRAME,
        count,
        layout: Layout::Raw,
        place: Place::Packed(0),
    };
    let sources = Sources {
        files: vec![file],
        packs,
        ..Sources::default()
    };
    CdImage::new(tracks, vec![area], sources)
}

fn word(bytes: &[u8], at: usize) -> u32 {
    crate::param_sfo::le32(bytes, at)
}

fn from_bcd(value: u8) -> u32 {
    u32::from(value >> 4) * 10 + u32::from(value & 15)
}
