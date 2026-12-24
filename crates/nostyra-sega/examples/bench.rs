//! Core throughput without a window: `bench <rom> [warm-up frames] [measured frames]`.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    nostyra_core_kit::bench::run::<nostyra_sega_libretro::libretro_core::Console>()
}
