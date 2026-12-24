//! Sound chips in cartridges.

use nostyra_core_kit::StateCodec;

use crate::synth::Synth;

#[derive(Default)]
pub enum Expansion {
    #[default]
    None,
}

impl Expansion {
    #[inline(always)]
    pub fn run(&mut self, _clock: i32, _end: i32, _synth: &mut Synth) {}

    #[inline(always)]
    pub fn is_some(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn read(&mut self, _address: u16) -> Option<u8> {
        None
    }

    pub fn write(&mut self, _address: u16, _value: u8) {}

    pub fn sync(&mut self, _codec: &mut StateCodec<'_>) {}
}
