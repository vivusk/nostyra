//! `cargo run --release -p nostyra-nds --example bench -- <rom> [warm-up] [frames]`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    nostyra_core_kit::bench::run::<nostyra_nds_libretro::console::Console>()
}
