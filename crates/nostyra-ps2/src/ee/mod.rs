//! The main processor: its registers and the interpreter, which says what is right.

mod counting;
pub mod cpu;
mod fpu;
mod idle;
pub mod interp;
mod media;
mod media_multiply;
pub mod op;
pub mod planned;
mod steps;
mod vector;
