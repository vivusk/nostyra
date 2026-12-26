//! What is on the chip of the SH-4 besides the processor: timers, interrupt levels, DMA.

use nostyra_core_kit::state_fields;

use crate::bus::{Bus, Event, NEVER};
use crate::memory::Memory;

const TIMERS: usize = 3;
const EVENT_OF: [Event; TIMERS] = [Event::Timer0, Event::Timer1, Event::Timer2];

#[derive(Default, Clone, Copy)]
pub struct Timer {
    reload: u32,
    /// The count at the time `since`, or now if it stands still.
    count: u32,
    since: u64,
    control: u32,
}
state_fields!(Timer: reload, count, since, control);

impl Timer {
    /// Half cycles per step.
    fn step(&self) -> u64 {
        // The timers get a 50 MHz clock and divide it by 4, 16, 64, 256 or 1024.
        8 * match self.control & 7 {
            0 => 4,
            1 => 16,
            2 => 64,
            3 => 256,
            _ => 1024,
        }
    }

    fn count_at(&self, now: u64) -> u32 {
        let steps = now / self.step() - self.since.min(now) / self.step();
        self.count.wrapping_sub(steps as u32)
    }

    fn ends_at(&self) -> u64 {
        (self.since / self.step() + u64::from(self.count) + 1) * self.step()
    }
}

#[derive(Default, Clone, Copy)]
pub struct Channel {
    pub source: u32,
    pub target: u32,
    pub count: u32,
    pub control: u32,
}
state_fields!(Channel: source, target, count, control);

pub struct OnChip {
    pub timers: [Timer; TIMERS],
    running: u32,
    /// Priorities, 4 bits each.
    priorities: [u32; 3],
    pub dma: [Channel; 4],
    dma_control: u32,
    pub cache_control: u32,
    /// Upper address bits of the store queues.
    pub queue_address: [u32; 2],
    port: [u32; 4],
    /// Registers that only keep what is written.
    others: [u32; 64],
}
state_fields!(OnChip: timers, running, priorities, dma, dma_control, cache_control,
    queue_address, port, others);

impl OnChip {
    pub fn new() -> Self {
        Self {
            timers: [Timer {
                reload: u32::MAX,
                count: u32::MAX,
                ..Timer::default()
            }; TIMERS],
            running: 0,
            priorities: [0; 3],
            dma: [Channel::default(); 4],
            dma_control: 0,
            cache_control: 0,
            queue_address: [0; 2],
            port: [0; 4],
            others: [0; 64],
        }
    }

    /// The most important interrupt: level and code.
    pub fn pending(&self) -> Option<(u32, u32)> {
        let timers = (0..TIMERS).filter_map(|i| {
            let level = self.priorities[0] >> (12 - 4 * i) & 15;
            (self.timers[i].control & 0x120 == 0x120).then_some((level, 0x400 + 0x20 * i as u32))
        });
        let level = self.priorities[2] >> 8 & 15;
        let channels = (0..4).filter_map(|i| {
            (self.dma[i].control & 6 == 6).then_some((level, 0x640 + 0x20 * i as u32))
        });
        // The first one wins if two have the same level.
        timers
            .chain(channels)
            .filter(|pending| pending.0 > 0)
            .rev()
            .max_by_key(|pending| pending.0)
    }

    /// See `Bus::mend_times`.
    pub fn mend_times(&mut self, clock: u64) {
        for timer in &mut self.timers {
            timer.since = timer.since.min(clock);
        }
    }

    /// The first and the last count of a running timer between two times, if that is what the
    /// address means. An event would come before it begins again.
    pub fn counts_between(&self, address: u32, from: u64, to: u64) -> Option<(u32, u32)> {
        let register = address.checked_sub(0xFFD8_0008)? as usize / 4;
        let timer = self.timers.get(register / 3)?;
        let is_running = register % 3 == 1 && self.running >> (register / 3) & 1 != 0;
        is_running.then(|| (timer.count_at(from), timer.count_at(to)))
    }

