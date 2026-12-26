//! App-owned copies of SAF files. Native disc readers need a regular path and
//! CUE sheets need their tracks under the names referenced in the sheet.
use crate::mobile_library_scan_core::Document;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};
use system_catalog::{SystemSpec, ANDROID_SYSTEMS, PSX};

const SHEET_LIMIT: u64 = 64 * 1024;
/// For patches, and for games of the systems with small ones.
pub const ROM_LIMIT: u64 = 32 * 1024 * 1024;

pub fn accepts_extension(system: &SystemSpec, ext: &str) -> bool {
    system.has_extension(ext) && !(system.id == PSX.id && ext.eq_ignore_ascii_case("m3u"))
}

pub fn limit_for(ext: &str) -> u64 {
    if ext.eq_ignore_ascii_case("cue") {
        return SHEET_LIMIT;
    }
    // The systems of iOS are the same ones.
    let systems = ANDROID_SYSTEMS.iter();
    let sizes = systems
        .filter(|system| accepts_extension(system, ext))
        .map(|system| system.max_bytes);
    sizes.fold(ROM_LIMIT, u64::max)
}

pub struct StagedGame {
    root: PathBuf,
    pub rom: PathBuf,
    pub members: HashSet<String>,
}

impl StagedGame {
    pub fn new(
        uri: &str,
        ext: &str,
        siblings: &HashMap<&str, &Document>,
        stage: impl Fn(&str, u64) -> Result<PathBuf, String>,
    ) -> Result<Self, String> {
        let ext = ext.to_ascii_lowercase();
        let temporary = stage(uri, limit_for(&ext))?;
        let root = temporary.with_extension("play");
        if let Err(error) = fs::create_dir(&root) {
            let _ = fs::remove_file(&temporary);
            return Err(error.to_string());
        }
        let mut content = Self {
            rom: root.join(format!("content.{ext}")),
            root,
            members: HashSet::new(),
        };
        move_file(&temporary, &content.rom)?;
        if ext == "cue" {
            content.stage_tracks(siblings, &stage)?;
        }
        Ok(content)
    }

    fn stage_tracks(
        &mut self,
        siblings: &HashMap<&str, &Document>,
        stage: &impl Fn(&str, u64) -> Result<PathBuf, String>,
    ) -> Result<(), String> {
        let bytes = fs::read(&self.rom).map_err(|error| error.to_string())?;
        let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes));
        let sheet = disc_image::CueSheet::parse(&text);
        sheet
            .first_data_track(&self.rom)
            .map_err(|error| error.to_string())?;
        let mut remaining = PSX.max_bytes;
        let mut paths = HashSet::new();
        for file in &sheet.files {
            let name = file.name.as_str();
            let is_track = Path::new(name)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"));
            if !is_track || name.len() > 230 || name.contains(['/', '\\', ':', '"', '\0']) {
                return Err("Use CUE sheets with BIN tracks in the same folder.".into());
            }
            if !paths.insert(file.name.clone()) {
                continue;
            }
            let entry = siblings
                .get(name)
                .ok_or_else(|| format!("Missing disc track: {name}"))?;
            if entry.size.is_some_and(|size| size > remaining) {
                return Err("PlayStation disc is too large.".into());
            }
            let temporary = stage(&entry.uri, remaining)?;
            let path = self.root.join(name);
            move_file(&temporary, &path)?;
            remaining = remaining
                .checked_sub(fs::metadata(path).map_err(|error| error.to_string())?.len())
                .ok_or("PlayStation disc is too large.")?;
            self.members.insert(entry.uri.clone());
        }
        // PCSX ReARMed's CUE reader expects uppercase directives with space separators.
        let mut files = sheet.files.iter();
        let mut normalized = String::new();
        for line in text.lines().map(str::trim) {
            let (keyword, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let keyword = keyword.to_ascii_uppercase();
            match keyword.as_str() {
                "FILE" => {
                    if let Some(file) = files.next() {
                        normalized.push_str(&format!("FILE \"{}\" BINARY\n", file.name));
                    }
                }
                "TRACK" | "INDEX" | "PREGAP" | "POSTGAP" => {
                    let args = rest.to_ascii_uppercase();
                    let args: Vec<_> = args.split_ascii_whitespace().collect();
                    if args.iter().map(|arg| arg.len() + 1).sum::<usize>() + keyword.len() >= 254 {
                        return Err("Disc sheet contains a line that is too long.".into());
                    }
                    normalized.push_str(&format!("{keyword} {}\n", args.join(" ")));
                }
                _ => {}
            }
        }
        fs::write(&self.rom, normalized).map_err(|error| error.to_string())?;
        Ok(())
    }
}

impl Drop for StagedGame {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn move_file(temporary: &Path, target: &Path) -> Result<(), String> {
    fs::rename(temporary, target).map_err(|error| {
        let _ = fs::remove_file(temporary);
        error.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use system_catalog::{NDS, NINTENDO_64};

    #[test]
    fn mobile_copies_a_game_as_large_as_its_system_allows() {
        for (ext, limit) in [
            ("sfc", ROM_LIMIT),
            ("GBA", ROM_LIMIT),
            ("cue", SHEET_LIMIT),
            ("bin", PSX.max_bytes),
            ("NDS", NDS.max_bytes),
            ("dsi", NDS.max_bytes),
            ("z64", NINTENDO_64.max_bytes),
            ("v64", NINTENDO_64.max_bytes),
        ] {
            assert_eq!(limit_for(ext), limit, "{ext}");
        }
    }
}
