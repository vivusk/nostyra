//! Which sectors of a `.gdi` lie where, for [`crate::cd_image`].

use std::path::Path;

use content_file_source::stream_len;

use crate::cd_image::{Area, CdImage, CdTrack, Layout, Place, Sources, FIRST_FRAME, RAW_BYTES};
use crate::cd_image_layouts::{to_u32, track_number};
use crate::disc_sector_reader::{open_track_file, SECTOR_DATA_BYTES};
use crate::{DiscError, GdiSheet};

/// Every track names its place. What lies between two tracks is not in the image.
pub(crate) fn gdi_image(path: &Path) -> Result<CdImage, DiscError> {
    let sheet = GdiSheet::read(path)?;
    let (mut tracks, mut areas, mut sources) = (Vec::new(), Vec::new(), Sources::default());
    for (track, file_path) in sheet.tracks.iter().zip(sheet.referenced_paths(path)) {
        let layout = match track.sector_size as usize {
            RAW_BYTES => Layout::Raw,
            SECTOR_DATA_BYTES => Layout::UserData(1),
            _ => return Err(DiscError::Format("GDI sector size not supported")),
        };
        let offset = u64::try_from(track.offset)
            .map_err(|_| DiscError::Format("GDI offset out of range"))?;
        let mut file = open_track_file(&file_path)?;
        let length = stream_len(file.as_mut())?;
        sources.files.push(file);
        let start = track
            .lba
            .checked_add(FIRST_FRAME)
            .ok_or(DiscError::Format("GDI track out of range"))?;
        tracks.push(CdTrack {
            number: track_number(track.number)?,
            is_data: track.data,
            pregap: start,
            start,
        });
        areas.push(Area {
            start,
            count: to_u32(length.saturating_sub(offset) / layout.bytes() as u64)?,
            layout,
            place: Place::File {
                file: sources.files.len() - 1,
                offset,
            },
        });
    }
    CdImage::new(tracks, areas, sources)
}