    pub fn finish_dma(&mut self, channel: usize, length: u32) {
        let channel = &mut self.dma[channel];
        channel.source = channel.source.wrapping_add(length);
        channel.count = 0;
        channel.control |= 2;
    }
}

impl Bus {
    fn plan_timer(&mut self, i: usize) {
        let time = if self.onchip.running >> i & 1 != 0 {
            self.onchip.timers[i].ends_at()
        } else {
            NEVER
        };
        self.schedule(EVENT_OF[i], time);
    }

    pub fn timer_ends(&mut self, i: usize, time: u64) {
        let timer = &mut self.onchip.timers[i];
        timer.count = timer.reload;
        timer.since = time;
        timer.control |= 0x100;
        self.plan_timer(i);
    }

    /// Writes down where the timer is, before something about it changes.
    fn settle_timer(&mut self, i: usize) {
        if self.onchip.running >> i & 1 != 0 {
            let timer = &mut self.onchip.timers[i];
            timer.count = timer.count_at(self.now);
            timer.since = self.now;
        }
    }

    pub fn read_onchip(&mut self, address: u32, size: u32) -> u32 {
        let chip = &mut self.onchip;
        match address {
            // The tags of the caches: there are none.
            0xF000_0000..=0xF7FF_FFFF => 0,
            0xFF00_001C => chip.cache_control,
            0xFF00_0030 => 0x0402_05C1,
            0xFF00_0038 => chip.queue_address[0],
            0xFF00_003C => chip.queue_address[1],
            0xFF80_002C => chip.port[0],
            0xFF80_0030 => self.read_port(),
            0xFFA0_0000..=0xFFA0_003F => {
                let channel = chip.dma[address as usize >> 4 & 3];
                [
                    channel.source,
                    channel.target,
                    channel.count,
                    channel.control,
                ][address as usize >> 2 & 3]
            }
            0xFFA0_0040 => chip.dma_control,
            0xFFD0_0004 => chip.priorities[0],
            0xFFD0_0008 => chip.priorities[1],
            0xFFD0_000C => chip.priorities[2],
            0xFFD8_0004 => chip.running,
            0xFFD8_0008..=0xFFD8_002B => {
                let register = (address - 0xFFD8_0008) as usize / 4;
                let timer = &chip.timers[register / 3];
                match register % 3 {
                    0 => timer.reload,
                    1 if chip.running >> (register / 3) & 1 != 0 => timer.count_at(self.now),
                    1 => timer.count,
                    _ => timer.control,
                }
            }
            // The serial port is always ready to send.
            0xFFE8_0010 => 0x60,
            0xFF00_0000..=0xFFFF_FFFF => {
                self.messages
                    .note(|| format!("on-chip register {address:08X} read, {size} bytes"));
                self.onchip.others[other(address)]
            }
            _ => {
                self.unknown("read", address, size);
                0
            }
        }
    }

    /// Two pins of the port say which cable is plugged in: 3 is a TV, 0 a VGA box. Programs
    /// check that the port works by setting others.
    fn read_port(&self) -> u32 {
        const CABLE: u32 = 3 << 8;
        let [control, data, ..] = self.onchip.port;
        let is_output = |pin: u32| control >> (2 * pin) & 1 != 0;
        let mut value = CABLE;
        for pin in 0..8 {
            if is_output(pin) {
                value |= data & 1 << pin;
            } else if control >> (2 * pin + 1) & 1 == 0 {
                value |= 1 << pin;
            }
        }
        // The first two pins are joined.
        let low = [0, 1].map(|pin| if is_output(pin) { data >> pin & 1 } else { 1 });
        if low.contains(&0) {
            value &= !3;
        }
        value
    }

