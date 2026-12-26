//! Dialogs that the system shows over the program's picture: saved games and messages, and
//! what all dialogs have in common. `keyboard.rs` has others.
//!
//! A program starts one, and asks for its state and calls its update for every picture until it
//! is done. What the player does is taken from the pad in the update. Everything that decides
//! what comes next is in the state; the pictures of it are not, and go over what is on the
//! screen, never into video memory.
//!
//! There is one dialog at a time. What the functions return, and how long a dialog stays after
//! the last press of a button, is from the same calls in PPSSPP.

use super::dates::date;
use super::keyboard::FIRST_REPEAT;
use super::savedata::{mode, result, Request};
use super::{errors, Dialog, Kernel};
use crate::console::{Console, HIGH, WIDE};
use crate::cpu::reg;
use crate::overlay::{Overlay, DARK, LIGHT, LINE_HIGH, WHITE};

pub mod step {
    pub const NONE: u32 = 0;
    pub const BEGINS: u32 = 1;
    pub const RUNS: u32 = 2;
    pub const IS_DONE: u32 = 3;
    pub const ENDS: u32 = 4;
}

/// What a dialog shows.
mod page {
    /// Nothing yet, or nothing at all.
    pub const NONE: u32 = 0;
    pub const LIST: u32 = 1;
    /// A question with yes and no.
    pub const QUESTION: u32 = 2;
    /// Why something is not possible. The result is in the first of the values.
    pub const NOTICE: u32 = 3;
    /// It goes away. The result is in the first of the values.
    pub const CLOSES: u32 = 4;
}

/// Updates between the press of a button and the end. With a quick press, the button is not
/// down any more when the program looks at it again.
const SAVEDATA_CLOSES: u32 = 12;
pub const MESSAGE_CLOSES: u32 = 13;

/// Which of its values says that this is the dialog that was started last.
const IS_LATEST: usize = 3;

pub mod button {
    pub const UP: u32 = 0x10;
    pub const RIGHT: u32 = 0x20;
    pub const DOWN: u32 = 0x40;
    pub const LEFT: u32 = 0x80;
    pub const CIRCLE: u32 = 0x2000;
    pub const CROSS: u32 = 0x4000;
}

/// Where a list begins.
mod focus {
    pub const LAST: u32 = 2;
    pub const LATEST: u32 = 3;
    pub const OLDEST: u32 = 4;
    pub const FIRST_DATA: u32 = 5;
    pub const LAST_DATA: u32 = 6;
    pub const FIRST_EMPTY: u32 = 7;
    pub const LAST_EMPTY: u32 = 8;
}

/// Of the options of a message.
const HAS_YES_AND_NO: u32 = 0x10;
const HAS_OK: u32 = 0x20;
const HAS_NO_WAY_BACK: u32 = 0x80;
const BEGINS_WITH_NO: u32 = 0x100;
/// The structure with a place for the answer. Old programs have a smaller one.
const HAS_ANSWER: u32 = 580;

/// What the player says to a message.
mod answer {
    pub const YES: u32 = 1;
    pub const NO: u32 = 2;
    pub const BACK: u32 = 3;
}

/// Rows of a list that fit on the screen.
const ROWS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    Nothing,
    Accept,
    Back,
    Up,
    Down,
    Side,
}

/// A dialog of the kernel.
pub type Which = fn(&mut Kernel) -> &mut Dialog;

fn savedata(kernel: &mut Kernel) -> &mut Dialog {
    &mut kernel.savedata
}

fn message(kernel: &mut Kernel) -> &mut Dialog {
    &mut kernel.message
}

impl Kernel {
    fn dialogs(&mut self) -> [&mut Dialog; 4] {
        [
            &mut self.savedata,
            &mut self.message,
            &mut self.keyboard,
            &mut self.missing,
        ]
    }
}

impl Dialog {
    /// It goes away after so many updates.
    pub fn closes_after(&mut self, updates: u32) {
        self.page = page::CLOSES;
        self.left = updates;
    }

    pub fn is_closing(&self) -> bool {
        self.page == page::CLOSES
    }

