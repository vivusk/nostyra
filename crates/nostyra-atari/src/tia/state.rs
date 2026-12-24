//! What a save state keeps of TIA.

use nostyra_core_kit::{state_fields, StateCodec, StateItem};

use super::audio::Channel;
use super::line_bits::{LineBits, WIDTH};
use super::motion::Motion;
use super::object::{Object, Place, Shape, IDLE};
use super::{Player, Tia, LATE, LINE};

state_fields!(Channel: control, frequency, volume, divider, state, settled, due);
state_fields!(Place: count, scan, skew);
state_fields!(Shape: pixels, length, delay, copies, width);
state_fields!(Object: place, shape, disturbed, from, bits);
state_fields!(Motion: clocks, moving, step, strobed);
state_fields!(Player: new, old, delayed, mirrored, size);

impl StateItem for LineBits {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        self.0.sync(codec);
    }
}

impl StateItem for Tia {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        macro_rules! fields {
            ($($field:ident),*) => {$(codec.field(stringify!($field), &mut self.$field);)*};
        }
        fields!(
            at,
            objects,
            motion,
            field,
            field_bits,
            players,
            missiles_on,
            missiles_hidden
        );
        fields!(
            ball_new,
            ball_old,
            ball_delayed,
            control,
            reflected,
            colors,
            collisions
        );
        fields!(vblank, vsync, edge, done);
        codec.field("channels", &mut self.audio.channels);
        codec.field("sound_done", &mut self.audio.done);
    }
}

impl Tia {
    /// Brings values that a damaged file may hold into range, and everything that is worked
    /// out from the state up to date.
    pub fn repair(&mut self) {
        self.at = self.at.clamp(0, LINE);
        self.done = self.done.min(WIDTH as u32);
        self.edge = if self.edge == 0 { 0 } else { LATE };
        self.audio.repair();
        self.motion.step = self.motion.step.min(16);
        self.motion.clocks = self.motion.clocks.map(|clocks| clocks & 0xF);
        for object in &mut self.objects {
            object.repair();
        }
        self.screen.blank = self.vblank & 2 != 0;
        self.frame_over = false;
        self.line = 0;
        self.line_start = 0;
    }
}

impl Object {
    fn repair(&mut self) {
        self.from = self.from.min(WIDTH as u8);
        let shape = &mut self.shape;
        shape.length = shape.length.clamp(1, 33);
        shape.delay = shape.delay.min(5);
        shape.copies &= 7;
        if !matches!(shape.width, 1 | 2 | 4) {
            shape.width = 1;
        }
        self.place.count %= WIDTH as u8;
        if self.place.scan != IDLE {
            self.place.scan = self.place.scan.clamp(-5, 33);
        }
        // A copy on its way shows one of the eight bits, or none yet or any more. Otherwise the
        // last copy's value is still there.
        self.place.skew = if self.place.scan == IDLE {
            self.place.skew.clamp(-40, 40)
        } else {
            let bit = self.shape.bit(self.place.scan);
            (bit.saturating_add(self.place.skew)).clamp(-1, 8) - bit
        };
    }
}
