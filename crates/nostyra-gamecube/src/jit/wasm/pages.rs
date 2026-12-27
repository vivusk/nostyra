//! Tables with something for each instruction in the console's memory. A page has little
//! room, and most of that memory is no code: only the parts with something in them exist.

/// Instructions of a part, and the bits of an address that count them.
const LENGTH: usize = 1 << 10;
/// The bits of an address, moved to the right by `SHIFT`, that find a part's place in the
/// directory. Memory without the cache has the same parts.
pub const SHIFT: u32 = 10;
pub const PART: u32 = 0x7_FFFC;
/// The bits that find an instruction in its part.
pub const WITHIN: u32 = (LENGTH as u32 - 1) << 2;

pub struct Pages<T> {
    /// The number of each part; the first one stays empty and is for all that do not exist.
    numbers: Vec<u32>,
    /// Where they are, for translated code.
    directory: Vec<u32>,
    parts: Vec<Box<[T; LENGTH]>>,
}

impl<T: Copy + Default> Pages<T> {
    pub fn new() -> Self {
        let empty = Box::new([T::default(); LENGTH]);
        let count = (PART / 4 + 1) as usize;
        Self {
            numbers: vec![0; count],
            directory: vec![empty.as_ptr() as usize as u32; count],
            parts: vec![empty],
        }
    }

    pub fn directory(&self) -> u32 {
        self.directory.as_ptr() as usize as u32
    }

    pub fn get(&self, pc: u32) -> T {
        self.parts[self.numbers[part(pc)] as usize][within(pc)]
    }

    pub fn set(&mut self, pc: u32, value: T) {
        let part = part(pc);
        if self.numbers[part] == 0 {
            let new = Box::new([T::default(); LENGTH]);
            self.numbers[part] = self.parts.len() as u32;
            self.directory[part] = new.as_ptr() as usize as u32;
            self.parts.push(new);
        }
        self.parts[self.numbers[part] as usize][within(pc)] = value;
    }

    /// The place of an instruction, for translated code. It stays until everything is gone,
    /// but only parts that exist have one.
    pub fn place(&self, pc: u32) -> Option<u32> {
        let part = part(pc);
        (self.numbers[part] != 0).then(|| {
            let within = (within(pc) * size_of::<T>()) as u32;
            self.directory[part] + within
        })
    }

    /// Takes out what is there; the parts stay where they are.
    pub fn clear(&mut self) {
        for part in &mut self.parts {
            part.fill(T::default());
        }
    }
}

fn part(pc: u32) -> usize {
    ((pc >> SHIFT & PART) / 4) as usize
}

fn within(pc: u32) -> usize {
    ((pc & WITHIN) / 4) as usize
}