    /// Counts one update. Whether that was the last one.
    pub fn is_closed_now(&mut self) -> bool {
        self.left = self.left.saturating_sub(1);
        self.left == 0
    }
}

/// Starts a dialog, if there is none.
pub fn start(c: &mut Console, which: Which) -> Result<(), u32> {
    let kernel = &mut c.kernel;
    // One that was shut down does not count, even if nobody has asked for its state since.
    let is_there = |dialog: &Dialog| !matches!(dialog.status, step::NONE | step::ENDS);
    if kernel.dialogs().into_iter().any(|dialog| is_there(dialog)) {
        return Err(errors::DIALOG_BUSY);
    }
    for dialog in kernel.dialogs() {
        *dialog = Dialog::default();
    }
    *which(kernel) = Dialog {
        status: step::BEGINS,
        parameters: c.cpu.r[reg::A0],
        left: 2,
        // What is held down now does not count.
        pressed: u32::MAX,
        values: [0, 0, 0, 1],
        ..Dialog::default()
    };
    Ok(())
}

/// The dialog, if it is the one that was started last.
pub fn latest(c: &mut Console, which: Which) -> Result<&mut Dialog, u32> {
    let dialog = which(&mut c.kernel);
    if dialog.values[IS_LATEST] == 0 {
        return Err(errors::OTHER_DIALOG);
    }
    Ok(dialog)
}

pub fn end(c: &mut Console, which: Which) -> u32 {
    match latest(c, which) {
        Ok(dialog) if dialog.status == step::IS_DONE => {
            dialog.status = step::ENDS;
            0
        }
        Ok(_) => errors::DIALOG_BUSY,
        Err(error) => error,
    }
}

/// The state goes on by one each time that the program asks for it.
pub fn ask(c: &mut Console, which: Which) -> u32 {
    let dialog = match latest(c, which) {
        Ok(dialog) => dialog,
        Err(error) => return error,
    };
    let now = dialog.status;
    dialog.status = match now {
        step::BEGINS => step::RUNS,
        step::ENDS => step::NONE,
        _ => now,
    };
    now
}

/// A new press of a button, if there is one.
fn press(dialog: &mut Dialog, pad: u32, cross_accepts: bool) -> Press {
    let new = pad & !dialog.pressed;
    dialog.pressed = pad;
    let (accept, back) = if cross_accepts {
        (button::CROSS, button::CIRCLE)
    } else {
        (button::CIRCLE, button::CROSS)
    };
    let is_new = |buttons: u32| new & buttons != 0;
    if is_new(accept) {
        Press::Accept
    } else if is_new(back) {
        Press::Back
    } else if is_new(button::UP) {
        Press::Up
    } else if is_new(button::DOWN) {
        Press::Down
    } else if is_new(button::LEFT | button::RIGHT) {
        Press::Side
    } else {
        Press::Nothing
    }
}

/// Whether the program wants the cross for yes.
pub fn cross_accepts(c: &Console, parameters: u32) -> bool {
    c.read_word(parameters.wrapping_add(8)) == 1
}

/// Brings the numbers of a damaged state back to where they can be. Others stay as they are.
pub fn after_loading(kernel: &mut Kernel) {
    for dialog in kernel.dialogs() {
        dialog.page = dialog.page.min(page::CLOSES);
        // The keyboard counts in it until a held key repeats.
        dialog.left = dialog.left.min(MESSAGE_CLOSES.max(FIRST_REPEAT));
        let goes_on = matches!(dialog.status, step::BEGINS | step::RUNS);
        if goes_on && matches!(dialog.page, page::NONE | page::CLOSES) {
            // What comes next comes after some more updates.
            dialog.left = dialog.left.max(1);
        }
    }
}

// Saved games.

pub fn start_savedata(c: &mut Console) -> u32 {
    start(c, savedata).err().unwrap_or(0)
}

pub fn savedata_state(c: &mut Console) -> u32 {
    ask(c, savedata)
}

pub fn end_savedata(c: &mut Console) -> u32 {
    end(c, savedata)
}

