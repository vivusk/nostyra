//! A CD as a drive sees it: whole 2352-byte sectors of data and audio tracks, addressed
//! by their position on the disc in frames (75 per second, minute 0 second 2 = frame
//! 150). Sectors that an image leaves out are made up: silent pregaps, and the headers
//! of images that hold user data only. One sector is read at a time.

use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use chd::Chd;
use content_file_source::ContentFile;
use flate2::read::DeflateDecoder;

use crate::cd_image_layouts::{bare_image, chd_image, cue_image, pbp_images};
use crate::chd_track_reader::frame_location;
use crate::disc_sector_reader::{DiscReader, SectorData, SECTOR_DATA_BYTES};
use crate::gd_image_layout::gdi_image;
use crate::gdi_sheet::HIGH_DENSITY_LBA;
use crate::m3u_playlist::playlist_entries;
use crate::{is_cue_ext, is_gdi_ext, is_m3u_ext, DiscError, CHD_EXT, PBP_EXT};

pub const RAW_BYTES: usize = 2352;
pub type RawSector = [u8; RAW_BYTES];

/// Frame of the first sector behind the lead-in: minute 0, second 2.
pub const FIRST_FRAME: u32 = 150;
/// Frame of the first sector in the high-density area of a GD-ROM.
pub const HIGH_DENSITY_FRAME: u32 = HIGH_DENSITY_LBA + FIRST_FRAME;
/// The most frames a disc may have: positions on a CD have two digits for the minutes, and a
/// GD-ROM ends at a fixed place.
const MOST_CD_FRAMES: u32 = 100 * 60 * 75;
const MOST_GD_FRAMES: u32 = 549_150 + FIRST_FRAME;
/// Sectors that a `.pbp` packs together.
pub(crate) const PACKED_SECTORS: u32 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CdTrack {
    pub number: u8,
    pub is_data: bool,
    /// Frame where the pregap (index 0) starts; `start` if the track has none.
    pub pregap: u32,
    /// Frame of index 1.
    pub start: u32,
}

/// How sectors are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    Raw,
    /// Audio with the bytes of each sample the other way round (CHD).
    Swapped,
    /// 2048 bytes of user data; the number is the sector mode.
    UserData(u8),
    /// Mode 2 without sync pattern and header: 2336 bytes.
    Headless,
}

impl Layout {
    pub(crate) fn bytes(self) -> usize {
        match self {
            Self::Raw | Self::Swapped => RAW_BYTES,
            Self::UserData(_) => SECTOR_DATA_BYTES,
            Self::Headless => 2336,
        }
    }
}

/// Where the sectors of an [`Area`] are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// Not in the image.
    Nowhere,
    File {
        file: usize,
        offset: u64,
    },
    /// Frame inside the CHD.
    Chd(u64),
    /// Sector inside the packed disc.
    Packed(u32),
}

/// Sectors that follow each other on the disc and in the image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Area {
    pub start: u32,
    pub count: u32,
    pub layout: Layout,
    pub place: Place,
}

/// One block of 16 sectors in a `.pbp`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pack {
    pub offset: u64,
    pub bytes: u32,
}

#[derive(Default)]
pub(crate) struct Sources {
    pub files: Vec<ContentFile>,
    pub chd: Option<Chd<BufReader<ContentFile>>>,
    pub packs: Vec<Pack>,
}

/// An opened disc.
pub struct CdImage {
    tracks: Vec<CdTrack>,
    lead_out: u32,
    areas: Vec<Area>,
    sources: Sources,
    /// The unpacked block that was needed last, and its number.
    block: Vec<u8>,
    block_number: Option<u32>,
    packed: Vec<u8>,
}

