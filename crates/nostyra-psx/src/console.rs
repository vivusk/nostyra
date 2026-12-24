//! The machine: all parts, and what happens when.

use crate::cdrom::Cdrom;
use crate::code::Code;
use crate::cpu::{cop0, exception, Cpu, Pending, Place};
use crate::disc::Discs;
use crate::dma::{Dma, CHANNELS};
use crate::gpu::Gpu;
use crate::gte::Gte;
use crate::idle_loop::Waiting;
use crate::interrupts::{line, Interrupts};
use crate::mdec::Mdec;
use crate::memory::Memory;
use crate::pad::Kind;
use crate::port::Port;
use crate::scan_out::View;
use crate::serial::Serial;
use crate::spu::Spu;
use crate::startup::Rom;
use crate::timers::Timers;

/// How many words at the start of RAM belong to the BIOS.
const BIOS_WORDS: usize = 0x1_0000 / 4;

pub struct Console {
    pub(crate) cpu: Cpu,
    /// The time, in processor cycles since power-on. Within a block it lags behind by the
    /// instructions that already ran.
    pub(crate) clock: u64,
    /// When the main loop has to look at the devices. 0: at once.
    pub(crate) next_event: u64,
    pub(crate) memory: Memory,
    pub(crate) code: Code,
    pub(crate) gte: Gte,
    pub(crate) interrupts: Interrupts,
    pub(crate) timers: Timers,
    /// When each timer needs attention.
    pub(crate) timer_due: [u64; 3],
    pub(crate) dma: Dma,
    pub(crate) gpu: Gpu,
    pub(crate) mdec: Mdec,
    pub(crate) cdrom: Cdrom,
    pub(crate) discs: Discs,
    pub(crate) serial: Serial,
    /// The two ports for controllers and memory cards.
    pub(crate) ports: [Port; 2],
    /// The controllers that the user has, and in which ports there is an adaptor for four.
    pub(crate) plugged: (Kind, [bool; 2]),
    /// Where the console was sold: Japan, America or Europe.
    pub(crate) region: u8,
    /// Memory control registers, and the RAM size at 9.
    pub(crate) control: [u32; 16],
    pub(crate) spu: Spu,
    /// Somebody listens. Makes no difference to anything but `audio`.
    pub(crate) is_audible: bool,
    /// When the blank between pictures starts, or the next picture.
    pub(crate) video_due: u64,
    /// The picture is over: its lines have all been shown.
    pub(crate) is_blank: bool,
    pub(crate) frame_done: bool,
    /// The built-in replacement for the BIOS is in use.
    pub(crate) has_own_bios: bool,
    /// The BIOS in use, by a hash of its content. 0: the built-in one.
    pub(crate) bios_id: u64,
    /// BIOS files that the user has.
    pub(crate) roms: Vec<Rom>,
    /// A game that is a single program, not a disc.
    pub(crate) program: Vec<u8>,
    /// Something to tell the user.
    pub(crate) message: Option<String>,
    /// Everything runs in the plain interpreter, for comparison.
    pub(crate) is_plain: bool,
    pub(crate) waiting: Waiting,
    /// The last picture that was asked for, and its size.
    pub(crate) picture: Vec<u32>,
    pub(crate) view: View,
    /// Finished stereo samples.
    pub(crate) audio: Vec<i16>,
    /// What the program printed, if somebody wants to know.
    pub(crate) printed: Option<Vec<u8>>,
}

impl Console {
    /// A machine without a disc.
    pub fn new(pal: bool) -> Self {
        let mut console = Self {
            cpu: Cpu::new(),
            clock: 0,
            next_event: 0,
            memory: Memory::new(),
            code: Code::new(),
            gte: Gte::default(),
            interrupts: Interrupts::default(),
            timers: Timers::default(),
            timer_due: [u64::MAX; 3],
            dma: Dma::new(),
            gpu: Gpu::new(pal),
            mdec: Mdec::new(),
            cdrom: Cdrom::new(false),
            discs: Discs::default(),
            serial: Serial::new(),
            ports: [Port::new(), Port::new()],
            plugged: Default::default(),
            region: if pal { 2 } else { 1 },
            control: [0; 16],
            spu: Spu::new(),
            is_audible: true,
            video_due: 0,
            is_blank: false,
            frame_done: false,
            has_own_bios: true,
            bios_id: 0,
            roms: Vec::new(),
            program: Vec::new(),
            message: None,
            is_plain: false,
            waiting: Waiting::new(),
            picture: Vec::new(),
            view: View::default(),
            audio: Vec::new(),
            printed: None,
        };
        console.schedule_video(0);
        console.start_bios();
        console
    }

    /// Gives the ports what the user has.
    pub(crate) fn plug_in(&mut self) {
        let (kind, adaptors) = self.plugged;
        for (port, has_adaptor) in self.ports.iter_mut().zip(adaptors) {
            port.plug(kind, has_adaptor);
        }
    }

    /// Whether calls into the built-in BIOS may stand at an index from
    /// [`code_index`](crate::code::code_index): only in the part of RAM that belongs to it.
    pub(crate) fn has_built_in_bios(&self, at: usize) -> bool {
        self.has_own_bios && at < BIOS_WORDS
    }