pub fn update_savedata(c: &mut Console) -> u32 {
    match latest(c, savedata) {
        Ok(dialog) if dialog.status == step::RUNS => {}
        other => return other.err().unwrap_or(0),
    }
    let request = c.savedata_request();
    if c.kernel.savedata.left > 0 {
        c.kernel.savedata.left -= 1;
        if c.kernel.savedata.left == 0 {
            match c.kernel.savedata.page {
                page::CLOSES => c.finish_savedata(c.kernel.savedata.values[0]),
                _ => c.open_savedata(&request),
            }
        }
        return 0;
    }
    c.check_list(&request);
    let accepts = cross_accepts(c, c.kernel.savedata.parameters);
    let pad = c.kernel.pad[0];
    match press(&mut c.kernel.savedata, pad, accepts) {
        Press::Nothing => {}
        press => c.answer_savedata(&request, press),
    }
    0
}

impl Console {
    fn finish_savedata(&mut self, result: u32) {
        let parameters = self.kernel.savedata.parameters;
        self.kernel.savedata.status = step::IS_DONE;
        self.kernel.savedata.page = page::NONE;
        self.say(&format!("Savedata: {result:#x}"));
        self.write_word(parameters.wrapping_add(28), result);
    }

    /// The player has said what is to be done, and it is done.
    fn close_savedata(&mut self, result: u32) {
        let dialog = &mut self.kernel.savedata;
        dialog.page = page::CLOSES;
        dialog.values[0] = result;
        dialog.left = SAVEDATA_CLOSES;
    }

    fn notice_savedata(&mut self, result: u32) {
        self.kernel.savedata.page = page::NOTICE;
        self.kernel.savedata.values[0] = result;
    }

    /// The first page, or everything at once if the player is not to be asked.
    fn open_savedata(&mut self, request: &Request) {
        self.say(&format!("Savedata in mode {}", request.mode));
        let has_save = self.has_save(request, &request.save);
        match request.mode {
            mode::LIST_LOAD | mode::LIST_SAVE | mode::LIST_DELETE | mode::DELETE_ALL => {
                if self.listed(request).is_empty() {
                    self.notice_savedata(no_data(request.mode));
                } else {
                    self.kernel.savedata.page = page::LIST;
                    self.kernel.savedata.chosen = self.first_chosen(request);
                }
            }
            mode::LOAD | mode::DELETE if !has_save => self.notice_savedata(no_data(request.mode)),
            mode::LOAD | mode::SAVE | mode::DELETE => self.question_savedata(request, has_save),
            _ => {
                let result = self.do_savedata(request);
                self.finish_savedata(result);
            }
        }
    }

    /// Nothing is lost by a player who only presses the same button again.
    fn question_savedata(&mut self, request: &Request, has_save: bool) {
        self.kernel.savedata.page = page::QUESTION;
        self.kernel.savedata.says_yes = match request.mode {
            mode::LOAD | mode::LIST_LOAD => true,
            mode::SAVE | mode::LIST_SAVE => !has_save,
            _ => false,
        };
    }

    /// The memory stick is not in a state, so after loading one a list can be shorter.
    fn check_list(&mut self, request: &Request) {
        let is_single = matches!(request.mode, mode::LOAD | mode::SAVE | mode::DELETE);
        if is_single || !matches!(self.kernel.savedata.page, page::LIST | page::QUESTION) {
            return;
        }
        let count = self.listed(request).len() as u32;
        if count == 0 {
            self.notice_savedata(no_data(request.mode));
        } else if self.kernel.savedata.chosen >= count {
            self.kernel.savedata.chosen = count - 1;
            // The question was about another one.
            self.kernel.savedata.page = page::LIST;
        }
    }

    /// What a list shows. New saves can go to places that are empty.
    fn listed(&self, request: &Request) -> Vec<String> {
        self.savedata_names(request, request.mode != mode::LIST_SAVE)
    }

