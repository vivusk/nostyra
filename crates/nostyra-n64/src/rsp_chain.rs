//! Runs instructions of the RSP with a function for each kind, each of which goes on to the next
//! one's. A loop would come back to one place after every instruction, look there what is next
//! and jump from there; that takes longer than what most instructions do.
//!
//! The compiler makes the functions of [`Core::one`], and jumps from one to the next: they have
//! the same parameters, few enough for registers on every computer. WebAssembly has no such
//! jumps, there a loop does it.

use nostyra_core_kit::functions_by_number;

use crate::rsp_core::Core;
use crate::rsp_op::{Kind, Op};

/// Runs the first of these instructions and then the others. `target` is where a jump before
/// them leads to. Returns where the last one does.
type Step = fn(&mut Core, &[Op], u32) -> u32;

#[inline(always)]
pub fn run(core: &mut Core, ops: &[Op], target: u32) -> u32 {
    match ops.first() {
        Some(op) => STEPS[op.kind as usize](core, ops, target),
        None => target,
    }
}

fn step<const KIND: usize>(core: &mut Core, ops: &[Op], target: u32) -> u32 {
    let Some((op, rest)) = ops.split_first() else {
        return target;
    };
    let kind = const {
        if KIND < Kind::ALL.len() {
            Kind::ALL[KIND]
        } else {
            Kind::Nop
        }
    };
    let target = core.one(kind, op, target);
    run(core, rest, target)
}

static STEPS: [Step; 256] = functions_by_number!(Step, step);
