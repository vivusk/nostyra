//! Save states: every part's fields. The file around them is `nostyra_core_kit`'s.

use nostyra_core_kit::{SavedState, StateCodec, StateItem};

use crate::console::Console;
use crate::cpu::NOWHERE;
use crate::port::Port;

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

    /// A state names its disc and its BIOS. Without them it cannot go on.
    fn accepts(&mut self, fields: &[u8]) -> bool {
        let number = |at: usize| {
            let bytes = fields
                .get(at..at + 8)
                .and_then(|bytes| bytes.try_into().ok());
            bytes.map_or(0, u64::from_le_bytes)
        };
        let (disc, bios) = (number(0), number(8));
        let problem = if self.discs.find(disc, 0).is_none() {
            "This save state was made with another disc."
        } else if bios != 0 && !self.roms.iter().any(|rom| rom.id == bios) {
            "This save state was made with a BIOS file that is not in the system folder."
        } else {
            return true;
        };
        self.message = Some(problem.into());
        false
    }

    fn sync_state(&mut self, codec: &mut StateCodec<'_>, _battery_ram: usize) {
        // `accepts` looks at the first two.
        let (mut disc, mut bios) = (self.discs.id(), self.bios_id);
        let mut index = self.discs.index() as u32;
        codec.field("disc", &mut disc);
        codec.field("bios", &mut bios);
        codec.field("index", &mut index);
        if codec.is_loading() {
            if let Some(index) = self.discs.find(disc, index as usize) {
                self.discs.select(index);
            }
            if bios != self.bios_id {
                self.use_bios(bios);
            }
        }
        codec.field("ram", &mut Bytes(&mut self.memory.ram[..]));
        codec.field("scratchpad", &mut Bytes(&mut self.memory.scratchpad));
        codec.field("vram", &mut Halfwords(&mut self.gpu.vram[..]));
        codec.field("sound ram", &mut Halfwords(&mut self.spu.ram[..]));
        codec.field("songs", &mut Halfwords(self.spu.cd.waiting()));
        // The others are not real.
        if let Some(registers) = self.cpu.r.first_chunk_mut::<32>() {
            codec.field("registers", registers);
        }
        for (name, port) in ["card 1", "card 2"].into_iter().zip(&mut self.ports) {
            codec.field(name, &mut Bytes(&mut port.card.data[..]));
        }
        fields!(codec, self, cpu, clock);
        fields!(codec, self.code, tags, cache_control);
        fields!(
            codec, self, gte, interrupts, timers, timer_due, dma, gpu, control, spu, mdec, cdrom,
            serial, ports, region, video_due, is_blank
        );
        if codec.is_loading() {
            self.after_loading();
        }
    }
}

/// A large block. It goes through [`StateCodec::field`] like everything else: without a name,
/// nobody would notice if two of them changed places.
struct Bytes<'a>(&'a mut [u8]);

impl StateItem for Bytes<'_> {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        codec.bytes(self.0);
    }
}

/// The same for halfwords. Their number is a multiple of 256.
struct Halfwords<'a>(&'a mut [u16]);

impl StateItem for Halfwords<'_> {
    fn sync(&mut self, codec: &mut StateCodec<'_>) {
        for values in self.0.as_chunks_mut::<256>().0 {
            let mut bytes = [0; 512];
            for (pair, value) in bytes.as_chunks_mut().0.iter_mut().zip(&*values) {
                *pair = value.to_le_bytes();
            }
            codec.bytes(&mut bytes);
            for (pair, value) in bytes.as_chunks().0.iter().zip(values) {
                *value = u16::from_le_bytes(*pair);
            }
        }
    }
}

/// No picture takes longer, in processor cycles.
const LONGEST_PICTURE: u64 = 1 << 20;
/// Nothing is due later than this.
const LONGEST_WAIT: u64 = 1 << 32;
/// No instruction and no transfer stops the processor for longer.
const LONGEST_STALL: u64 = 1 << 22;

impl Console {
    /// Restores what is not saved, and brings values of a damaged file back into reach.
    fn after_loading(&mut self) {
        // Far away from the end, so that times can be added.
        if self.clock > 1 << 60 {
            self.clock = 1 << 59;
        }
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
        self.waiting.forget();

        // Events may lag behind a little, but not so far that catching up takes forever.
        let earliest = clock.saturating_sub(LONGEST_STALL);
        let earliest_picture = earliest.saturating_sub(LONGEST_PICTURE);
        self.gpu.repair(earliest_picture, clock);
        self.timers.repair(&self.gpu.beam, earliest, clock);
        self.video_due = self.video_due.clamp(earliest, clock + LONGEST_PICTURE);
        self.repair_cdrom();
        self.serial.repair();
        self.ports.iter_mut().for_each(Port::repair);
        self.plug_in();
        self.mdec.repair(clock);
        self.spu.repair(clock, earliest);
        let due = self.timer_due.iter_mut();
        let due = due.chain(self.dma.channels.iter_mut().map(|channel| &mut channel.due));
        let due = due
            .chain(self.cdrom.times())
            .chain(self.serial.times())
            .chain([self.mdec.time()]);
        for due in due {
            // What has nothing to do is due at the end of time.
            *due = if *due > clock + LONGEST_WAIT {
                u64::MAX
            } else {
                (*due).max(earliest)
            };
        }
        // Answers of the drive can wait for the program as long as it likes.
        for due in self.cdrom.answer_times() {
            if *due > clock + LONGEST_WAIT {
                *due = u64::MAX;
            }
        }
        self.schedule();
    }
}
