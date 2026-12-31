//! What the instructions of kept blocks do, but for loads and stores.

use super::flow::{behind, Flow, Work};
use super::steps::Step;
use crate::console::Console;
use crate::interp::Op;

/// An instruction whose bits under `MASK` are `BITS`, and that knows neither place nor time.
/// The compiler knows these bits, and leaves of the whole interpreter only what such an
/// instruction needs.
pub struct Plain<const MASK: u32, const BITS: u32>;

impl<const MASK: u32, const BITS: u32> Work for Plain<MASK, BITS> {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        debug_assert_eq!(step.code & MASK, BITS);
        console.act(step.code & !MASK | BITS, 0);
        Flow::Next
    }
}

/// The same for one that may reach the hardware, which wants to know place and time.
pub struct Reaching<const MASK: u32, const BITS: u32>;

impl<const MASK: u32, const BITS: u32> Work for Reaching<MASK, BITS> {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        console.lag.ahead = step.ahead;
        Plain::<MASK, BITS>::act(console, step)
    }
}

/// `addi` and `addis` to a register that is not number 0, which would mean the number 0.
pub struct AddTo<const SHIFT: u32>;

impl<const SHIFT: u32> Work for AddTo<SHIFT> {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        let op = Op(step.code);
        let gpr = &mut console.cpu.gpr;
        gpr[op.d()] = gpr[op.a()].wrapping_add(op.simm() << SHIFT);
        Flow::Next
    }
}

/// `or` of a register with itself, which copies it.
pub struct Copy;

impl Work for Copy {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        let op = Op(step.code);
        console.cpu.gpr[op.a()] = console.cpu.gpr[op.b()];
        Flow::Next
    }
}

/// `b` and, with `LINK`, `bl`.
pub struct Jump<const LINK: bool>;

impl<const LINK: bool> Work for Jump<LINK> {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        if LINK {
            console.cpu.lr = behind(console, step);
        }
        console.cpu.pc = step.code;
        Flow::Away
    }
}

/// Whether a condition is `TRUE`.
#[inline(always)]
fn holds<const TRUE: bool>(console: &Console, step: &Step) -> bool {
    (console.cpu.cr[usize::from(step.field & 7)] & step.bit != 0) == TRUE
}

pub struct JumpIf<const TRUE: bool>;

impl<const TRUE: bool> Work for JumpIf<TRUE> {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        if !holds::<TRUE>(console, step) {
            return Flow::Next;
        }
        console.cpu.pc = step.code;
        Flow::Away
    }
}

/// `bdnz`.
pub struct CountDown;

impl Work for CountDown {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        console.cpu.ctr = console.cpu.ctr.wrapping_sub(1);
        if console.cpu.ctr == 0 {
            return Flow::Next;
        }
        console.cpu.pc = step.code;
        Flow::Away
    }
}

/// `blr`, `bctr` and their kin that always go: to LR or to CTR, and coming back or not.
pub struct Leave<const COUNTER: bool, const LINK: bool>;

impl<const COUNTER: bool, const LINK: bool> Work for Leave<COUNTER, LINK> {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        let cpu = &console.cpu;
        let to = if COUNTER { cpu.ctr } else { cpu.lr } & !3;
        let next = behind(console, step);
        if LINK {
            console.cpu.lr = next;
        }
        console.cpu.pc = to;
        // Back to right behind it is no way elsewhere.
        if to == next {
            Flow::Next
        } else {
            Flow::Away
        }
    }
}

/// `beqlr` and its kin.
pub struct LeaveIf<const TRUE: bool>;

impl<const TRUE: bool> Work for LeaveIf<TRUE> {
    #[inline(always)]
    fn act(console: &mut Console, step: &Step) -> Flow {
        if holds::<TRUE>(console, step) {
            Leave::<false, false>::act(console, step)
        } else {
            Flow::Next
        }
    }
}
