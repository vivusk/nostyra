//! What the processor needs from the machine around it.

use crate::Cpu;

/// Memory and time of a machine.
///
/// Clocks count processor cycles from any origin the machine likes; one passed to an access
/// is the end of the cycle in which the access happens.
///
/// Left out because hardly any machine notices them: the extra reads of the opcode stream, of
/// the zero page and of the stack, and the first of the two writes of a read-modify-write
/// instruction in the zero page. Only the Atari 2600 has registers there and in the stack's
/// page: a strobe with such an instruction counts once, with the second write.
pub trait Bus {
    /// Whether ADC and SBC obey the decimal flag. The NES's 2A03 ignores it.
    const DECIMAL: bool;

    /// The processor stops before the first instruction that would start at or after this
    /// clock. Looked at before every instruction, so an access may move it.
    fn deadline(&self) -> i32;

    /// The opcode at `pc` in the lowest byte and the two bytes after it above. The
    /// processor does not say how many it uses.
    fn code(&mut self, pc: u16) -> u32;

    fn read(&mut self, address: u16, clock: i32) -> u8;

    /// Returns the clock, later if the write stopped the processor (DMA, WSYNC).
    fn write(&mut self, address: u16, value: u8, clock: i32) -> i32;

    #[inline(always)]
    fn read_zero_page(&mut self, address: u8, clock: i32) -> u8 {
        self.read(address.into(), clock)
    }

    #[inline(always)]
    fn write_zero_page(&mut self, address: u8, value: u8, clock: i32) -> i32 {
        self.write(address.into(), value, clock)
    }

    #[inline(always)]
    fn read_stack(&mut self, pointer: u8, clock: i32) -> u8 {
        self.read(0x100 | u16::from(pointer), clock)
    }

    #[inline(always)]
    fn write_stack(&mut self, pointer: u8, value: u8, clock: i32) -> i32 {
        self.write(0x100 | u16::from(pointer), value, clock)
    }

    /// A read whose value is thrown away: indexing reads once before the high byte of the
    /// address is right. Matters for registers that notice being read.
    #[inline(always)]
    fn dummy_read(&mut self, address: u16, clock: i32) {
        self.read(address, clock);
    }

    /// The first write of a read-modify-write instruction, with the old value.
    #[inline(always)]
    fn dummy_write(&mut self, address: u16, value: u8, clock: i32) -> i32 {
        self.write(address, value, clock)
    }

    /// A jump or branch went back to `cpu.pc`: the place to skip loops that only wait.
    /// Returns the clock.
    #[inline(always)]
    fn jumped_back(&mut self, cpu: Cpu, clock: i32) -> i32 {
        let _ = cpu;
        clock
    }

    /// The program allowed IRQs. If one is waiting, move the deadline to `clock`, or, with
    /// `after_next`, so that one more instruction runs first.
    #[inline(always)]
    fn irq_enabled(&mut self, clock: i32, after_next: bool) {
        let _ = (clock, after_next);
    }

    /// The program forbade IRQs, but the processor had looked for one just before: one that
    /// was waiting by then still comes, right after this instruction, which ends at `clock`.
    #[inline(always)]
    fn irq_disabled(&mut self, clock: i32) {
        let _ = clock;
    }

    /// A branch within a page was taken. The processor looks for interrupts two cycles
    /// before its end, not one: a deadline of `clock` can wait for the next instruction.
    #[inline(always)]
    fn branched(&mut self, clock: i32) {
        let _ = clock;
    }

    /// The processor enters a handler, by itself or with BRK, and is about to read its
    /// address at `clock - 1` and `clock`. An NMI that arrived meanwhile takes over by
    /// returning its own vector. The first instruction of the handler always runs.
    #[inline(always)]
    fn vector(&mut self, vector: u16, clock: i32) -> u16 {
        let _ = clock;
        vector
    }
}
