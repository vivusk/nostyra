//! For tests: threads that nobody runs, and calls as a program makes them.

use super::status;
use super::table::hash_of;
use crate::clock::MICROSECOND;
use crate::console::Console;
use crate::cpu::reg;

/// Somewhere in memory for what functions write.
pub const DATA: u32 = 0x0890_0000;

/// A console, and threads that nobody runs.
pub struct Desk {
    pub console: Console,
}

impl Default for Desk {
    fn default() -> Self {
        let console = crate::system::idle_console();
        Self { console }
    }
}

impl Desk {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn thread(&mut self, priority: u32) -> u32 {
        let c = &mut self.console;
        let uid = c.create_thread([0; 32], 0x0880_4000, priority, 0x1000, 0);
        assert_eq!(c.start_thread(uid, 0, 0), 0);
        uid
    }

    /// Lets a thread run, whoever else could.
    pub fn become_thread(&mut self, uid: u32) {
        let number = self.number(uid);
        self.console.leave_thread();
        assert_eq!(self.console.kernel.threads[number].status, status::READY);
        self.console.kernel.current = number as u32;
        self.console.cpu = self.console.kernel.threads[number].cpu.clone();
    }

    pub fn number(&self, uid: u32) -> usize {
        self.console.thread(uid).expect("the thread is there")
    }

    pub fn running(&self) -> u32 {
        let current = self.console.kernel.current as usize;
        self.console
            .kernel
            .threads
            .get(current)
            .map_or(0, |thread| thread.uid)
    }

    pub fn waits(&self, uid: u32) -> bool {
        self.console.kernel.threads[self.number(uid)].status == status::WAITING
    }

    /// What the function returned that a thread has called.
    pub fn returned(&self, uid: u32) -> u32 {
        self.console.kernel.threads[self.number(uid)].cpu.r[reg::V0]
    }

    pub fn call(&mut self, name: &str, arguments: &[u32]) -> u32 {
        let c = &mut self.console;
        c.kernel.imports[0] = hash_of(name).expect("there is such a function");
        c.find_functions();
        c.cpu.r[reg::A0..reg::A0 + arguments.len()].copy_from_slice(arguments);
        c.call(0);
        c.cpu.r[reg::V0]
    }

    pub fn call_as(&mut self, uid: u32, name: &str, arguments: &[u32]) -> u32 {
        self.become_thread(uid);
        self.call(name, arguments)
    }

    /// Time passes, and what it brings happens.
    pub fn pass(&mut self, microseconds: u64) {
        self.console.clock += microseconds * MICROSECOND;
        self.console.check_deadlines();
        self.console.switch();
    }

    /// A callback of a thread that waits begins to run.
    pub fn begin_callback(&mut self, uid: u32, callback: u32) {
        self.console.notify(callback, 0);
        self.console.start_callbacks();
        assert!(!self.waits(uid));
    }
}