    fn first_chosen(&mut self, request: &Request) -> u32 {
        let names = self.listed(request);
        let mut times = Vec::with_capacity(names.len());
        for name in &names {
            let time = self.about_save(request, name).map(|(_, time)| time);
            times.push(time);
        }
        let numbers = || (0..times.len()).filter(|&i| times[i].is_some());
        let empty = |i: &usize| times[*i].is_none();
        let chosen = match self.read_word(request.at.wrapping_add(1480)) {
            focus::LAST => times.len().checked_sub(1),
            focus::LATEST => numbers().max_by_key(|&i| times[i]),
            focus::OLDEST => numbers().min_by_key(|&i| times[i]),
            focus::FIRST_DATA => numbers().next(),
            focus::LAST_DATA => numbers().next_back(),
            focus::FIRST_EMPTY => (0..times.len()).find(empty),
            focus::LAST_EMPTY => (0..times.len()).rfind(empty),
            _ => None,
        };
        chosen.unwrap_or(0) as u32
    }

    /// The save that a question is about.
    fn chosen_save(&self, request: &Request) -> String {
        if matches!(request.mode, mode::LOAD | mode::SAVE | mode::DELETE) {
            return request.save.clone();
        }
        let mut names = self.listed(request);
        let chosen = self.kernel.savedata.chosen as usize;
        if chosen < names.len() {
            names.swap_remove(chosen)
        } else {
            String::new()
        }
    }

    fn answer_savedata(&mut self, request: &Request, press: Press) {
        let is_list = !matches!(request.mode, mode::LOAD | mode::SAVE | mode::DELETE);
        match (self.kernel.savedata.page, press) {
            (page::LIST, Press::Up | Press::Down) => {
                let count = self.listed(request).len().max(1) as u32;
                let by = if press == Press::Up { count - 1 } else { 1 };
                let dialog = &mut self.kernel.savedata;
                dialog.chosen = (dialog.chosen.min(count - 1) + by) % count;
            }
            (page::LIST, Press::Accept) => {
                let save = self.chosen_save(request);
                let has_save = self.has_save(request, &save);
                if request.mode == mode::LIST_LOAD || (request.mode == mode::LIST_SAVE && !has_save)
                {
                    self.act_on_save(request, &save);
                } else {
                    self.question_savedata(request, has_save);
                }
            }
            (page::LIST, Press::Back) => self.close_savedata(result::CANCELLED),
            (page::QUESTION, Press::Side) => {
                let dialog = &mut self.kernel.savedata;
                dialog.says_yes = !dialog.says_yes;
            }
            (page::QUESTION, Press::Accept) if self.kernel.savedata.says_yes => {
                let save = self.chosen_save(request);
                self.act_on_save(request, &save);
            }
            (page::QUESTION, Press::Accept | Press::Back) if is_list => {
                self.kernel.savedata.page = page::LIST;
            }
            (page::QUESTION, Press::Accept | Press::Back) => {
                self.close_savedata(result::CANCELLED);
            }
            (page::NOTICE, Press::Back) => {
                let result = self.kernel.savedata.values[0];
                self.close_savedata(result);
            }
            _ => {}
        }
    }

    fn act_on_save(&mut self, request: &Request, save: &str) {
        self.tell_chosen(request, save);
        let result = match request.mode {
            mode::LOAD | mode::LIST_LOAD => self.load_game(request, save),
            mode::SAVE | mode::LIST_SAVE => self.save_game(request, save),
            _ if self.delete_save(request, save) => result::DONE,
            _ => result::DELETE_NO_DATA,
        };
        if result == result::DONE {
            self.close_savedata(result);
        } else {
            self.notice_savedata(result);
        }
    }
}

fn no_data(mode: u32) -> u32 {
    match mode {
        mode::LOAD | mode::LIST_LOAD => result::LOAD_NO_DATA,
        _ => result::DELETE_NO_DATA,
    }
}

// Messages.

/// The options of a message. Old programs have something else in their place.
fn options(c: &Console, parameters: u32) -> u32 {
    if c.read_word(parameters) >= HAS_ANSWER {
        c.read_word(parameters.wrapping_add(572))
    } else {
        0
    }
}

