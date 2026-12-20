use std::path::Path;

/// Android ships JNI libraries, iOS ships framework executables.
pub fn core_id_from_library_path(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    name.strip_suffix(".so")
        .and_then(|stem| stem.strip_prefix("libnostyra_"))
        .or_else(|| name.strip_suffix("_libretro"))
        .filter(|id| !id.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_mobile_library_names() {
        for name in [
            "lib/libnostyra_test.so",
            "test_libretro.framework/test_libretro",
        ] {
            assert_eq!(core_id_from_library_path(Path::new(name)), Some("test"));
        }
        for name in [
            "libtest.so",
            "_libretro",
            "libnostyra_.so",
            "test_libretro.dylib",
        ] {
            assert_eq!(core_id_from_library_path(Path::new(name)), None);
        }
    }
}