    /// Runs until the next picture is complete.
    pub fn run_frame(&mut self) {
        self.frame_done = false;
        loop {
            if self.clock >= self.next_event {
                self.attend();
                // Always here, where a loaded state goes on, too.
                if self.frame_done {
                    return;
                }
            }
            let start = self.cpu.pc;
            self.run_block();
            if self.cpu.pc <= start {
                self.notice_round();
            }
        }
    }

    /// Runs every round of loops that only wait, for comparison.
    pub fn skip_nothing(&mut self) {
        self.waiting.is_off = true;
    }

    /// Video memory, 1024 pixels per line.
    pub fn vram(&self) -> &[u16] {
        &self.gpu.vram[..]
    }

    #[cfg(test)]
    pub(crate) fn run_one_block(&mut self) {
        if self.clock >= self.next_event {
            self.attend();
        }
        self.run_block();
    }

    /// Handles what is due, and goes to the interrupt handler if there is an interrupt.
    fn attend(&mut self) {
        self.run_events(self.clock);
        if self.cpu.is_interrupted() {
            self.interrupt();
        }
    }

    fn interrupt(&mut self) {
        let Pending { register, value } = std::mem::take(&mut self.cpu.pending);
        if register != 0 {
            self.cpu.r[usize::from(register & 63)] = value;
        }
        let pc = self.cpu.pc;
        let jump = self.take_slot();
        // A command for the GTE has started already, although the handler will see its
        // address as the place to return to.
        if crate::code::code_index(pc).is_some() {
            let opcode = self.opcode_at(pc);
            if opcode >> 25 == 0x25 && self.cpu.status() & crate::cpu::status::GTE != 0 {
                self.wait_for_gte(0);
                self.cpu.gte_ready = self.clock + self.gte.run(opcode);
            }
        }
        self.raise(exception::INTERRUPT, Place { pc, jump });
        self.schedule();
    }

    /// Brings the devices up to `now`, before the program looks at them.
    #[inline(always)]
    pub(crate) fn catch_up(&mut self, now: u64) {
        if now >= self.next_event {
            self.run_events(now);
        }
    }

    /// Handles events up to `now`, in their order.
    fn run_events(&mut self, now: u64) {
        self.waiting.forget();
        loop {
            let time = self.next_device_event();
            if time > now {
                break;
            }
            if self.video_due <= time {
                self.pass_video(time);
            }
            for index in 0..3 {
                if self.timer_due[index] <= time {
                    self.update_timer(index, time);
                }
            }
            if self.cdrom.next() <= time {
                self.run_cdrom(time);
            }
            if self.mdec.next() <= time {
                self.run_mdec(time);
            }
            if self.serial.next() <= time {
                self.run_serial(time);
            }
            if self.spu.next() <= time {
                self.run_spu(time);
            }
            for n in 0..CHANNELS {
                if self.dma.channels[n].due <= time {
                    self.serve_dma(n, time);
                }
            }
        }
        self.schedule();
    }

    fn next_device_event(&self) -> u64 {
        self.timer_due
            .iter()
            .fold(self.video_due.min(self.dma.next()), |next, &due| {
                next.min(due)
            })
            .min(self.cdrom.next())
            .min(self.serial.next())
            .min(self.mdec.next())
            .min(self.spu.next())
    }

    /// Works out when the main loop has to look again. Call it after every change to a
    /// device or to the interrupt registers.
    pub(crate) fn schedule(&mut self) {
        let cause = &mut self.cpu.cop0[cop0::CAUSE];
        *cause = *cause & !0x400 | u32::from(self.interrupts.is_waiting()) << 10;
        self.next_event = if self.cpu.is_interrupted() {
            0
        } else {
            self.next_device_event()
        };
    }

    /// Brings a timer up to date and finds out when it needs attention next.
    pub(crate) fn update_timer(&mut self, index: usize, now: u64) {
        if self.timers.update(index, &self.gpu.beam, now) {
            self.interrupts.request(line::TIMER0 + index as u32);
        }
        self.timer_due[index] = self.timers.next(index, &self.gpu.beam, now);
    }

    /// Goes on with a timer after its settings or its clock changed.
    pub(crate) fn restart_timer(&mut self, index: usize, now: u64) {
        self.timers.restart(index, &self.gpu.beam, now);
        self.timer_due[index] = self.timers.next(index, &self.gpu.beam, now);
    }

    /// The blank between pictures starts, or it ends with a new picture.
    fn pass_video(&mut self, now: u64) {
        // The third one has nothing to do with it, but no timer may fall far behind.
        for index in 0..3 {
            self.update_timer(index, now);
        }
        if self.is_blank {
            self.is_blank = false;
            self.gpu.beam.move_anchor(now);
        } else {
            self.is_blank = true;
            self.gpu.draws_odd_lines = self.gpu.beam.odd;
            self.frame_done = true;
            self.run_spu(now);
            // Without an end in reach there is no blank, and no interrupt.
            if self.gpu.beam.vertical[1] < self.gpu.beam.lines() {
                self.interrupts.request(line::VBLANK);
            }
        }
        self.schedule_video(now);
        for index in 0..2 {
            self.restart_timer(index, now);
        }
    }

    pub(crate) fn schedule_video(&mut self, now: u64) {
        let beam = &self.gpu.beam;
        let end = beam.lines();
        let line = if self.is_blank {
            end
        } else {
            beam.vertical[1].min(end - 1)
        };
        self.video_due = beam.line_start(line).max(now + 1);
    }
}