/// Opens every disc that `path` names: the entries of a `.m3u`, the discs of a `.pbp`, or
/// one `.cue`, `.gdi`, `.chd` or bare image.
pub fn open_cd_images(path: &Path) -> Result<Vec<CdImage>, DiscError> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if is_m3u_ext(ext) {
        let mut images = Vec::new();
        for entry in playlist_entries(path)? {
            images.extend(open_cd_images(&entry).map_err(|error| match error {
                DiscError::Io(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    DiscError::MissingFile(crate::m3u_playlist::display_name(&entry))
                }
                other => other,
            })?);
        }
        return Ok(images);
    }
    if ext.eq_ignore_ascii_case(PBP_EXT) {
        pbp_images(path)
    } else if is_cue_ext(ext) {
        Ok(vec![cue_image(path)?])
    } else if is_gdi_ext(ext) {
        Ok(vec![gdi_image(path)?])
    } else if ext.eq_ignore_ascii_case(CHD_EXT) {
        Ok(vec![chd_image(path)?])
    } else {
        Ok(vec![bare_image(path)?])
    }
}

impl CdImage {
    pub(crate) fn new(
        tracks: Vec<CdTrack>,
        areas: Vec<Area>,
        sources: Sources,
    ) -> Result<Self, DiscError> {
        let lead_out = areas
            .last()
            .and_then(|area| area.start.checked_add(area.count));
        let in_order = tracks
            .windows(2)
            .all(|pair| pair[0].start <= pair[1].pregap && pair[1].pregap <= pair[1].start);
        let is_gd = tracks.iter().any(|track| track.start == HIGH_DENSITY_FRAME);
        let most = if is_gd {
            MOST_GD_FRAMES
        } else {
            MOST_CD_FRAMES
        };
        match lead_out {
            Some(lead_out) if lead_out <= most && in_order && !tracks.is_empty() => Ok(Self {
                tracks,
                lead_out,
                areas,
                sources,
                block: Vec::new(),
                block_number: None,
                packed: Vec::new(),
            }),
            _ => Err(DiscError::Format("not the image of a CD")),
        }
    }

    /// In the order of the disc; never empty.
    pub fn tracks(&self) -> &[CdTrack] {
        &self.tracks
    }

    /// Frame behind the last sector.
    pub fn lead_out(&self) -> u32 {
        self.lead_out
    }

    /// The track that a frame belongs to, with its pregap. Frames in front of the first
    /// track belong to it.
    pub fn track_at(&self, frame: u32) -> &CdTrack {
        let at = self.tracks.partition_point(|track| track.pregap <= frame);
        &self.tracks[at.saturating_sub(1)]
    }

    /// Reads a whole sector. In front of the first area there is nothing but silence.
    pub fn read_raw(&mut self, frame: u32, out: &mut RawSector) -> Result<(), DiscError> {
        if frame >= self.lead_out {
            return Err(DiscError::SectorOutOfRange(frame));
        }
        let at = self.areas.partition_point(|area| area.start <= frame);
        let Some(area) = at.checked_sub(1).map(|at| self.areas[at].clone()) else {
            silence(frame, self.tracks[0].is_data, out);
            return Ok(());
        };
        let n = frame - area.start;
        if n >= area.count || area.place == Place::Nowhere {
            silence(frame, self.track_at(frame).is_data, out);
            return Ok(());
        }
        let bytes = area.layout.bytes();
        let target = match area.layout {
            Layout::Raw | Layout::Swapped => 0,
            Layout::UserData(1) | Layout::Headless => 16,
            Layout::UserData(_) => 24,
        };
        out.fill(0);
        let target = &mut out[target..target + bytes];
        match area.place {
            Place::Nowhere => {}
            Place::File { file, offset } => {
                let file = self
                    .sources
                    .files
                    .get_mut(file)
                    .ok_or(DiscError::SectorOutOfRange(frame))?;
                file.seek(SeekFrom::Start(offset + u64::from(n) * bytes as u64))?;
                file.read_exact(target)?;
            }
            Place::Chd(first) => self.read_chd(first + u64::from(n), frame, target)?,
            Place::Packed(first) => self.read_packed(first + n, frame, target)?,
        }
        match area.layout {
            Layout::Raw => {}
            Layout::Swapped => out
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .for_each(|pair| pair.swap(0, 1)),
            Layout::UserData(mode) => {
                write_header(frame, mode, out);
                if mode == 2 {
                    // Data, in both copies of the subheader.
                    (out[18], out[22]) = (8, 8);
                }
            }
            Layout::Headless => write_header(frame, 2, out),
        }
        Ok(())
    }

