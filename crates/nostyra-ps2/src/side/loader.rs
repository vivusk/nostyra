//! Loads modules: puts them into memory, makes their addresses right for the place, and
//! connects the functions that they want from others.

use super::cpu::{A0, CALL, GP, SP, V0};
use super::system::{back, back_to, error, number_of};
use super::Side;

const IMPORTS: u32 = 0x41E0_0000;
const RETURN: u32 = 0x03E0_0008;
const MODULE_FILE: u16 = 0xFF80;
const ABOUT_MODULE: u32 = 0x7000_0080;
/// The priority with which modules start: before nearly everything that they start.
const PRIORITY: u32 = 8;
const STACK: u32 = 0x2000;

/// Who is told when a module has started.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Asked {
    #[default]
    Nobody,
    /// The main program, with the call that is answered.
    Main,
    /// A thread here, and where it wants the result.
    Thread(usize, u32),
}

kept_choice!(Asked {
    0 Nobody,
    1 Main,
    2 Thread(number, to),
});

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Module {
    pub number: u32,
    pub name: String,
    pub at: u32,
    pub size: u32,
    entry: u32,
    gp: u32,
    pub asked: Asked,
}

kept!(Module {
    number,
    name,
    at,
    size,
    entry,
    gp,
    asked
});

fn half(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// A module as it is in its file.
struct Image {
    entry: u32,
    gp: u32,
    name: String,
    text: u32,
    content: Vec<u8>,
    size: u32,
    /// Places whose addresses count from the start of the module, and how.
    places: Vec<(u32, u8)>,
}

fn parse(data: &[u8]) -> Option<Image> {
    if data.get(..4)? != b"\x7FELF" || half(data, 16)? != MODULE_FILE {
        return None;
    }
    let mut image = Image {
        entry: word(data, 24)?,
        gp: 0,
        name: String::new(),
        text: 0,
        content: Vec::new(),
        size: 0,
        places: Vec::new(),
    };
    let (table, size) = (word(data, 28)? as usize, half(data, 42)? as usize);
    for i in 0..half(data, 44)? as usize {
        let at = table.checked_add(i * size)?;
        data.get(at..)?;
        let (from, in_file) = (word(data, at + 4)? as usize, word(data, at + 16)? as usize);
        let part = data.get(from..from.checked_add(in_file)?)?;
        match word(data, at)? {
            1 => {
                image.content = part.to_vec();
                image.size = word(data, at + 20)?.max(in_file as u32);
            }
            ABOUT_MODULE => {
                image.gp = word(part, 8)?;
                image.text = word(part, 12)?;
                let name = part.get(26..).unwrap_or_default();
                let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
                image.name = String::from_utf8_lossy(&name[..end]).into_owned();
            }
            _ => {}
        }
    }
    let (table, size) = (word(data, 32)? as usize, half(data, 46)? as usize);
    for i in 0..half(data, 48)? as usize {
        let at = table.checked_add(i * size)?;
        data.get(at..)?;
        if word(data, at + 4)? != 9 {
            continue;
        }
        let (from, bytes) = (word(data, at + 16)? as usize, word(data, at + 20)? as usize);
        for entry in data.get(from..from.checked_add(bytes)?)?.as_chunks::<8>().0 {
            image.places.push((word(entry, 0)?, entry[4]));
        }
    }
    Some(image)
}

/// Makes addresses right for a module that lies at `base`.
fn relocate(content: &mut [u8], places: &[(u32, u8)], base: u32) -> Option<()> {
    let set = |content: &mut [u8], at: usize, value: u32| {
        if let Some(bytes) = content.get_mut(at..at + 4) {
            bytes.copy_from_slice(&value.to_le_bytes());
        }
    };
    // Upper halves wait for the lower one that belongs to them.
    let mut uppers: Vec<usize> = Vec::new();
    for &(at, kind) in places {
        let at = at as usize;
        let code = word(content, at)?;
        match kind {
            0 => {}
            2 => set(content, at, code.wrapping_add(base)),
            4 => {
                let goal = ((code & 0x03FF_FFFF) << 2).wrapping_add(base);
                set(content, at, code & 0xFC00_0000 | goal >> 2 & 0x03FF_FFFF);
            }
            5 => uppers.push(at),
            6 => {
                let low = code as i16 as i32 as u32;
                for upper in std::mem::take(&mut uppers) {
                    let first = word(content, upper)?;
                    let whole = (first << 16).wrapping_add(low).wrapping_add(base);
                    let high = whole.wrapping_add(0x8000) >> 16;
                    set(content, upper, first & 0xFFFF_0000 | high);
                }
                let value = low.wrapping_add(base) & 0xFFFF;
                set(content, at, code & 0xFFFF_0000 | value);
            }
            _ => return None,
        }
    }
    Some(())
}

impl Side {
    /// Puts a module into memory. Gives its number, or an error.
    pub(crate) fn load_module(&mut self, data: &[u8], place: Option<u32>) -> u32 {
        let Some(mut image) = parse(data) else {
            return error::NOT_A_MODULE;
        };
        let (mode, wanted) = place.map_or((0, 0), |place| (2, place));
        let at = self.allocate(mode, image.size, wanted);
        if at == 0 {
            return error::NO_MEMORY;
        }
        if relocate(&mut image.content, &image.places, at).is_none() {
            let name = image.name;
            self.note(|| format!("module {name} has addresses of an unknown kind"));
            self.free(at);
            return error::NOT_A_MODULE;
        }
        image.content.resize(image.size as usize, 0);
        self.put(at, &image.content);
        if let Err(missing) = self.connect(at, image.text.min(image.size)) {
            let name = image.name;
            self.note(|| format!("module {name} wants {missing}, which nobody has"));
            self.free(at);
            return error::NOT_LINKED;
        }
        self.system.next_module += 1;
        // Numbers below belong to the modules that are built in.
        let number = 30 + self.system.next_module;
        let name = image.name.clone();
        self.note(|| format!("module {number}, {name}, at {at:X}"));
        self.system.modules.push(Some(Module {
            number,
            name: image.name,
            at,
            size: image.size,
            entry: image.entry.wrapping_add(at),
            gp: image.gp.wrapping_add(at),
            asked: Asked::Nobody,
        }));
        number
    }

    /// Connects all calls into other libraries in a stretch of code.
    fn connect(&mut self, at: u32, bytes: u32) -> Result<(), String> {
        let end = at + bytes;
        let mut place = at;
        while place + 20 < end {
            if self.read32(place) != IMPORTS || self.read32(place + 4) != 0 {
                place += 4;
                continue;
            }
            let version = self.read16(place + 8);
            let name = self.stretch(place + 12, 8).to_vec();
            let length = name.iter().position(|b| *b == 0).unwrap_or(8);
            let name = String::from_utf8_lossy(&name[..length]).into_owned();
            let library = self
                .system
                .libraries
                .iter()
                .find(|l| l.name == name && l.version >> 8 == version >> 8)
                .map(|l| l.functions.clone());
            let own = number_of(&name);
            if library.is_none() && own.is_none() {
                return Err(name);
            }
            place += 20;
            while place < end && self.read32(place) == RETURN {
                let number = self.read32(place + 4) & 0xFFFF;
                match (&library, own) {
                    (Some(functions), _) => {
                        if let Some(function) = functions.get(number as usize) {
                            // A jump, with nothing in its delay slot.
                            self.write32(place, 2 << 26 | function >> 2 & 0x03FF_FFFF);
                            self.write32(place + 4, 0);
                        }
                    }
                    (_, Some(own)) => self.write32(place, CALL | own << 16 | number),
                    _ => {}
                }
                place += 8;
            }
        }
        Ok(())
    }

    fn module(&mut self, number: u32) -> Option<&mut Module> {
        let modules = &mut self.system.modules;
        modules.iter_mut().flatten().find(|m| m.number == number)
    }

    /// Runs a module's start in a thread of its own. `arguments` are texts that end with a
    /// zero each.
    pub(crate) fn start_module(
        &mut self,
        number: u32,
        path: &str,
        arguments: &[u8],
        asked: Asked,
    ) -> u32 {
        let Some(module) = self.module(number) else {
            return error::NO_MODULE;
        };
        module.asked = asked;
        let (entry, gp) = (module.entry, module.gp);
        let thread = self.new_thread([0, 0, entry, STACK, PRIORITY]);
        if thread as i32 <= 0 {
            return thread;
        }
        let mut texts = path.as_bytes().to_vec();
        texts.push(0);
        texts.extend(arguments.iter().take(1024));
        if texts.last() != Some(&0) {
            texts.push(0);
        }
        self.start_thread(thread, 0, Some(&texts));
        let Some(Some(state)) = self.system.threads.get_mut(thread as usize) else {
            return error::NO_THREAD;
        };
        state.module = Some(number);
        // The list of the texts goes below them.
        let first = state.cpu.r[A0 + 1];
        let mut list = vec![first];
        for (i, pair) in texts.windows(2).enumerate() {
            if pair[0] == 0 {
                list.push(first + i as u32 + 1);
            }
        }
        let place = (first - (list.len() as u32 + 1) * 4) & !7;
        state.cpu.r[A0] = list.len() as u32;
        state.cpu.r[A0 + 1] = place;
        state.cpu.r[SP] = place - 32;
        state.cpu.r[GP] = gp;
        state.cpu.r[super::cpu::RA] = back_to(back::MODULE);
        list.push(0);
        for (i, value) in list.iter().enumerate() {
            self.write32(place + i as u32 * 4, *value);
        }
        number
    }

    /// The start of a module came to its end.
    pub(crate) fn module_started(&mut self) {
        let result = self.cpu.r[V0];
        let own = self.system.running.unwrap_or(0);
        let thread = self.system.threads.get(own).and_then(Option::as_ref);
        let number = thread.and_then(|thread| thread.module).unwrap_or(0);
        self.exit_thread(true);
        let Some(module) = self.module(number) else {
            return;
        };
        let asked = std::mem::replace(&mut module.asked, Asked::Nobody);
        // One is the answer of modules that have done their work and may go.
        if result & 3 == 1 {
            self.unload(number);
        }
        match asked {
            Asked::Nobody => {}
            Asked::Main => self.tell_main_of_module(number, result),
            Asked::Thread(thread, to) => {
                if to != 0 {
                    self.write32(to, result);
                }
                self.go_on(thread, number);
            }
        }
    }

    pub(crate) fn unload(&mut self, number: u32) -> u32 {
        let modules = &mut self.system.modules;
        let place = modules
            .iter()
            .position(|m| m.as_ref().is_some_and(|m| m.number == number));
        let Some(module) = place.and_then(|place| modules.remove(place)) else {
            return error::NO_MODULE;
        };
        let range = module.at..module.at + module.size;
        self.system.libraries.retain(|l| !range.contains(&l.at));
        self.free(module.at);
        number
    }

    pub(crate) fn module_named(&self, name: &str) -> Option<u32> {
        let mut modules = self.system.modules.iter().flatten();
        modules.find(|m| m.name == name).map(|m| m.number)
    }

    /// The whole file of a module on the disc.
    pub(crate) fn read_file(&mut self, path: &str) -> Option<Vec<u8>> {
        let disc = self.disc.as_mut()?;
        let file = disc.find(path)?;
        (file.size as usize <= super::MEMORY * 2).then(|| disc.read(file))
    }

    /// The library that loads modules, as modules call it.
    pub(crate) fn module_call(&mut self, function: u32, [a, b, c, d]: [u32; 4]) -> Option<u32> {
        Some(match function {
            5..=7 => {
                let path = self.text(a);
                let Some(data) = self.read_file(&path) else {
                    self.note(|| format!("no module {path}"));
                    return Some(error::NO_FILE);
                };
                let number = self.load_module(&data, (function == 5).then_some(b));
                if function != 7 || number as i32 <= 0 {
                    return Some(number);
                }
                return self.start_and_wait(number, &path, [b, c, d]);
            }
            8 => {
                let (path, result) = (self.text(b), self.argument(4));
                return self.start_and_wait(a, &path, [c, d, result]);
            }
            9 | 10 => {
                let data = self.stretch(a, super::MEMORY as u32).to_vec();
                self.load_module(&data, (function == 9).then_some(b))
            }
            // Checks of files that are locked to one console: there are none here, and nothing
            // is unlocked.
            12..=14 => 0,
            _ => {
                self.note(|| format!("module function {function}: {a:X} {b:X} {c:X} {d:X}"));
                0
            }
        })
    }

    fn start_and_wait(&mut self, number: u32, path: &str, about: [u32; 3]) -> Option<u32> {
        let [length, texts, result] = about;
        let texts = self.stretch(texts, length).to_vec();
        let own = self.system.running?;
        let asked = Asked::Thread(own, result);
        let started = self.start_module(number, path, &texts, asked);
        if started as i32 <= 0 {
            return Some(started);
        }
        self.wait_for(super::system::Wait::Module(number));
        None
    }
}
