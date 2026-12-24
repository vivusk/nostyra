//! `cargo run --release -p nostyra-psx --example bench -- <program or disc> [warm-up] [frames]`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    nostyra_core_kit::bench::run::<nostyra_psx_libretro::console::Console>()
}
