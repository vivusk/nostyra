#![allow(clippy::unwrap_used)] // test code: panics are the failure signal

use super::*;

const CHUNK: usize = SECTOR_BYTES as usize;
const DATA: usize = SECTOR_DATA_BYTES as usize;
/// The partition's sectors on the disc: one, then two.
const PARTITION: u32 = 4;

fn put(file: &mut [u8], at: usize, words: &[u32]) {
    for (i, word) in words.iter().enumerate() {
        file[at + i * 4..][..4].copy_from_slice(&word.to_be_bytes());
    }
}

fn data(sector: usize) -> Vec<u8> {
    (0..DATA).map(|i| (i / 3 + sector * 50) as u8).collect()
}

/// An image without compression: a sector of the disc, and a partition of three sectors,
/// of which the last is all zeros. The second has a checksum of its own.
fn image() -> Vec<u8> {
    const TABLES: usize = 0x400;
    let mut file = vec![0; TABLES + 0x400];
    file[..4].copy_from_slice(b"RVZ\x01");
    put(&mut file, 0x28, &[8 * CHUNK as u32]);
    let mut groups = Vec::new();
    let sector: Vec<u8> = (0..CHUNK).map(|i| (i / 5) as u8).collect();
    let lists = [vec![], vec![0; 4], {
        let mut list = vec![0, 1];
        list.resize(2 + CHECKSUM_BYTES, 0xEE);
        list
    }];
    for (list, data) in lists.into_iter().zip([sector, data(0), data(1)]) {
        groups.extend([(file.len() / 4) as u32, (list.len() + data.len()) as u32, 0]);
        file.extend(list);
        file.extend(data);
        assert_eq!(file.len() % 4, 0);
    }
    groups.extend([0; 3]);
    let disc = HEAD_BYTES;
    put(&mut file, disc, &[2, NOT_COMPRESSED, 0, CHUNK as u32]);
    file[disc + 0x10..][..6].copy_from_slice(b"RTESTN");
    let entry = PARTITION_ENTRY_BYTES as u32;
    let tables = TABLES as u32;
    put(&mut file, disc + 0x90, &[1, entry, 0, tables]);
    put(&mut file, disc + 0xB4, &[1, 0, tables + 0x100, 24]);
    put(&mut file, disc + 0xC4, &[4, 0, tables + 0x200, 48]);
    let areas = [PARTITION, 1, 1, 1, PARTITION + 1, 2, 2, 2];
    put(&mut file, TABLES + 16, &areas);
    let raw = [0, 0x80, 0, CHUNK as u32 - 0x80, 0, 1];
    put(&mut file, TABLES + 0x100, &raw);
    put(&mut file, TABLES + 0x200, &groups);
    file
}

fn open(file: &[u8]) -> Result<RvzReader, DiscError> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("disc.rvz");
    std::fs::write(&path, file).unwrap();
    RvzReader::open(&path)
}

#[test]
fn a_partition_is_read_without_its_checksums() {
    let mut disc = open(&image()).unwrap();
    let mut start = [0; 0x84];
    disc.read(0, &mut start).unwrap();
    assert_eq!(&start[..6], b"RTESTN");
    assert_eq!(start[0x80..], [25, 25, 26, 26]);
    let place = u64::from(PARTITION) * SECTOR_BYTES;
    assert_eq!(disc.partition_at(place), Some(0));
    assert_eq!(disc.partition_at(place + SECTOR_BYTES), None);
    let mut read = vec![1; DATA * 3];
    disc.read_partition(0, 0x10, &mut read).unwrap();
    let wanted = [data(0), data(1), vec![0; DATA + 0x10]].concat();
    assert!(read == wanted[0x10..]);
    // On the disc itself the place is empty.
    disc.read(place, &mut start).unwrap();
    assert_eq!(start, [0; 0x84]);
    assert!(disc.read_partition(1, 0, &mut start).is_err());
}

#[test]
fn damaged_images_are_errors() {
    let good = image();
    let entries = HEAD_BYTES + 0x90;
    for (at, value) in [(entries, 1000), (entries + 4, 47), (entries + 12, 1 << 30)] {
        let mut bad = good.clone();
        put(&mut bad, at, &[value]);
        assert!(open(&bad).is_err(), "{at:X}");
    }
    // A list longer than its chunk.
    let mut bad = good;
    let list = 0x800 + CHUNK;
    bad[list..list + 2].fill(0xFF);
    let mut disc = open(&bad).unwrap();
    assert!(disc.read_partition(0, 0, &mut [0; 4]).is_err());
}
