//! Save states: every part's fields. The file around them is `nostyra_core_kit`'s.

use nostyra_core_kit::{SavedState, StateCodec};

use crate::console::Console;
use crate::cpu::NOWHERE;

/// Goes up by one when a release changes what is saved. Never change or reorder the fields
/// of a released version: add new ones as `since` the next version. `state_tests` checks it.
pub const VERSION: u32 = 1;

macro_rules! fields {
    ($codec:ident, $owner:expr, $($field:ident),* $(,)?) => {
        $($codec.field(stringify!($field), &mut $owner.$field);)*
    };
}

impl SavedState for Console {
    const VERSION: u32 = VERSION;
    const MAX_BATTERY_RAM: usize = 0;

    fn tag(&self) -> [u8; 8] {
        *b"NOSTPSX\0"
    }

    fn battery_ram_size(&self) -> usize {
        0
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, _battery_ram: usize) {
        codec.bytes(&mut self.memory.ram[..]);
        codec.bytes(&mut self.memory.scratchpad);
        for pixels in self.gpu.vram.as_chunks_mut::<256>().0 {
            let mut bytes = [0; 512];
            for (pair, pixel) in bytes.as_chunks_mut().0.iter_mut().zip(&*pixels) {
                *pair = pixel.to_le_bytes();
            }
            codec.bytes(&mut bytes);
            for (pair, pixel) in bytes.as_chunks().0.iter().zip(pixels) {
                *pixel = u16::from_le_bytes(*pair);
            }
        }
        // The others are not real.
        for register in &mut self.cpu.r[..32] {
            codec.item(register);
        }
        fields!(codec, self, cpu, clock);
        fields!(codec, self.code, tags, cache_control);
        fields!(
            codec,
            self,
            gte,
            interrupts,
            timers,
            timer_due,
            dma,
            gpu,
            control,
            sound_registers,
            video_due,
            is_blank
        );
        if codec.is_loading() {
            self.after_loading();
        }
    }
}

/// No picture takes longer, in processor cycles.
const LONGEST_PICTURE: u64 = 1 << 20;
/// No instruction and no transfer stops the processor for longer.
const LONGEST_STALL: u64 = 1 << 22;

impl Console {
    /// Restores what is not saved, and brings values of a damaged file back into reach.
    fn after_loading(&mut self) {
        // Far away from the end, so that times can be added.
        self.clock = self.clock.min(1 << 60);
        let clock = self.clock;
        let cpu = &mut self.cpu;
        cpu.r[0] = 0;
        cpu.r[32..].fill(0);
        cpu.pending.register = cpu.pending.register.min(NOWHERE);
        if cpu.in_slot && cpu.pending.register == 0 {
            cpu.pending.register = NOWHERE;
        }
        cpu.hi_lo_ready = cpu.hi_lo_ready.min(clock + 64);
        cpu.gte_ready = cpu.gte_ready.min(clock + 64);
        self.memory.set_isolation(self.cpu.status());
        self.code.forget_all();

        self.gpu.repair(clock);
        self.timers.repair(&self.gpu.beam, clock);
        // Events may lag behind a little, but not so far that catching up takes forever.
        let earliest = clock.saturating_sub(LONGEST_STALL);
        self.video_due = self.video_due.clamp(earliest, clock + LONGEST_PICTURE);
        let timers = self.timer_due.iter_mut();
        for due in timers.chain(self.dma.channels.iter_mut().map(|channel| &mut channel.due)) {
            // What has nothing to do is due at the end of time.
            *due = if *due > clock + (1 << 32) {
                u64::MAX
            } else {
                (*due).max(earliest)
            };
        }
        self.schedule();
    }
}
