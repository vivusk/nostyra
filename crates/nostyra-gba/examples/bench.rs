//! `cargo run --release -p nostyra-gba --example bench -- <rom> [warm-up] [frames]`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    nostyra_core_kit::bench::run::<nostyra_gba_libretro::console::Console>()
}