    pub fn write_onchip(&mut self, mut memory: Memory<'_>, address: u32, size: u32, value: u32) {
        let chip = &mut self.onchip;
        match address {
            // Writing to the tags empties caches.
            0xF000_0000..=0xF7FF_FFFF => {}
            0xFF00_001C => chip.cache_control = value,
            0xFF00_0038 => chip.queue_address[0] = value,
            0xFF00_003C => chip.queue_address[1] = value,
            0xFF80_002C => chip.port[0] = value,
            0xFF80_0030 => chip.port[1] = value,
            0xFFA0_0000..=0xFFA0_003F => {
                let number = address as usize >> 4 & 3;
                let channel = &mut chip.dma[number];
                match address >> 2 & 3 {
                    0 => channel.source = value,
                    1 => channel.target = value,
                    2 => channel.count = value & 0x00FF_FFFF,
                    // Bit 1 can only be cleared.
                    _ => channel.control = value & !2 | value & channel.control & 2,
                }
                self.try_dma(&mut memory, number);
            }
            0xFFA0_0040 => {
                chip.dma_control = value;
                for number in 0..4 {
                    self.try_dma(&mut memory, number);
                }
            }
            0xFFD0_0004 => chip.priorities[0] = value & 0xFFFF,
            0xFFD0_0008 => chip.priorities[1] = value & 0xFFFF,
            0xFFD0_000C => chip.priorities[2] = value & 0xFFFF,
            0xFFD8_0004 => {
                for i in 0..TIMERS {
                    self.settle_timer(i);
                    let was_running = self.onchip.running >> i & 1;
                    if was_running == 0 {
                        self.onchip.timers[i].since = self.now;
                    }
                }
                self.onchip.running = value & 7;
                for i in 0..TIMERS {
                    self.plan_timer(i);
                }
            }
            0xFFD8_0008..=0xFFD8_002B => {
                let register = (address - 0xFFD8_0008) as usize / 4;
                let i = register / 3;
                self.settle_timer(i);
                let timer = &mut self.onchip.timers[i];
                match register % 3 {
                    0 => timer.reload = value,
                    1 => timer.count = value,
                    _ => timer.control = value & 0xFF | value & timer.control & 0x100,
                }
                self.plan_timer(i);
            }
            // Text for a programmer.
            0xFFE8_000C => self.messages.print(value as u8),
            0xFF00_0000..=0xFFFF_FFFF => {
                self.messages
                    .note(|| format!("on-chip register {address:08X} = {value:X}, {size} bytes"));
                self.onchip.others[other(address)] = value;
            }
            _ => self.unknown("write", address, size),
        }
        self.look_now();
    }

    /// Copies between two places in memory, if that is what a channel is set up for.
    fn try_dma(&mut self, memory: &mut Memory<'_>, number: usize) {
        let channel = self.onchip.dma[number];
        // On, not finished, started by nobody else.
        if self.onchip.dma_control & 1 == 0
            || channel.control & 3 != 1
            || channel.control >> 8 & 15 != 4
        {
            return;
        }
        let unit: u32 = [8, 1, 2, 4, 32, 32, 32, 32][channel.control as usize >> 4 & 7];
        let count = match channel.count {
            0 => 0x0100_0000,
            count => count,
        };
        let step = |mode: u32| match mode & 3 {
            0 => 0,
            1 => unit,
            _ => unit.wrapping_neg(),
        };
        let (from, to) = (step(channel.control >> 12), step(channel.control >> 14));
        let (mut source, mut target) = (channel.source, channel.target);
        let mut has_changed = false;
        for _ in 0..count.min(0x0200_0000 / unit) {
            let mut data = [0; 32];
            let data = &mut data[..unit as usize];
            memory.read(source, data);
            has_changed |= memory.write(target, data);
            source = source.wrapping_add(from);
            target = target.wrapping_add(to);
        }
        self.code_changed(has_changed);
        self.onchip.dma[number] = Channel {
            source,
            target,
            count: 0,
            control: channel.control | 2,
        };
    }
}

fn other(address: u32) -> usize {
    ((address >> 2 ^ address >> 17) & 63) as usize
}
