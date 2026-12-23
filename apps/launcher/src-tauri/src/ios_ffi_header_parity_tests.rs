use crate::ios_ffi_export_names::IOS_FFI_EXPORTS;
use std::collections::BTreeMap;

const HEADER: &str = include_str!(
    "../../../../crates/ios-native-bridge/ios/Sources/NostyraFFI/include/nostyra_game.h"
);

#[derive(Debug, PartialEq, Eq)]
struct Signature {
    args: Vec<String>,
    result: String,
}

#[test]
fn ios_header_matches_exports() {
    let mut debug = false;
    let mut declarations = BTreeMap::new();
    for line in HEADER.lines().map(str::trim) {
        match line {
            "#if DEBUG" => debug = true,
            "#endif" => debug = false,
            _ => {
                let Some((prefix, args)) = line.split_once('(') else {
                    continue;
                };
                let (result, name) = c_type_and_name(prefix);
                assert!(name.starts_with("nostyra_"));
                let args = args.strip_suffix(");").unwrap().trim();
                let args = if args.is_empty() || args == "void" {
                    vec![]
                } else {
                    args.split(',')
                        .map(|arg| normalize(c_type_and_name(arg).0))
                        .collect()
                };
                let signature = Signature {
                    args,
                    result: normalize(result),
                };
                assert!(declarations.insert(name, (debug, signature)).is_none());
            }
        }
    }
    let expected: BTreeMap<_, _> = IOS_FFI_EXPORTS.iter().copied().collect();
    let declared: BTreeMap<_, _> = declarations
        .iter()
        .map(|(&name, &(debug, _))| (name, debug))
        .collect();
    assert_eq!(declared, expected);

    let macro_sources = [
        include_str!("ios_game_session_ffi.rs"),
        include_str!("ios_game_session_ffi/pad.rs"),
        include_str!("ios_game_session_ffi/rewind.rs"),
        include_str!("ios_game_session_ffi/state.rs"),
    ];
    let direct_source = include_str!("ios_achievement_test_ffi.rs");
    let exports = macro_sources
        .iter()
        .flat_map(|source| source.split("export!(").skip(1).map(|item| (item, ',')))
        .chain(
            direct_source
                .split("extern \"C\" fn ")
                .skip(1)
                .map(|item| (item, '{')),
        );
    let mut implemented = BTreeMap::new();
    for (item, delimiter) in exports {
        let (name, declaration) = item.split_once('(').unwrap();
        let (args, result) = declaration.split_once(')').unwrap();
        let result = result.trim().strip_prefix("->").unwrap();
        let (result, _) = result.split_once(delimiter).unwrap();
        let signature = Signature {
            args: args
                .split(',')
                .filter(|arg| !arg.trim().is_empty())
                .map(|arg| normalize(&c_type(arg.split_once(':').unwrap().1)))
                .collect(),
            result: normalize(&c_type(result)),
        };
        let name = name.trim();
        assert_eq!(signature, declarations[name].1, "signature for {name}");
        implemented.insert(name, declarations[name].0);
    }
    assert_eq!(implemented, expected);
}

fn c_type_and_name(declaration: &str) -> (&str, &str) {
    let declaration = declaration.trim_end();
    let last_delimiter = declaration
        .rfind(|ch: char| ch.is_whitespace() || ch == '*')
        .unwrap();
    let type_end = last_delimiter
        + declaration[last_delimiter..]
            .chars()
            .next()
            .unwrap()
            .len_utf8();
    declaration.split_at(type_end)
}

fn normalize(ty: &str) -> String {
    ty.replace('*', " * ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn c_type(rust: &str) -> String {
    let rust = rust.trim();
    if let Some(base) = rust.strip_prefix("*const ") {
        return format!("const {} *", c_type(base));
    }
    if let Some(base) = rust.strip_prefix("*mut ") {
        return format!("{} *", c_type(base));
    }
    match rust {
        "c_char" => "char",
        "u8" => "uint8_t",
        "i16" => "int16_t",
        "u32" => "uint32_t",
        "i32" => "int32_t",
        "i64" => "int64_t",
        "u64" => "uint64_t",
        "usize" => "size_t",
        "f64" => "double",
        "()" => "void",
        "bool" | "NostyraFrameTiming" => rust,
        _ => panic!("unmapped Rust FFI type {rust}"),
    }
    .to_owned()
}
