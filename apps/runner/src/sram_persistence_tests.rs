//! How a save file of any length goes into the core's buffer.

use super::{copy_saved_into, part_in_file, SaveFileLength};

#[test]
fn saved_file_shorter_equal_or_longer_than_the_buffer() {
    // mGBA GBA: 32 KiB .srm into the 128 KiB buffer reported before detection.
    let mut region = vec![0xFF; 8];
    assert!(!copy_saved_into(&mut region, &[1, 2, 3]));
    assert_eq!(region, [1, 2, 3, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    let mut region = vec![0; 3];
    assert!(!copy_saved_into(&mut region, &[4, 5, 6]));
    assert_eq!(region, [4, 5, 6]);
    // Longer (e.g. another core's file): prefix loaded, backup needed.
    let mut region = vec![0; 2];
    assert!(copy_saved_into(&mut region, &[7, 8, 9]));
    assert_eq!(region, [7, 8]);
}

#[test]
fn an_unsettled_memory_ends_where_the_file_does() {
    let settled = |len| SaveFileLength {
        file: Some(len),
        unsettled: Some(4),
        ..SaveFileLength::default()
    };
    let region = [1, 0xFF, 0xFF, 0xFF];
    assert_eq!(part_in_file(&region, settled(2)), &region[..2]);
    assert_eq!(part_in_file(&[1, 2, 3, 4], settled(2)), [1, 2, 3, 4]);
    assert_eq!(part_in_file(&region, settled(8)), region, "file is longer");
    assert_eq!(part_in_file(&region, SaveFileLength::default()), region);
    // The core knows the chip now: it is larger than the file, which was written too early.
    assert_eq!(part_in_file(&region[..3], settled(2)), &region[..3]);
}
