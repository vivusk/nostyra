//! Memory that holds and runs translated code, on processors that run it from memory. With
//! the files beside it for each system, the only place of this crate with unsafe code.
#![allow(unsafe_code)]

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use unix as system;
#[cfg(windows)]
use windows as system;

/// Instructions of a machine where all have the same length, or bytes.
pub trait Unit: Copy + private::Whole {}

mod private {
    /// Numbers of which every pattern of bits is one.
    pub trait Whole {}
    impl Whole for u8 {}
    impl Whole for u32 {}
}
impl Unit for u8 {}
impl Unit for u32 {}

/// A stretch of memory that may be written and executed.
pub struct CodeMemory<U: Unit> {
    start: *mut U,
    units: usize,
}

// SAFETY: the memory belongs to this value alone.
unsafe impl<U: Unit> Send for CodeMemory<U> {}

impl<U: Unit> CodeMemory<U> {
    /// `None` where the system does not allow it.
    pub fn new(units: usize) -> Option<Self> {
        system::reserve(units * size_of::<U>()).map(|start| Self {
            start: start.cast(),
            units,
        })
    }

    pub fn units(&self) -> usize {
        self.units
    }

    /// Puts code at `at` and makes the processor see it.
    pub fn write(&mut self, at: usize, code: &[U]) {
        assert!(at + code.len() <= self.units);
        // SAFETY: the range is inside the memory of `new`; nothing runs this memory
        // meanwhile, as the thread that owns it is here.
        unsafe {
            let to = self.start.add(at).cast();
            system::write(to, code.as_ptr().cast(), size_of_val(code));
        }
    }

    /// The address of the code at `at`, to call it or to tell it to other code.
    pub fn address(&self, at: usize) -> *const U {
        assert!(at < self.units);
        // SAFETY: inside the memory of `new`.
        unsafe { self.start.add(at) }
    }
}

impl<U: Unit> Drop for CodeMemory<U> {
    fn drop(&mut self) {
        // SAFETY: the memory of `new`, which nothing uses any more.
        unsafe { system::release(self.start.cast(), self.units * size_of::<U>()) };
    }
}
