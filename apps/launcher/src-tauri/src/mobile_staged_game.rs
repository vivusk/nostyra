//! A game of a picked folder under paths that a core can open: copies in a folder of the app,
//! or links to the open files, with the tracks of a sheet under the names it has for them.
use crate::mobile_library_scan_core::Document;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    path::{Path, PathBuf},
};
use system_catalog::{Media, SystemSpec, ANDROID_SYSTEMS};

const TOO_LARGE: &str = "The disc is too large.";
const SHEET_LIMIT: u64 = 64 * 1024;
/// For patches, and for games of the systems with small ones.
pub const ROM_LIMIT: u64 = 32 * 1024 * 1024;
/// The native code of Android copies no larger file. Discs of the Wii and the PlayStation 2 can
/// be: they have to be opened where they are. A copy on iOS takes no space.
const LARGEST_COPY: u64 = if cfg!(target_os = "ios") {
    u64::MAX
} else {
    4 * 1024 * 1024 * 1024
};

/// Files that phones list as a game. Not playlists, and no CDI, WIA, WBFS and ELF files: only
/// the desktop has a core that reads them.
pub fn accepts_extension(system: &SystemSpec, ext: &str) -> bool {
    let left_out = ["m3u", "cdi", "wia", "wbfs", "elf"]
        .iter()
        .any(|e| ext.eq_ignore_ascii_case(e));
    system.has_extension(ext) && !(system.media == Media::Disc && left_out)
}

pub fn is_sheet(ext: &str) -> bool {
    ["cue", "gdi"]
        .iter()
        .any(|sheet| ext.eq_ignore_ascii_case(sheet))
}

/// Whether only discs have this extension. They are large, and a scan needs little of them.
pub fn is_disc_only(ext: &str) -> bool {
    let mut systems = ANDROID_SYSTEMS
        .iter()
        .filter(|system| accepts_extension(system, ext))
        .peekable();
    systems.peek().is_some() && systems.all(|system| system.media == Media::Disc)
}

/// The same for a file of `size` bytes.
pub fn holds_only_discs(ext: &str, size: u64) -> bool {
    let mut systems = ANDROID_SYSTEMS
        .iter()
        .filter(|system| accepts_extension(system, ext) && system.accepts_size(size))
        .peekable();
    systems.peek().is_some() && systems.all(|system| system.media == Media::Disc)
}

pub fn limit_for(ext: &str) -> u64 {
    if is_sheet(ext) {
        return SHEET_LIMIT;
    }
    game_limit(ext)
}

/// The largest game of the systems with this extension.
fn game_limit(ext: &str) -> u64 {
    // Those of iOS are among them.
    let systems = ANDROID_SYSTEMS.iter();
    let sizes = systems
        .filter(|system| accepts_extension(system, ext))
        .map(|system| system.max_bytes);
    sizes.fold(ROM_LIMIT, u64::max)
}

/// Where the files of a game come from.
pub trait GameFiles {
    /// A copy of the file in a folder of the app, to be moved from there.
    fn copy(&self, uri: &str, limit: u64) -> Result<PathBuf, String>;

    /// The file itself, if it lies on this device and can be read at any place in it, and an
    /// unused path in the folder of the copies. Called on unix only.
    #[cfg_attr(not(unix), allow(dead_code))]
    fn open(&self, _uri: &str) -> Option<(File, PathBuf)> {
        None
    }
}

impl<F: Fn(&str, u64) -> Result<PathBuf, String>> GameFiles for F {
    fn copy(&self, uri: &str, limit: u64) -> Result<PathBuf, String> {
        self(uri, limit)
    }
}

pub struct StagedGame {
    root: PathBuf,
    /// The files that `root` has links to.
    open: Vec<File>,
    pub rom: PathBuf,
    pub members: HashSet<String>,
}

/// A copy of the file, or a link to it, which is then added to `open`.
fn stage(
    files: &impl GameFiles,
    uri: &str,
    limit: u64,
    open: Option<&mut Vec<File>>,
) -> Result<PathBuf, String> {
    #[cfg(unix)]
    if let Some((open, (file, path))) = open.and_then(|open| Some((open, files.open(uri)?))) {
        let text = |error: std::io::Error| error.to_string();
        if file.metadata().map_err(text)?.len() > limit {
            return Err(TOO_LARGE.into());
        }
        content_file_source::link_to_descriptor(&file, &path).map_err(text)?;
        open.push(file);
        return Ok(path);
    }
    let _ = open; // elsewhere there are no such links
    files.copy(uri, limit.min(LARGEST_COPY))
}

