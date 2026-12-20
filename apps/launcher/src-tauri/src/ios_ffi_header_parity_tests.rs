use crate::ios_ffi_export_names::IOS_FFI_EXPORTS;
#[test]
fn ios_header_matches_exports() {
    let header = include_str!(
        "../../../../crates/ios-native-bridge/ios/Sources/NostyraFFI/include/nostyra_game.h"
    );
    let mut debug = false;
    let mut declarations = vec![];
    for line in header.lines().map(str::trim) {
        match line {
            "#if DEBUG" => debug = true,
            "#endif" => debug = false,
            _ => {
                if let Some((prefix, _)) = line.split_once('(') {
                    let name = prefix
                        .split_whitespace()
                        .last()
                        .unwrap()
                        .trim_start_matches('*');
                    assert!(name.starts_with("nostyra_"));
                    declarations.push((name, debug));
                }
            }
        }
    }
    let mut expected = IOS_FFI_EXPORTS.to_vec();
    expected.sort_unstable();
    declarations.sort_unstable();
    assert_eq!(declarations, expected);
}
