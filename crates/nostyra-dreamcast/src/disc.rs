//! The discs of a game. Sectors are read when the drive needs them; a disc is never in
//! memory as a whole. Nothing in here is part of a state but the disc's identity.

use std::path::Path;

use disc_image::cd_image::HIGH_DENSITY_FRAME;
use disc_image::iso9660_root::PrimaryVolume;
use disc_image::{open_cd_images, CdImage, DiscError, DiscReader, IpBin, SECTOR_DATA_BYTES};

/// The head of the disc: 16 sectors with its name, and the first steps of its program.
pub const HEAD: usize = 16 * SECTOR_DATA_BYTES;

pub struct Disc {
    pub image: CdImage,
    pub head: Box<[u8]>,
    /// The first frame of the area with the program.
    pub start: u32,
    /// The same for every kind of image file of a disc.
    pub id: u64,
    label: String,
}

/// The file system counts from the disc's start, but its head lies in the outer area.
struct Outer<'a> {
    image: &'a mut CdImage,
    start: u32,
}

impl DiscReader for Outer<'_> {
    fn read_user_data(&mut self, lba: u32) -> Result<[u8; SECTOR_DATA_BYTES], DiscError> {
        let is_head = lba < self.start - 150;
        let shift = if is_head { self.start - 150 } else { 0 };
        self.image.read_user_data(lba + shift)
    }

    fn sector_count(&self) -> u64 {
        self.image.sector_count()
    }
}

impl Disc {
    fn new(mut image: CdImage, label: String) -> Result<Self, String> {
        // On a CD, the program is on the last data track.
        let last = image.tracks().iter().rev().find(|track| track.is_data);
        let last = last.map_or(150, |track| track.start.max(150));
        let start = [HIGH_DENSITY_FRAME, last]
            .into_iter()
            .find(|start| {
                let sector = image.read_user_data(start - 150);
                sector.is_ok_and(|sector| IpBin::parse(&sector).is_some())
            })
            .ok_or("This is not a Dreamcast disc.")?;
        let mut head = Vec::with_capacity(HEAD);
        for i in 0..16 {
            let sector = image.read_user_data(start - 150 + i);
            head.extend(sector.map_err(|error| error.to_string())?);
        }
        Ok(Self {
            id: identity(&head),
            head: head.into(),
            image,
            start,
            label,
        })
    }

    /// The file that the console starts.
    pub fn program(&mut self) -> Result<Vec<u8>, String> {
        let name = String::from_utf8_lossy(&self.head[0x60..0x70]);
        let name = name.trim_end_matches(['\0', ' ']).to_owned();
        let mut reader = Outer {
            image: &mut self.image,
            start: self.start,
        };
        let text = |error: DiscError| error.to_string();
        let volume = PrimaryVolume::read(&mut reader).map_err(text)?;
        let file = volume.find_root_file(&mut reader, &name).map_err(text)?;
        let file = file.ok_or_else(|| format!("The disc has no file {name}."))?;
        let mut program = Vec::new();
        for i in 0..file.size.div_ceil(2048).min(8192) {
            let sector = reader
                .read_user_data(file.lba.saturating_add(i))
                .map_err(text)?;
            program.extend(sector);
        }
        program.truncate(file.size as usize);
        Ok(program)
    }

    /// Where the console is from that this disc is made for: `J`, `U` or `E`.
    pub fn region(&self) -> u8 {
        let areas = &self.head[0x30..0x38];
        *areas
            .iter()
            .find(|area| b"JUE".contains(area))
            .unwrap_or(&b'U')
    }

    /// The number of the product, with spaces around it.
    pub fn product(&self) -> String {
        self.head[0x40..0x4A]
            .iter()
            .map(|&byte| char::from(byte))
            .collect()
    }

    /// The user data of a sector, or nothing if it cannot be read.
    pub fn read(&mut self, frame: u32) -> Option<[u8; SECTOR_DATA_BYTES]> {
        self.image.read_user_data(frame.checked_sub(150)?).ok()
    }

    pub fn is_gd(&self) -> bool {
        self.start == HIGH_DENSITY_FRAME
    }
}

/// A hash (FNV-1a) of the disc's head.
fn identity(head: &[u8]) -> u64 {
    let hash = head.iter().fold(0xCBF2_9CE4_8422_2325_u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    });
    hash.max(1)
}

#[derive(Default)]
pub struct Discs {
    pub list: Vec<Disc>,
    /// The disc in the drive, or the one that goes in when it is closed.
    pub current: usize,
    /// The drive is open.
    pub is_out: bool,
}

impl Discs {
    pub fn open(path: &Path) -> Result<Self, String> {
        // It would be taken for a broken disc.
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("cdi"))
        {
            return Err("This core does not read CDI images. It plays GDI, CUE and CHD.".into());
        }
        let images = open_cd_images(path).map_err(|error| error.to_string())?;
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
            .collect::<Result<Vec<_>, _>>()?;
        if list.is_empty() {
            return Err("The list names no disc.".into());
        }
        Ok(Self {
            list,
            ..Self::default()
        })
    }

    pub fn disc(&mut self) -> Option<&mut Disc> {
        if self.is_out {
            return None;
        }
        self.list.get_mut(self.current)
    }

    /// Identity of the chosen disc, 0 without one.
    pub fn id(&self) -> u64 {
        self.list.get(self.current).map_or(0, |disc| disc.id)
    }

    /// Where the disc with this identity is. The chosen one comes first: two may be the same.
    pub fn find(&self, id: u64) -> Option<usize> {
        if self.id() == id {
            return Some(self.current);
        }
        self.list.iter().position(|disc| disc.id == id)
    }

    pub fn label(&self, index: usize) -> Option<String> {
        self.list.get(index).map(|disc| disc.label.clone())
    }
}
