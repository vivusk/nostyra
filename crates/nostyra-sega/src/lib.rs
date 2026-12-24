//! Nostyra's own core for Sega's cartridge consoles.
#![deny(unsafe_code)]

mod cartridge8;
mod console8;
mod dc_filter;
mod fm_waves;
pub mod libretro_core;
mod m68k;
mod megadrive;
mod pads;
mod paint;
mod psg;
#[cfg(test)]
mod random_tests;
#[cfg(test)]
mod state_tests;
mod step_buffer;
mod svp;
mod system;
mod vdp;
mod video8;
mod ym2413;
mod ym2612;
mod z80;

#[cfg(test)]
thread_local! {
    static NO_SKIPPING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the processors may do waiting loops at once. Only tests say no, to compare.
#[inline(always)]
fn skipping() -> bool {
    #[cfg(test)]
    return !NO_SKIPPING.get();
    #[cfg(not(test))]
    true
}
