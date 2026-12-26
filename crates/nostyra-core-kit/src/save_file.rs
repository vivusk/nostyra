//! A machine's memory that is kept in a file of its own. libretro knows only one battery
//! memory per game; a second one is the core's business.

use std::path::PathBuf;

/// Frames between two looks at the memory.
const INTERVAL: u32 = 60;

pub struct SaveFile {
    /// `None`: there is nowhere to write to, or the file there must stay as it is.
    path: Option<PathBuf>,
    /// What the file holds, or would hold.
    written: Vec<u8>,
    /// What the memory held at the last look.
    seen: Vec<u8>,
    frames: u32,
}

impl SaveFile {
    /// Reads the file into the memory, if there is one. The text is a problem to show.
    pub fn open(path: Option<PathBuf>, memory: &mut [u8]) -> (Self, Option<String>) {
        let content = path.as_ref().map(std::fs::read);
        let is_missing = |error: &std::io::Error| error.kind() == std::io::ErrorKind::NotFound;
        let mut problem = None;
        let path = match content {
            Some(Ok(content)) if content.len() == memory.len() => {
                memory.copy_from_slice(&content);
                path
            }
            None => None,
            Some(Err(error)) if is_missing(&error) => path,
            // Never write over something that was not understood.
            Some(_) => {
                let name = path.as_ref().and_then(|path| path.file_name());
                let name = name.unwrap_or_default().to_string_lossy();
                problem = Some(format!(
                    "{name} cannot be read. It stays as it is; nothing new is saved there."
                ));
                None
            }
        };
        let file = Self {
            path,
            written: memory.to_vec(),
            seen: memory.to_vec(),
            frames: 0,
        };
        (file, problem)
    }

    /// Whether the memory comes from the file and goes there.
    pub fn is_used(&self) -> bool {
        self.path.is_some()
    }

    /// Writes changes once the memory has settled.
    pub fn frame_passed(&mut self, memory: &[u8]) {
        self.frames += 1;
        if self.frames < INTERVAL {
            return;
        }
        self.frames = 0;
        if self.seen == memory {
            self.write(memory);
        } else {
            self.seen.copy_from_slice(memory);
        }
    }

    pub fn write(&mut self, memory: &[u8]) {
        let Some(path) = self.path.as_ref().filter(|_| self.written != memory) else {
            return;
        };
        // In two steps, so that there is a whole file at any time.
        let mut new = path.clone().into_os_string();
        new.push(".tmp");
        let done = std::fs::write(&new, memory).and_then(|()| std::fs::rename(&new, path));
        if done.is_ok() {
            self.written.copy_from_slice(memory);
        }
    }
}
