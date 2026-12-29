//! `std::fs`, and the questions `Path` answers there.

pub use std::fs::*;
use std::path::Path;

/// A new file is there from its first byte on, so it is written under another name.
pub const NEW_FILES_APPEAR_WHOLE: bool = false;

pub fn is_file(path: &Path) -> bool {
    path.is_file()
}

pub fn is_dir(path: &Path) -> bool {
    path.is_dir()
}

pub fn exists(path: &Path) -> bool {
    path.exists()
}