    fn read_chd(&mut self, chd_frame: u64, frame: u32, out: &mut [u8]) -> Result<(), DiscError> {
        let chd = self
            .sources
            .chd
            .as_mut()
            .ok_or(DiscError::SectorOutOfRange(frame))?;
        let (hunk, offset) = frame_location(chd_frame, u64::from(chd.header().hunk_size()));
        if self.block_number != Some(hunk) {
            self.block_number = None;
            if self.block.is_empty() {
                self.block = chd.get_hunksized_buffer();
            }
            chd.hunk(hunk)?
                .read_hunk_in(&mut self.packed, &mut self.block)?;
            self.block_number = Some(hunk);
        }
        copy_from(&self.block, offset as usize, out).ok_or(DiscError::SectorOutOfRange(frame))
    }

    fn read_packed(&mut self, sector: u32, frame: u32, out: &mut [u8]) -> Result<(), DiscError> {
        let number = sector / PACKED_SECTORS;
        if self.block_number != Some(number) {
            self.block_number = None;
            let pack = self
                .sources
                .packs
                .get(number as usize)
                .ok_or(DiscError::SectorOutOfRange(frame))?;
            let file = self
                .sources
                .files
                .first_mut()
                .ok_or(DiscError::SectorOutOfRange(frame))?;
            let size = PACKED_SECTORS as usize * RAW_BYTES;
            file.seek(SeekFrom::Start(pack.offset))?;
            self.block.resize(size, 0);
            if pack.bytes as usize == size {
                file.read_exact(&mut self.block)?;
            } else {
                self.packed.resize(pack.bytes as usize, 0);
                file.read_exact(&mut self.packed)?;
                DeflateDecoder::new(&self.packed[..]).read_exact(&mut self.block)?;
            }
            self.block_number = Some(number);
        }
        let offset = (sector % PACKED_SECTORS) as usize * RAW_BYTES;
        copy_from(&self.block, offset, out).ok_or(DiscError::SectorOutOfRange(frame))
    }
}

/// User data by logical sector (sector 0 = frame 150), for the file system readers.
impl DiscReader for CdImage {
    fn read_user_data(&mut self, lba: u32) -> Result<SectorData, DiscError> {
        let mut sector = [0; RAW_BYTES];
        self.read_raw(lba.saturating_add(FIRST_FRAME), &mut sector)?;
        let mut data = [0; SECTOR_DATA_BYTES];
        let at = if sector[15] == 1 { 16 } else { 24 };
        data.copy_from_slice(&sector[at..at + SECTOR_DATA_BYTES]);
        Ok(data)
    }

    fn sector_count(&self) -> u64 {
        u64::from(self.lead_out.saturating_sub(FIRST_FRAME))
    }
}

fn copy_from(source: &[u8], at: usize, out: &mut [u8]) -> Option<()> {
    out.copy_from_slice(source.get(at..at + out.len())?);
    Some(())
}

/// A sector that is on the disc but not in the image.
fn silence(frame: u32, is_data: bool, out: &mut RawSector) {
    out.fill(0);
    if is_data {
        write_header(frame, 2, out);
        (out[18], out[22]) = (0x20, 0x20);
    }
}

/// Sync pattern, position and mode.
fn write_header(frame: u32, mode: u8, out: &mut RawSector) {
    out[0] = 0;
    out[1..11].fill(0xFF);
    out[11] = 0;
    out[12..15].copy_from_slice(&to_msf(frame));
    out[15] = mode;
}

/// Minute, second and frame, two decimal digits per byte.
pub fn to_msf(frame: u32) -> [u8; 3] {
    [frame / 75 / 60 % 100, frame / 75 % 60, frame % 75].map(|n| (n / 10 * 16 + n % 10) as u8)
}

#[cfg(test)]
#[path = "cd_image_tests.rs"]
mod tests;
