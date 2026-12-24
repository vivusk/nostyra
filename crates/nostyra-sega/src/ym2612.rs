//! stub
use nostyra_core_kit::StateCodec;
pub struct Ym2612 {
    pub samples: Vec<[i32; 2]>,
    clock: i32,
}
impl Ym2612 {
    pub fn new() -> Self {
        Self {
            samples: Vec::new(),
            clock: 0,
        }
    }
    pub fn reset(&mut self) {}
    pub fn run(&mut self, now: i32, on: bool) {
        while self.clock + 1008 <= now {
            self.clock += 1008;
            if on {
                self.samples.push([0, 0]);
            }
        }
    }
    pub fn status(&self, _: i32) -> u8 {
        0
    }
    pub fn status_stable_until(&self, _: i32) -> i32 {
        i32::MAX
    }
    pub fn write(&mut self, _: u8, _: u8, _: i32) {}
    pub fn rebase(&mut self, c: i32) {
        self.clock -= c;
    }
    pub fn sync(&mut self, codec: &mut StateCodec<'_>, _: i32) {
        codec.field("clock", &mut self.clock);
    }
}