impl StagedGame {
    /// `in_place`: large files that can be opened are not copied. Only code that reads
    /// through `content_file_source` finds such files: ours.
    pub fn new(
        uri: &str,
        ext: &str,
        in_place: bool,
        siblings: &HashMap<&str, &Document>,
        files: &impl GameFiles,
    ) -> Result<Self, String> {
        let ext = ext.to_ascii_lowercase();
        let mut open = Vec::new();
        let may_open = in_place && !is_sheet(&ext);
        let temporary = stage(files, uri, limit_for(&ext), may_open.then_some(&mut open))?;
        let root = temporary.with_extension("play");
        if let Err(error) = fs::create_dir(&root) {
            let _ = fs::remove_file(&temporary);
            return Err(error.to_string());
        }
        let mut content = Self {
            rom: root.join(format!("content.{ext}")),
            root,
            open,
            members: HashSet::new(),
        };
        move_file(&temporary, &content.rom)?;
        if is_sheet(&ext) {
            content.stage_tracks(&ext, in_place, siblings, files)?;
        }
        Ok(content)
    }

    fn stage_tracks(
        &mut self,
        ext: &str,
        in_place: bool,
        siblings: &HashMap<&str, &Document>,
        files: &impl GameFiles,
    ) -> Result<(), String> {
        let bytes = fs::read(&self.rom).map_err(|error| error.to_string())?;
        let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes));
        if ext == "gdi" {
            let sheet = disc_image::GdiSheet::parse(&text).map_err(|error| error.to_string())?;
            let names = sheet.tracks.iter().map(|track| track.file.as_str());
            return self.stage_named(names, ext, in_place, siblings, files);
        }
        let sheet = disc_image::CueSheet::parse(&text);
        sheet
            .first_data_track(&self.rom)
            .map_err(|error| error.to_string())?;
        let names = sheet.files.iter().map(|file| file.name.as_str());
        self.stage_named(names, ext, in_place, siblings, files)?;
        // PCSX ReARMed's CUE reader expects uppercase directives with space separators.
        let mut names = sheet.files.iter();
        let mut normalized = String::new();
        for line in text.lines().map(str::trim) {
            let (keyword, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let keyword = keyword.to_ascii_uppercase();
            match keyword.as_str() {
                "FILE" => {
                    if let Some(file) = names.next() {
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

    /// Brings the tracks beside the sheet. `ext`: the sheet's.
    fn stage_named<'a>(
        &mut self,
        names: impl Iterator<Item = &'a str>,
        ext: &str,
        in_place: bool,
        siblings: &HashMap<&str, &Document>,
        files: &impl GameFiles,
    ) -> Result<(), String> {
        // The names are the sheet's: they must not lead out of the folder.
        let (track_exts, message): (&[&str], _) = if ext == "gdi" {
            let message = "Use GDI sheets with BIN, RAW or ISO tracks in the same folder.";
            (&["bin", "raw", "iso"], message)
        } else {
            let message = "Use CUE sheets with BIN tracks in the same folder.";
            (&["bin"], message)
        };
        let mut remaining = game_limit(ext);
        let mut paths = HashSet::new();
        for name in names {
            let track_ext = Path::new(name).extension().and_then(|ext| ext.to_str());
            let is_track = track_ext.is_some_and(|ext| {
                let mut known = track_exts.iter();
                known.any(|known| known.eq_ignore_ascii_case(ext))
            });
            if !is_track || name.len() > 230 || name.contains(['/', '\\', ':', '"', '\0']) {
                return Err(message.into());
            }
            if !paths.insert(name) {
                continue;
            }
            let entry = siblings
                .get(name)
                .ok_or_else(|| format!("Missing disc track: {name}"))?;
            if entry.size.is_some_and(|size| size > remaining) {
                return Err(TOO_LARGE.into());
            }
            let may_open = in_place.then_some(&mut self.open);
            let temporary = stage(files, &entry.uri, remaining, may_open)?;
            let path = self.root.join(name);
            move_file(&temporary, &path)?;
            let size = content_file_source::len(&path).map_err(|error| error.to_string())?;
            remaining = remaining.checked_sub(size).ok_or(TOO_LARGE)?;
            self.members.insert(entry.uri.clone());
        }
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
    use system_catalog::{GC, NDS, NINTENDO_64, PS2, WII};

    #[test]
    fn mobile_copies_a_game_as_large_as_its_system_allows() {
        for (ext, limit) in [
            ("sfc", ROM_LIMIT),
            ("GBA", ROM_LIMIT),
            ("cue", SHEET_LIMIT),
            ("GDI", SHEET_LIMIT),
            ("chd", PS2.max_bytes),
            ("ISO", PS2.max_bytes),
            ("zso", PS2.max_bytes),
            ("bin", PS2.max_bytes),
            ("NDS", NDS.max_bytes),
            ("dsi", NDS.max_bytes),
            ("rvz", WII.max_bytes),
            ("gcm", GC.max_bytes),
            ("z64", NINTENDO_64.max_bytes),
            ("v64", NINTENDO_64.max_bytes),
        ] {
            assert_eq!(limit_for(ext), limit, "{ext}");
        }
        let discs = [
            "gdi", "cue", "chd", "iso", "cso", "zso", "pbp", "rvz", "gcm", "ciso", "gcz", "dol",
        ];
        assert!(discs.iter().all(|ext| is_disc_only(ext)));
        // Mega Drive games are .bin files as well; the others are not on phones.
        assert!(["bin", "sfc", "m3u", "cdi", "wia", "wbfs", "elf", "raw"]
            .iter()
            .all(|ext| !is_disc_only(ext)));
    }

    #[test]
    fn mobile_a_large_bin_file_is_a_disc() {
        assert!(holds_only_discs("bin", PS2.max_bytes));
        assert!(!holds_only_discs("bin", 1024 * 1024), "a cartridge");
        assert!(!holds_only_discs("bin", PS2.max_bytes + 1));
    }

    /// Files by name, which only descriptors lead to after `open`.
    struct Folder(PathBuf);

    impl GameFiles for Folder {
        fn copy(&self, uri: &str, limit: u64) -> Result<PathBuf, String> {
            let copy = self.0.join(format!("copy-{uri}"));
            let size = fs::copy(self.0.join(uri), &copy).map_err(|error| error.to_string())?;
            (size <= limit)
                .then_some(copy)
                .ok_or("ROM is too large".into())
        }

        fn open(&self, uri: &str) -> Option<(File, PathBuf)> {
            let file = File::open(self.0.join(uri)).ok()?;
            fs::remove_file(self.0.join(uri)).unwrap();
            Some((file, self.0.join(format!("open-{uri}"))))
        }
    }

    #[cfg(unix)]
    fn documents(names: &[&str]) -> Vec<Document> {
        let document = |name: &&str| Document {
            uri: (*name).into(),
            name: (*name).into(),
            size: None,
            parent: None,
        };
        names.iter().map(document).collect()
    }

    #[cfg(unix)]
    #[test]
    fn mobile_gdi_tracks_are_read_in_place_or_copied() {
        const TRACKS: [&str; 3] = ["track01.bin", "track02.raw", "track03.bin"];
        for in_place in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let sheet = "3\n1 0 4 2352 track01.bin 0\n2 600 0 2352 track02.raw 0\n\
                         3 45000 4 2352 track03.bin 0\n";
            fs::write(root.path().join("game.gdi"), sheet).unwrap();
            for name in TRACKS {
                fs::write(root.path().join(name), name).unwrap();
            }
            let tracks = documents(&TRACKS);
            let siblings = tracks.iter().map(|doc| (doc.name.as_str(), doc)).collect();
            let folder = Folder(root.path().into());
            let game = StagedGame::new("game.gdi", "GDI", in_place, &siblings, &folder).unwrap();
            assert_eq!(game.members.len(), 3);
            assert_eq!(game.open.len(), if in_place { 3 } else { 0 });
            for name in TRACKS {
                let track = game.rom.with_file_name(name);
                assert_eq!(content_file_source::read_to_string(&track).unwrap(), name);
                assert_eq!(track.is_symlink(), in_place, "{name}");
            }
            let folder = game.root.clone();
            drop(game);
            assert!(!folder.exists());
        }
    }

    #[test]
    fn mobile_gdi_with_other_tracks_is_refused() {
        let cases = [
            ("../track01.bin", "Use GDI sheets with"),
            ("track01.sfc", "Use GDI sheets with"),
            ("track01.bin", "Missing disc track: track01.bin"),
        ];
        for (track, message) in cases {
            let root = tempfile::tempdir().unwrap();
            let sheet = format!("1\n1 45000 4 2352 {track} 0\n");
            fs::write(root.path().join("game.gdi"), sheet).unwrap();
            let folder = Folder(root.path().into());
            let game = StagedGame::new("game.gdi", "gdi", true, &HashMap::new(), &folder);
            let error = game.err().unwrap();
            assert!(error.starts_with(message), "{error}");
        }
    }
}
