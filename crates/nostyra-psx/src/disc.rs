//! The discs of a game: the files behind them, and which one is in the drive.
//!
//! Nothing in here is part of a state but the disc's number and identity. Sectors are read
//! when the drive passes them, and again after a state was loaded.

use std::path::Path;

use disc_image::iso9660_root::{read_extent, PrimaryVolume};
use disc_image::playstation_disc_id::{region, DiscRegion};
use disc_image::{open_cd_images, CdImage, DiscReader, RawSector};

/// A sector that is not there.
pub const NO_SECTOR: u32 = u32::MAX;

/// Sectors that are kept: the one on its way, the one announced, and the one being read.
const KEPT: usize = 4;

pub struct Disc {
    pub image: CdImage,
    /// The same for every kind of image file of a disc. Never 0.
    pub id: u64,
    pub region: Option<DiscRegion>,
    label: String,
}

impl Disc {
    fn new(mut image: CdImage, label: String) -> Self {
        let region = region(&mut image).ok().flatten();
        Self {
            id: identity(&mut image),
            image,
            region,
            label,
        }
    }

    pub fn has_data(&self) -> bool {
        self.image.tracks()[0].is_data
    }
}

/// A hash (FNV-1a) of what tells discs apart: the volume descriptor and the settings for the
/// start, or where the songs start. Images of the same disc can have other tracks behind the
/// first one, or none, so those do not count if there is data.
fn identity(image: &mut CdImage) -> u64 {
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    let mut mix = |bytes: &[u8]| {
        for &byte in bytes {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3);
        }
    };
    match image.read_user_data(16) {
        Ok(sector) if image.tracks()[0].is_data => {
            mix(&sector);
            if let Ok(volume) = PrimaryVolume::read(image) {
                if let Ok(Some(settings)) = volume.find_root_file(image, "SYSTEM.CNF") {
                    mix(&read_extent(image, settings, 0x800).unwrap_or_default());
                }
            }
        }
        _ => image
            .tracks()
            .iter()
            .for_each(|track| mix(&track.start.to_le_bytes())),
    }
    hash.max(1)
}

struct Kept {
    frame: u32,
    data: Box<RawSector>,
}

#[derive(Default)]
pub struct Discs {
    list: Vec<Disc>,
    /// The disc in the drive.
    current: usize,
    kept: Vec<Kept>,
    /// The entry of `kept` that was asked for last.
    last: usize,
}

impl Discs {
    pub fn open(path: &Path) -> Result<Self, String> {
        let images = open_cd_images(path).map_err(|error| error.to_string())?;
        if images.is_empty() {
            return Err("The list names no disc.".into());
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let is_alone = images.len() == 1;
        let list = images
            .into_iter()
            .enumerate()
            .map(|(i, image)| {
                let label = if is_alone {
                    name.to_string()
                } else {
                    format!("{name} ({})", i + 1)
                };
                Disc::new(image, label)
            })
            .collect();
        Ok(Self {
            list,
            ..Self::default()
        })
    }

    pub fn count(&self) -> usize {
        self.list.len()
    }

    pub fn index(&self) -> usize {
        self.current
    }

    pub fn label(&self, index: usize) -> Option<String> {
        self.list.get(index).map(|disc| disc.label.clone())
    }

    pub fn current(&self) -> Option<&Disc> {
        self.list.get(self.current)
    }

    pub fn current_mut(&mut self) -> Option<&mut Disc> {
        self.list.get_mut(self.current)
    }

    /// 0 without a disc.
    pub fn id(&self) -> u64 {
        self.current().map_or(0, |disc| disc.id)
    }

    /// Puts another disc in the drive.
    pub fn select(&mut self, index: usize) -> bool {
        let is_there = index < self.list.len();
        if is_there && index != self.current {
            self.current = index;
            self.kept.clear();
        }
        is_there
    }

    /// The disc that a state asks for; `index` if there are several copies.
    pub fn find(&self, id: u64, index: usize) -> Option<usize> {
        let is_it = |i: &usize| self.list.get(*i).map_or(0, |disc| disc.id) == id;
        Some(index)
            .filter(is_it)
            .or_else(|| (0..self.list.len()).find(is_it))
    }

    /// The position behind the last track.
    pub fn lead_out(&self) -> u32 {
        self.current().map_or(0, |disc| disc.image.lead_out())
    }

    /// A sector, or zeros if it cannot be read.
    pub fn sector(&mut self, frame: u32) -> &RawSector {
        const NOTHING: &RawSector = &[0; disc_image::cd_image::RAW_BYTES];
        if self.kept.get(self.last).map(|kept| kept.frame) != Some(frame) {
            let Some(disc) = self.list.get_mut(self.current) else {
                return NOTHING;
            };
            self.last = match self.kept.iter().position(|kept| kept.frame == frame) {
                Some(at) => at,
                None => {
                    // The oldest makes room.
                    let mut data = if self.kept.len() < KEPT {
                        Box::new(*NOTHING)
                    } else {
                        self.kept.remove(0).data
                    };
                    if disc.image.read_raw(frame, &mut data).is_err() {
                        data.fill(0);
                    }
                    self.kept.push(Kept { frame, data });
                    self.kept.len() - 1
                }
            };
        }
        self.kept.get(self.last).map_or(NOTHING, |kept| &kept.data)
    }

    pub fn volume(&mut self) -> Option<PrimaryVolume> {
        PrimaryVolume::read(&mut self.current_mut()?.image).ok()
    }
}
