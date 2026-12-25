//! Save states: every part's fields. The file around them is `nostyra_core_kit`'s.

use nostyra_core_kit::{SavedState, StateCodec, StateItem};

use crate::console::Console;

/// Not released yet: the fields may still change.
pub const VERSION: u32 = 1;

macro_rules! fields {
    ($codec:ident, $owner:expr, $($field:ident),* $(,)?) => {
        $($codec.field(stringify!($field), &mut $owner.$field);)*
    };
}
pub(crate) use fields;

impl SavedState for Console {
    const VERSION: u32 = VERSION;
    const MAX_BATTERY_RAM: usize = crate::saves::SIZE;

    fn tag(&self) -> [u8; 8] {
        *b"NOSTN64\0"
    }

    fn battery_ram_size(&self) -> usize {
        crate::saves::SIZE
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, _battery_ram: usize) {
        self.recall_drawing();
        codec.field("ram", &mut Bytes(&mut self.ram.bytes[..]));
        codec.field("hidden", &mut Pairs(&mut self.ram.hidden[..]));
        fields!(codec, self, cpu, caches, rsp, rdp, vi, ai, pi, si, saves);
        fields!(
            codec,
            self,
            mi_interrupts,
            mi_mask,
            ri,
            clock,
            times,
            count_base
        );
        if codec.is_loading() {
            self.after_loading();
        }
    }
}

/// A large block.
pub(crate) struct Bytes<'a>(pub &'a mut [u8]);

impl StateItem for Bytes<'_> {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(self.0);
    }
}

/// Numbers of two bits, four per byte. Their number is a multiple of 1024.
struct Pairs<'a>(&'a mut [u8]);

impl StateItem for Pairs<'_> {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for values in self.0.as_chunks_mut::<1024>().0 {
            let mut packed = [0; 256];
            for (byte, four) in packed.iter_mut().zip(values.as_chunks::<4>().0) {
                *byte = four[0] | four[1] << 2 | four[2] << 4 | four[3] << 6;
            }
            codec.bytes(&mut packed);
            for (byte, four) in packed.iter().zip(values.as_chunks_mut::<4>().0) {
                *four = [byte & 3, byte >> 2 & 3, byte >> 4 & 3, byte >> 6];
            }
        }
    }
}

impl Console {
    /// Works out everything that is not in the state.
    fn after_loading(&mut self) {
        self.code.forget_all(&mut self.ram);
        // The drawing thread has other pages than the new ones.
        self.ram.marks.fill(0);
        let full = self.cpu.status() & crate::cpu::status::FR != 0;
        self.code.set_full_fpu(full, &mut self.ram);
        self.cpu.forget_pages();
        self.ai.samples.clear();
        self.next_event = 0;
    }
}
