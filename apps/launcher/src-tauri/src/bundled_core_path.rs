//! Finds the library of a core that ships with the app (`CoreSource::Bundled`): beside
//! the launcher exe (portable folder; the shared cargo `target/` dir in dev) or in the
//! macOS bundle's `Contents/Frameworks`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use system_catalog::CoreSpec;

/// Env var naming one more folder, searched first (debugging, tests).
pub const BUNDLED_CORES_ENV: &str = "NOSTYRA_BUNDLED_CORES";

/// The library of bundled core `spec`, or `None` when this copy of the app has none.
pub fn bundled_core_path(spec: &CoreSpec) -> Option<PathBuf> {
    bundled_core_in(&bundled_core_dirs(), spec)
}

/// Folders searched for bundled cores, in order.
pub fn bundled_core_dirs() -> Vec<PathBuf> {
    let exe = std::env::current_exe().ok();
    search_dirs(
        std::env::var_os(BUNDLED_CORES_ENV),
        exe.as_deref().and_then(Path::parent),
    )
}

/// [`bundled_core_path`] in given folders.
pub fn bundled_core_in(dirs: &[PathBuf], spec: &CoreSpec) -> Option<PathBuf> {
    library_in(dirs, spec.library_stem, std::env::consts::DLL_EXTENSION)
}

fn search_dirs(env_dir: Option<OsString>, exe_dir: Option<&Path>) -> Vec<PathBuf> {
    let env_dir = env_dir.filter(|dir| !dir.is_empty()).map(PathBuf::from);
    let frameworks = exe_dir
        .and_then(Path::parent)
        .map(|contents| contents.join("Frameworks"));
    env_dir
        .into_iter()
        .chain(exe_dir.map(Path::to_path_buf))
        .chain(frameworks)
        .collect()
}

/// `lib<stem>.<ext>` (cargo's name on Unix) before `<stem>.<ext>`, folder by folder.
fn library_in(dirs: &[PathBuf], stem: &str, ext: &str) -> Option<PathBuf> {
    dirs.iter()
        .flat_map(|dir| {
            [
                dir.join(format!("lib{stem}.{ext}")),
                dir.join(format!("{stem}.{ext}")),
            ]
        })
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("nostyra-bundled-core-")
            .tempdir()
            .unwrap()
    }

    #[test]
    fn finds_both_library_names_in_folder_order() {
        let (first, second) = (scratch(), scratch());
        let dirs = [first.path().to_path_buf(), second.path().to_path_buf()];
        assert_eq!(library_in(&dirs, "x", "dylib"), None);
        let windows = second.path().join("x.dll");
        std::fs::write(&windows, b"stub").unwrap();
        assert_eq!(library_in(&dirs, "x", "dll"), Some(windows));
        assert_eq!(library_in(&dirs, "x", "dylib"), None);
        let plain = second.path().join("x.dylib");
        std::fs::write(&plain, b"stub").unwrap();
        assert_eq!(library_in(&dirs, "x", "dylib"), Some(plain));
        let unix = second.path().join("libx.dylib");
        std::fs::write(&unix, b"stub").unwrap();
        assert_eq!(library_in(&dirs, "x", "dylib"), Some(unix));
        let earlier = first.path().join("x.dylib");
        std::fs::write(&earlier, b"stub").unwrap();
        assert_eq!(library_in(&dirs, "x", "dylib"), Some(earlier));
        // A folder of that name is no library.
        std::fs::create_dir(first.path().join("liby.so")).unwrap();
        assert_eq!(library_in(&dirs, "y", "so"), None);
    }

    #[test]
    fn searches_the_env_folder_then_the_exe_folder_then_the_bundle() {
        let exe_dir = Path::new("Nostyra.app").join("Contents").join("MacOS");
        let frameworks = Path::new("Nostyra.app").join("Contents").join("Frameworks");
        assert_eq!(
            search_dirs(Some("mine".into()), Some(&exe_dir)),
            [PathBuf::from("mine"), exe_dir.clone(), frameworks.clone()]
        );
        assert_eq!(
            search_dirs(Some(OsString::new()), Some(&exe_dir)),
            [exe_dir, frameworks]
        );
        assert!(search_dirs(None, None).is_empty());
    }
}
