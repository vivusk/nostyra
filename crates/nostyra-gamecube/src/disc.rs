//! The disc in the drive.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use content_file_source::ContentFile;
use disc_image::rvz_image::RvzReader;
use disc_image::DiscError;

pub enum Disc {
    Plain(ContentFile),
    Rvz(Box<RvzReader>),
}

impl Disc {
    pub fn open(path: &Path) -> Result<Self, DiscError> {
        let mut file = content_file_source::open(path)?;
        let mut magic = [0u8; 4];
        file.read_exact(&mut magic)?;
        if &magic == b"RVZ\x01" {
            return Ok(Self::Rvz(Box::new(RvzReader::open(path)?)));
        }
        Ok(Self::Plain(file))
    }

    pub fn read(&mut self, at: u64, out: &mut [u8]) -> Result<(), DiscError> {
        match self {
            Self::Rvz(disc) => disc.read(at, out),
            Self::Plain(file) => {
                file.seek(SeekFrom::Start(at))?;
                Ok(file.read_exact(out)?)
            }
        }
    }
}