pub fn start_message(c: &mut Console) -> u32 {
    let parameters = c.a(0);
    if let Err(error) = start(c, message) {
        return error;
    }
    let options = options(c, parameters);
    c.kernel.message.says_yes = options & BEGINS_WITH_NO == 0;
    let text = c.read_text(parameters.wrapping_add(60), 512);
    c.say(&format!("Message: {text}"));
    0
}

pub fn message_state(c: &mut Console) -> u32 {
    ask(c, message)
}

pub fn end_message(c: &mut Console) -> u32 {
    end(c, message)
}

/// The program takes it away. Nobody has answered.
pub fn abort_message(c: &mut Console) -> u32 {
    let dialog = match latest(c, message) {
        Ok(dialog) => dialog,
        Err(error) => return error,
    };
    if matches!(dialog.status, step::BEGINS | step::RUNS) && dialog.page != page::CLOSES {
        close_message(dialog, 0);
    }
    0
}

fn close_message(dialog: &mut Dialog, answer: u32) {
    dialog.values[0] = answer;
    dialog.closes_after(MESSAGE_CLOSES);
}

fn finish_message(c: &mut Console) {
    let dialog = &mut c.kernel.message;
    dialog.status = step::IS_DONE;
    let (parameters, answer) = (dialog.parameters, dialog.values[0]);
    c.write_word(parameters.wrapping_add(28), 0);
    if c.read_word(parameters) >= HAS_ANSWER {
        c.write_word(parameters.wrapping_add(576), answer);
    }
}

pub fn update_message(c: &mut Console) -> u32 {
    let dialog = match latest(c, message) {
        Ok(dialog) if dialog.status == step::RUNS => dialog,
        other => return other.err().unwrap_or(0),
    };
    if dialog.is_closing() {
        if dialog.is_closed_now() {
            finish_message(c);
        }
        return 0;
    }
    let parameters = dialog.parameters;
    let (pad, accepts) = (c.kernel.pad[0], cross_accepts(c, parameters));
    let options = options(c, parameters);
    let is_question = options & HAS_YES_AND_NO != 0;
    let dialog = &mut c.kernel.message;
    match press(dialog, pad, accepts) {
        Press::Side if is_question => dialog.says_yes = !dialog.says_yes,
        Press::Accept if is_question && !dialog.says_yes => close_message(dialog, answer::NO),
        Press::Accept if is_question || options & HAS_OK != 0 => {
            close_message(dialog, answer::YES);
        }
        Press::Back if options & HAS_NO_WAY_BACK == 0 => close_message(dialog, answer::BACK),
        _ => {}
    }
    0
}

// Pictures of them.

fn notice(result: u32) -> &'static str {
    match result {
        result::LOAD_NO_DATA | result::DELETE_NO_DATA => "There is no saved data.",
        result::LOAD_NO_FILE => "The saved data is not complete.",
        result::LOAD_BROKEN => "The saved data cannot be read. It is damaged or encrypted.",
        _ => "The data could not be saved.",
    }
}

impl Console {
    /// Draws the dialog that is there over the picture.
    pub fn show_dialogs(&mut self) {
        // Drawing borrows it, and the saved games.
        let mut picture = std::mem::take(&mut self.picture);
        let is_there = |dialog: &Dialog| dialog.status == step::RUNS && dialog.page != page::CLOSES;
        if is_there(&self.kernel.savedata) && self.kernel.savedata.page != page::NONE {
            let request = self.savedata_request();
            let mut overlay = Overlay::new(&mut picture, WIDE, HIGH);
            self.show_savedata(&request, &mut overlay);
        }
        if is_there(&self.kernel.message) {
            let parameters = self.kernel.message.parameters;
            let mut overlay = Overlay::new(&mut picture, WIDE, HIGH);
            let text = if self.read_word(parameters.wrapping_add(52)) == 0 {
                format!("Error {:08X}", self.read_word(parameters.wrapping_add(56)))
            } else {
                self.read_text(parameters.wrapping_add(60), 512)
            };
            let options = options(self, parameters);
            let is_question = options & HAS_YES_AND_NO != 0;
            let says_yes = self.kernel.message.says_yes;
            overlay.message(&text, is_question.then_some(says_yes));
            overlay.hints(
                cross_accepts(self, parameters),
                options & (HAS_YES_AND_NO | HAS_OK) != 0,
            );
        }
        if is_there(&self.kernel.keyboard) {
            self.show_keyboard(&mut Overlay::new(&mut picture, WIDE, HIGH));
        }
        if is_there(&self.kernel.missing) {
            let mut overlay = Overlay::new(&mut picture, WIDE, HIGH);
            overlay.message("This function of the system is not available here.", None);
            overlay.hints(cross_accepts(self, self.kernel.missing.parameters), false);
        }
        self.picture = picture;
    }

