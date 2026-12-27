//! The files of WiiConnect24 as they are on a console that never sent or got a message. After
//! WiiBrew, "/shared2/wc24" and the pages of its files. Without them Mario Kart Wii takes the
//! console's memory for damaged. The versions in the files' second words, and the list of
//! friends' keys, are what that game asks for.

use super::nand::{Nand, Rights};

const FOLDER: &str = "/shared2/wc24";
/// How many friends and how many things to fetch there is room for.
const FRIENDS: usize = 100;
const TASKS: usize = 120;
const TASK_BYTES: usize = 0x200;
/// An entry that is not used.
const NO_TASK: u8 = 0xFF;

fn put(file: &mut [u8], at: usize, value: u32) {
    file[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

/// Who the console is. It has no number yet and nowhere to send anything.
fn configuration() -> Vec<u8> {
    let mut file = vec![0; 0x400];
    file[..4].copy_from_slice(b"WcCf");
    put(&mut file, 4, 8);
    // The number is not registered.
    put(&mut file, 0x14, 1);
    let words = file.as_chunks::<4>().0.iter();
    let sum = words.fold(0u32, |sum, word| {
        sum.wrapping_add(u32::from_be_bytes(*word))
    });
    put(&mut file, 0x3FC, sum);
    file
}

fn friends() -> Vec<u8> {
    let mut file = vec![0; 0x360 + FRIENDS * 0x140];
    file[..4].copy_from_slice(b"WcFl");
    put(&mut file, 4, 2);
    put(&mut file, 8, FRIENDS as u32);
    file
}

/// Another list of them, of which only the beginning is ever looked at without friends.
fn friends_keys() -> Vec<u8> {
    let mut file = vec![0; 0x800];
    file[..4].copy_from_slice(b"WcFs");
    put(&mut file, 4, 2);
    file
}

fn tasks() -> Vec<u8> {
    let mut file = vec![0; 0x800 + TASKS * TASK_BYTES];
    file[..4].copy_from_slice(b"WcDl");
    put(&mut file, 4, 1);
    // Parts of a task, tasks of the console itself, and all of them.
    put(&mut file, 0x10, 32 << 16 | 8);
    put(&mut file, 0x14, (TASKS as u32) << 16);
    for (i, task) in file[0x800..].chunks_mut(TASK_BYTES).enumerate() {
        put(task, 0, (i as u32) << 16 | u32::from(NO_TASK) << 8);
    }
    file
}

/// The list of letters in a box.
fn letters(bytes: usize) -> Vec<u8> {
    let mut file = vec![0; bytes];
    file[..4].copy_from_slice(b"WcTf");
    put(&mut file, 4, 4);
    file
}

/// An empty box: a disk of its own ("VFF"), much smaller than on a console, since nothing ever
/// comes into it. Games look whether it is there.
fn empty_box() -> Vec<u8> {
    const BYTES: usize = 0x1_0000;
    /// Of one of the two lists of clusters: twelve bits for each 512 bytes, in whole clusters.
    const LIST: usize = 0x200;
    let mut file = vec![0; BYTES];
    file[..8].copy_from_slice(b"VFF \xFE\xFF\x01\x00");
    put(&mut file, 8, BYTES as u32);
    put(&mut file, 0xC, 0x20 << 16);
    for list in 0..2 {
        // As on every disk of this kind, the first two are never free.
        file[0x20 + list * LIST..][..3].copy_from_slice(&[0xF0, 0xFF, 0xFF]);
    }
    file
}

pub fn fill(nand: &mut Nand) {
    let files = [
        ("nwc24msg.cfg", configuration()),
        ("nwc24msg.cbk", configuration()),
        ("nwc24fl.bin", friends()),
        ("nwc24fls.bin", friends_keys()),
        ("nwc24dl.bin", tasks()),
        ("misc.bin", vec![0; 0x400]),
        ("mbox/wc24recv.ctl", letters(0x8000)),
        ("mbox/wc24send.ctl", letters(0x4000)),
        ("mbox/wc24recv.mbx", empty_box()),
        ("mbox/wc24send.mbx", empty_box()),
    ];
    for (name, data) in files {
        let done = nand.put(&format!("{FOLDER}/{name}"), Rights::ALL, &data);
        debug_assert!(done.is_ok());
    }
}
