//! Runs the instructions of a block with a function for each kind, each of which goes on to the
//! next one's: see `rsp_chain.rs`. What is rare has functions of its own, because calls need
//! room for registers.

use nostyra_core_kit::functions_by_number;

use crate::console::Console;
use crate::op::{Kind, Op};
use crate::run::After;

/// Runs the instruction at this place, and those behind it up to `end`. The last number is the
/// instruction, see [`Op::bits`].
type Step = fn(&mut Console, usize, usize, u64);

#[inline(always)]
pub fn run(console: &mut Console, at: usize, end: usize) {
    if at < end {
        let op = console.code.op(at);
        STEPS[usize::from(op as u8)](console, at, end, op);
    } else {
        console.cpu.pc = console.way.next;
    }
}

fn step<const KIND: usize>(console: &mut Console, at: usize, end: usize, op: u64) {
    let kind = const { Kind::new(KIND as u8) };
    match console.one::<true>(kind, Op::from_bits(kind, op), at) {
        After::Next => run(console, at + 1, end),
        After::End => run(console, end, end),
        After::Left => {}
        After::Rare => rare::<KIND>(console, at, end, op),
    }
}

#[inline(never)]
fn rare<const KIND: usize>(console: &mut Console, at: usize, end: usize, op: u64) {
    let kind = const { Kind::new(KIND as u8) };
    match console.one::<false>(kind, Op::from_bits(kind, op), at) {
        After::Next => run(console, at + 1, end),
        After::End => run(console, end, end),
        After::Left | After::Rare => {}
    }
}

static STEPS: [Step; 256] = functions_by_number!(Step, step);