    fn show_savedata(&mut self, request: &Request, overlay: &mut Overlay<'_>) {
        let dialog = self.kernel.savedata;
        let accepts = cross_accepts(self, dialog.parameters);
        match dialog.page {
            page::LIST => self.show_list(request, overlay),
            page::QUESTION => {
                let save = self.chosen_save(request);
                let question = match request.mode {
                    mode::LOAD | mode::LIST_LOAD => "Load this data?",
                    mode::SAVE | mode::LIST_SAVE if self.has_save(request, &save) => {
                        "Save over this data?"
                    }
                    mode::SAVE | mode::LIST_SAVE => "Save?",
                    _ => "Delete this data?",
                };
                let about = self.about_save(request, &save);
                let text = match about {
                    Some((sfo, time)) => {
                        format!("{question}\n\n{}\n{}", sfo.name, time_text(time))
                    }
                    None => question.to_owned(),
                };
                overlay.message(&text, Some(dialog.says_yes));
            }
            _ => overlay.message(notice(dialog.values[0]), None),
        }
        overlay.hints(accepts, dialog.page != page::NOTICE);
    }

    fn show_list(&mut self, request: &Request, overlay: &mut Overlay<'_>) {
        overlay.darken(0, HIGH);
        let title = match request.mode {
            mode::LIST_LOAD => "Load",
            mode::LIST_SAVE => "Save",
            _ => "Delete",
        };
        overlay.text(16, 8, WIDE - 32, WHITE, title);
        let names = self.listed(request);
        let chosen = self.kernel.savedata.chosen as usize;
        let first = chosen
            .saturating_sub(ROWS / 2)
            .min(names.len().saturating_sub(ROWS));
        for (row, name) in names.iter().enumerate().skip(first).take(ROWS) {
            let top = 32 + (row - first) * (2 * LINE_HIGH + 6);
            if row == chosen {
                overlay.bar(top - 2, 2 * LINE_HIGH + 4);
            }
            let color = if row == chosen { WHITE } else { LIGHT };
            let (head, rest) = match self.about_save(request, name) {
                Some((sfo, time)) => {
                    let line = sfo.detail.lines().next().unwrap_or("").to_owned();
                    let head = if sfo.name.is_empty() {
                        sfo.title
                    } else {
                        sfo.name
                    };
                    (head, format!("{}   {line}", time_text(time)))
                }
                None if self.has_save(request, name) => (name.clone(), "Damaged".to_owned()),
                None => ("New data".to_owned(), String::new()),
            };
            overlay.text(24, top, WIDE - 48, color, &head);
            let color = if row == chosen { LIGHT } else { DARK };
            overlay.text(24, top + LINE_HIGH, WIDE - 48, color, &rest);
        }
        let count = format!("{}/{}", chosen + 1, names.len());
        overlay.text(WIDE - 64, 8, 48, LIGHT, &count);
    }
}

fn time_text(seconds: u64) -> String {
    let date = date(seconds, 0);
    let [year, month, day, hour, minute] =
        [0, 2, 4, 6, 8].map(|i| u16::from_le_bytes([date[i], date[i + 1]]));
    format!("{year}-{month:02}-{day:02} {hour:02}:{minute:02}")
}
