//! How a block's steps follow each other.

use super::steps::Step;
use crate::console::Console;

/// Does the first of these steps and those behind it, until the program goes elsewhere or
/// there are no more. Gives how many steps are left then. Each function calls the next
/// one, which the compiler makes a jump of; without that the calls go no deeper than a
/// block is long.
pub type Run = fn(&mut Console, &[Step]) -> usize;

/// What becomes of an instruction.
pub enum Flow {
    /// It is done.
    Next,
    /// It is done, and the program goes on elsewhere.
    Away,
    /// Nothing was done, as it is one of the rarer cases: see `Work::aside`.
    Far,
}

/// What an instruction does. The compiler puts it into the functions below.
pub trait Work {
    fn act(console: &mut Console, step: &Step) -> Flow;

    /// Does what `act` left, or leaves it to the interpreter with `Far`. It is on its own
    /// so that `act` needs no room for registers, which would cost more than the work.
    fn aside(_console: &mut Console, _step: &Step) -> Flow {
        Flow::Far
    }
}

#[inline(always)]
pub fn one<A: Work>(console: &mut Console, steps: &[Step]) -> usize {
    let [step, ..] = steps else { return 0 };
    match A::act(console, step) {
        Flow::Next => go_on(console, steps),
        Flow::Away => left(steps),
        Flow::Far => aside::<A>(console, steps),
    }
}

/// Two at once: a jump from function to function is what costs most here.
pub fn two<A: Work, B: Work>(console: &mut Console, steps: &[Step]) -> usize {
    let [step, rest @ ..] = steps else { return 0 };
    match A::act(console, step) {
        // Without the floating-point unit a block ends early, even within a pair.
        Flow::Next if rest.is_empty() => go_on(console, steps),
        Flow::Next => one::<B>(console, rest),
        Flow::Away => left(steps),
        Flow::Far => aside::<A>(console, steps),
    }
}

/// The interpreter knows neither place nor time here, but the hardware it may reach does.
#[inline(never)]
fn aside<A: Work>(console: &mut Console, steps: &[Step]) -> usize {
    let [step, ..] = steps else { return 0 };
    console.lag.ahead = step.ahead;
    if matches!(A::aside(console, step), Flow::Far) {
        console.act(step.code, 0);
    }
    go_on(console, steps)
}

/// Goes on behind the first of `steps`.
#[inline(always)]
fn go_on(console: &mut Console, steps: &[Step]) -> usize {
    match steps {
        [_, rest @ ..] if !rest.is_empty() => (rest[0].run)(console, rest),
        [step, ..] => {
            // The block's end, and no jump there.
            console.cpu.pc = behind(console, step);
            0
        }
        [] => 0,
    }
}

/// Steps that are left when the first of `steps` leads elsewhere.
#[inline(always)]
fn left(steps: &[Step]) -> usize {
    steps.len().wrapping_sub(1)
}

/// The address of the next instruction.
#[inline(always)]
pub fn behind(console: &Console, step: &Step) -> u32 {
    let ahead = u32::from(step.ahead);
    console.lag.start.wrapping_add(ahead.wrapping_mul(4))
}

/// For what may do anything: the place and the time are right before and after it.
pub fn full(console: &mut Console, steps: &[Step]) -> usize {
    let [step, ..] = steps else { return 0 };
    console.lag.ahead = step.ahead;
    console.catch_up();
    let next = console.cpu.pc;
    console.cpu.pc = next.wrapping_sub(4);
    console.step(step.code);
    if console.cpu.pc == next {
        go_on(console, steps)
    } else {
        left(steps)
    }
}
