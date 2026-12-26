//! A thread that draws for the RDP, with the same pipeline as without it.
//!
//! It has a copy of RAM of its own, so the two threads never touch the same memory. Pages
//! that a command needs go along with it. What is drawn is only in the copy at first; the
//! page is marked as away, and whoever touches that part of it in RAM has it brought back
//! before. That waits for just the commands that drew there. The time that the commands take on the
//! console is known without drawing them, from [`Outline`]. So the machine does the same
//! things at the same time, wherever the pictures are made.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::memory::{mark, pieces, Ram, PAGE, PAGES};
use crate::rdp_outline::{Area, Needs, Outline};
use crate::rdp_pipeline::{length, Pipeline};
use crate::vi::{Line, Screen, Vi};

/// Cycles of the RCP that make a packet large enough to send.
const ENOUGH: u64 = 8000;
/// Then the other side has to wait.
const LONGEST_QUEUE: usize = 256;
/// So long the machine waits without going to sleep. A phone chooses the clock of a processor by
/// how busy it is. With the work shared by two, and one of them asleep, it halves the clock,
/// and two threads are slower than one. Longer than what a picture takes at a playable speed.
const AWAKE: Duration = Duration::from_millis(50);
/// The bytes of a page and its hidden bits.
const SENT_PAGE: usize = PAGE + PAGE / 2;
/// Pages that are brought back at once, because programs read on.
const RUN: usize = 16;

enum Step {
    /// A page as it is in RAM now, except for the parts that the helper has drawn on.
    Page(usize, [Span; 2]),
    /// So many words of commands.
    Words(usize),
}

#[derive(Default)]
struct Packet {
    /// The settings to go on with.
    pipeline: Option<Box<Pipeline>>,
    steps: Vec<Step>,
    words: Vec<u64>,
    pages: Vec<u8>,
    /// The settings are wanted back afterwards.
    is_last: bool,
}

struct Request {
    pages: Vec<usize>,
    /// Lines of the picture on the screen that the helper is to draw.
    screen: Option<(Screen, Range<usize>)>,
    /// The packet that has to be done before.
    after: u64,
}

/// What lies between the two threads.
#[derive(Default)]
struct Desk {
    queue: VecDeque<Packet>,
    /// Used packets, for their room.
    empty: Vec<Packet>,
    /// How many packets are drawn, and the time it took.
    done: u64,
    drawing: Duration,
    request: Option<Request>,
    answer: Option<Vec<u8>>,
    lines: Option<Vec<u32>>,
    pipeline: Option<Box<Pipeline>>,
    helper_waits: bool,
    machine_waits: bool,
    is_closing: bool,
    has_ended: bool,
}

#[derive(Default)]
struct Shared {
    desk: Mutex<Desk>,
    for_helper: Condvar,
    for_machine: Condvar,
    /// Changes whenever there may be something for the machine.
    news: AtomicU64,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until the helper has something.
    fn wait_for<T>(&self, mut look: impl FnMut(&mut Desk) -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            let news = self.news.load(Ordering::Acquire);
            let mut desk = self.desk();
            if let Some(found) = look(&mut desk) {
                return found;
            }
            assert!(!desk.has_ended, "the drawing thread has failed");
            if start.elapsed() < AWAKE {
                drop(desk);
                while self.news.load(Ordering::Acquire) == news && start.elapsed() < AWAKE {
                    (0..64).for_each(|_| std::hint::spin_loop());
                    // The helper may need this very processor.
                    std::thread::yield_now();
                }
            } else {
                desk.machine_waits = true;
                desk = self
                    .for_machine
                    .wait(desk)
                    .unwrap_or_else(PoisonError::into_inner);
                desk.machine_waits = false;
            }
        }
    }

    fn tell_machine(&self, desk: &Desk) {
        self.news.fetch_add(1, Ordering::Release);
        if desk.machine_waits {
            self.for_machine.notify_one();
        }
    }
}

/// Tells the machine that nobody draws any more, also after a panic.
struct End<'a>(&'a Shared);

impl Drop for End<'_> {
    fn drop(&mut self) {
        let mut desk = self.0.desk();
        desk.has_ended = true;
        self.0.tell_machine(&desk);
    }
}

fn help(shared: &Shared) {
    let _end = End(shared);
    let mut ram = Ram::new();
    let mut pipeline = Box::new(Pipeline::new());
    let mut lines = Box::new([Line::BLACK, Line::BLACK, Line::BLACK]);
    let mut desk = shared.desk();
    while !desk.is_closing {
        let done = desk.done;
        if let Some(request) = desk.request.take_if(|request| request.after <= done) {
            // Before all that is still to be drawn, because the machine stands still.
            drop(desk);
            let mut bytes = Vec::with_capacity(request.pages.len() * SENT_PAGE);
            for page in request.pages {
                put_page(&ram, page, &mut bytes);
            }
            desk = shared.desk();
            desk.answer = Some(bytes);
            shared.tell_machine(&desk);
            if let Some((screen, rows)) = request.screen {
                drop(desk);
                let mut pixels = vec![0; rows.len() * screen.place.shown];
                screen.draw(rows, &ram, &mut lines, &mut pixels, screen.place.shown);
                desk = shared.desk();
                desk.lines = Some(pixels);
                shared.tell_machine(&desk);
            }
        } else if let Some(mut packet) = desk.queue.pop_front() {
            drop(desk);
            let start = Instant::now();
            packet.draw(&mut pipeline, &mut ram);
            let time = start.elapsed();
            let result = packet
                .is_last
                .then(|| std::mem::replace(&mut pipeline, Box::new(Pipeline::new())));
            packet.clear();
            desk = shared.desk();
            desk.empty.push(packet);
            desk.done += 1;
            desk.drawing += time;
            if result.is_some() {
                desk.pipeline = result;
            }
            shared.tell_machine(&desk);
        } else {
            desk.helper_waits = true;
            desk = shared
                .for_helper
                .wait(desk)
                .unwrap_or_else(PoisonError::into_inner);
            desk.helper_waits = false;
        }
    }
}

fn put_page(ram: &Ram, page: usize, bytes: &mut Vec<u8>) {
    let at = page * PAGE;
    bytes.extend_from_slice(&ram.bytes[at..at + PAGE]);
    bytes.extend_from_slice(&ram.hidden[at / 2..(at + PAGE) / 2]);
}

/// Takes a part of a page over.
fn take_page(ram: &mut Ram, page: usize, bytes: &[u8; SENT_PAGE], part: Range<usize>) {
    let at = page * PAGE;
    let (visible, hidden) = bytes.split_at(PAGE);
    let half = part.start / 2..part.end / 2;
    ram.bytes[at + part.start..at + part.end].copy_from_slice(&visible[part]);
    ram.hidden[at / 2 + half.start..at / 2 + half.end].copy_from_slice(&hidden[half]);
}

impl Packet {
    fn draw(&mut self, pipeline: &mut Box<Pipeline>, ram: &mut Ram) {
        if let Some(new) = self.pipeline.take() {
            *pipeline = new;
        }
        let mut pages = self.pages.as_chunks::<SENT_PAGE>().0.iter();
        let mut words = &self.words[..];
        for step in &self.steps {
            match step {
                Step::Page(page, drawn) => {
                    if let Some(bytes) = pages.next() {
                        let mut from = 0;
                        for span in drawn.iter().filter(|span| !span.is_empty()) {
                            take_page(ram, *page, bytes, from..span.from.into());
                            from = span.to.into();
                        }
                        take_page(ram, *page, bytes, from..PAGE);
                    }
                }
                Step::Words(count) => {
                    let (mut commands, rest) = words.split_at(*count);
                    words = rest;
                    while let Some(first) = commands.first() {
                        let (command, rest) = commands.split_at(length(*first));
                        pipeline.command(command, ram);
                        commands = rest;
                    }
                }
            }
        }
    }

    fn clear(&mut self) {
        self.steps.clear();
        self.words.clear();
        self.pages.clear();
        self.is_last = false;
    }

    fn add_page(&mut self, page: usize, drawn: [Span; 2], ram: &Ram) {
        put_page(ram, page, &mut self.pages);
        self.steps.push(Step::Page(page, drawn));
    }

    fn add_command(&mut self, words: &[u64]) {
        self.words.extend_from_slice(words);
        if let Some(Step::Words(count)) = self.steps.last_mut() {
            *count += words.len();
        } else {
            self.steps.push(Step::Words(words.len()));
        }
    }
}

/// Some bytes of a page that the helper has drawn on. They begin and end at multiples of eight.
#[derive(Clone, Copy)]
struct Span {
    /// The last packet that does.
    by: u64,
    from: u16,
    to: u16,
}

impl Span {
    const EMPTY: Self = Self {
        by: 0,
        from: 0,
        to: 0,
    };

    fn is_empty(&self) -> bool {
        self.to == 0
    }

    fn range(&self) -> Range<usize> {
        self.from.into()..self.to.into()
    }

    /// Both, and what is in between.
    fn and(&self, other: &Self) -> Self {
        Self {
            by: self.by.max(other.by),
            from: self.from.min(other.from),
            to: self.to.max(other.to),
        }
    }

    /// The bytes between the two. Negative if they lie on each other.
    fn gap(&self, other: &Self) -> i32 {
        i32::from(self.from.max(other.from)) - i32::from(self.to.min(other.to))
    }

    fn touches(&self, bytes: &Range<usize>) -> bool {
        let start = bytes.start % PAGE;
        start < self.to.into() && start + bytes.len() > self.from.into()
    }
}

/// What the helper has drawn on a page since it was brought back. A page can hold the end of
/// one picture and the beginning of the next. Programs use the room between the two.
#[derive(Clone, Copy)]
struct Drawn {
    /// The last packet that brings the page.
    sent: u64,
    /// In order. The second one is empty if there is only one.
    spans: [Span; 2],
}

impl Drawn {
    const NOTHING: Self = Self {
        sent: 0,
        spans: [Span::EMPTY; 2],
    };

    fn add(&mut self, bytes: &Range<usize>, by: u64) {
        let new = Span {
            by,
            from: (bytes.start % PAGE) as u16 & !7,
            to: ((bytes.end - 1) % PAGE) as u16 / 8 * 8 + 8,
        };
        let [first, second] = self.spans;
        self.spans = if first.is_empty() {
            [new, Span::EMPTY]
        } else if second.is_empty() {
            if first.gap(&new) <= 0 {
                [first.and(&new), Span::EMPTY]
            } else if new.from < first.from {
                [new, first]
            } else {
                [first, new]
            }
        } else {
            let (first, second) = if first.gap(&new) <= second.gap(&new) {
                (first.and(&new), second)
            } else {
                (first, second.and(&new))
            };
            if first.gap(&second) <= 0 {
                [first.and(&second), Span::EMPTY]
            } else {
                [first, second]
            }
        };
    }

    /// The packet that has to be done before these bytes are right. `None` if they are.
    fn after(&self, bytes: &Range<usize>) -> Option<u64> {
        let touched = self.spans.iter().filter(|span| span.touches(bytes));
        touched.map(|span| span.by).max()
    }

    /// The packet after which the helper has all of the page.
    fn last(&self) -> u64 {
        self.sent.max(self.spans[0].by).max(self.spans[1].by)
    }

    /// Whether a part of it is ready after this packet.
    fn is_ready(&self, after: u64) -> bool {
        let mut spans = self.spans.iter();
        spans.any(|span| !span.is_empty() && span.by <= after)
    }

    /// Takes the parts out that are ready.
    fn take(&mut self, after: u64) -> [Span; 2] {
        let [first, second] = self.spans;
        let is_ready = |span: &Span| span.by <= after;
        let (taken, left) = match (is_ready(&first), is_ready(&second)) {
            (true, true) => ([first, second], [Span::EMPTY; 2]),
            (true, false) => ([first, Span::EMPTY], [second, Span::EMPTY]),
            (false, true) => ([second, Span::EMPTY], [first, Span::EMPTY]),
            (false, false) => ([Span::EMPTY; 2], [first, second]),
        };
        self.spans = left;
        taken
    }
}

/// The thread, seen from the machine.
pub struct Helper {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// Not sent yet.
    packet: Packet,
    /// Counted from 1.
    number: u64,
    /// The work in the packet, and in all since the helper got the settings.
    work: u64,
    all_work: u64,
    /// For pages that are away.
    drawn: Box<[Drawn; PAGES]>,
    /// Pages that are on their way back, and after which packet.
    asked: (Vec<usize>, u64),
    /// How often the machine has asked for something, and waited for it.
    pub waits: u64,
    waited: Duration,
    /// Only while the helper has the settings.
    outline: Option<Outline>,
}

impl Helper {
    /// `None` if there can be no other thread.
    pub fn start() -> Option<Self> {
        let shared = Arc::<Shared>::default();
        let theirs = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("n64-rdp".into())
            .spawn(move || help(&theirs))
            .ok()?;
        Some(Self {
            shared,
            thread: Some(thread),
            packet: Packet::default(),
            number: 1,
            work: 0,
            all_work: 0,
            drawn: Box::new([Drawn::NOTHING; PAGES]),
            asked: Default::default(),
            waits: 0,
            waited: Duration::ZERO,
            outline: None,
        })
    }

    /// How long the machine has waited for the helper, and how long that has drawn, since the
    /// last call.
    pub fn take_times(&mut self) -> (Duration, Duration) {
        let drawing = std::mem::take(&mut self.shared.desk().drawing);
        (std::mem::take(&mut self.waited), drawing)
    }

    /// Has a command drawn. `pipeline` is worthless from then on, until [`Self::recall`].
    pub fn command(&mut self, words: &[u64], pipeline: &mut Box<Pipeline>, ram: &mut Ram) -> Needs {
        let outline = match &mut self.outline {
            Some(outline) => outline,
            none => {
                let outline = none.insert(Outline::new(pipeline));
                let new = Box::new(Pipeline::new());
                self.packet.pipeline = Some(std::mem::replace(pipeline, new));
                self.all_work = 0;
                outline
            }
        };
        let needs = outline.command(words);
        for piece in needs.reads.iter().flat_map(Area::pieces) {
            self.lend(piece.start / PAGE, ram);
        }
        for piece in needs.draws.iter().flatten().flat_map(Area::pieces) {
            let page = piece.start / PAGE;
            self.lend(page, ram);
            ram.marks[page] |= mark::AWAY;
            self.drawn[page].add(&piece, self.number);
        }
        self.packet.add_command(words);
        self.work += needs.work;
        self.all_work += needs.work;
        if self.work >= ENOUGH || needs.is_last {
            self.send();
        }
        needs
    }

    /// Sees to it that the helper has all of a page.
    fn lend(&mut self, page: usize, ram: &mut Ram) {
        if ram.marks[page] & mark::COPIED == 0 {
            self.packet.add_page(page, self.drawn[page].spans, ram);
            ram.marks[page] |= mark::COPIED;
            self.drawn[page].sent = self.number;
        }
    }

    fn wait_for<T>(&mut self, look: impl FnMut(&mut Desk) -> Option<T>) -> T {
        let start = Instant::now();
        let found = self.shared.wait_for(look);
        self.waited += start.elapsed();
        found
    }

    fn send(&mut self) {
        let mut empty = self.wait_for(|desk| {
            (desk.queue.len() < LONGEST_QUEUE).then(|| desk.empty.pop().unwrap_or_default())
        });
        std::mem::swap(&mut empty, &mut self.packet);
        let mut desk = self.shared.desk();
        desk.queue.push_back(empty);
        self.tell_helper(desk);
        self.number += 1;
        self.work = 0;
    }

    fn tell_helper(&self, desk: MutexGuard<'_, Desk>) {
        let waits = desk.helper_waits;
        drop(desk);
        if waits {
            self.shared.for_helper.notify_one();
        }
    }

    /// Brings the page of these bytes back if they are away, and those behind it if they are
    /// ready as well.
    pub fn bring_back(&mut self, bytes: Range<usize>, ram: &mut Ram) {
        let page = bytes.start / PAGE;
        let Some(after) = self.drawn[page].after(&bytes) else {
            return;
        };
        let ready = (page..PAGES.min(page + RUN))
            .take_while(|n| ram.marks[*n] & mark::AWAY != 0 && self.drawn[*n].is_ready(after))
            .collect();
        self.ask(ready, after, None);
        self.receive(ram);
    }

    /// Asks for pages that are away, as they are after a packet, and for lines of the screen.
    fn ask(&mut self, pages: Vec<usize>, after: u64, screen: Option<(Screen, Range<usize>)>) {
        let seen = screen.iter().flat_map(|(screen, rows)| {
            let bytes = screen.bytes(rows.clone());
            pieces(bytes.start, bytes.len()).map(|piece| piece.start / PAGE)
        });
        let after = seen
            .map(|page| self.drawn[page].last())
            .fold(after, u64::max);
        if after >= self.number {
            self.send();
        }
        self.waits += 1;
        self.asked = (pages.clone(), after);
        let mut desk = self.shared.desk();
        desk.request = Some(Request {
            pages,
            screen,
            after,
        });
        self.tell_helper(desk);
    }

    fn receive(&mut self, ram: &mut Ram) {
        let bytes = self.wait_for(|desk| desk.answer.take());
        let (pages, after) = &self.asked;
        for (page, bytes) in pages.iter().zip(bytes.as_chunks::<SENT_PAGE>().0) {
            let drawn = &mut self.drawn[*page];
            for span in drawn.take(*after) {
                take_page(ram, *page, bytes, span.range());
            }
            if drawn.spans[0].is_empty() {
                ram.marks[*page] &= !mark::AWAY;
            }
        }
    }

    /// Draws a half of the screen here, and has the helper draw the other one.
    pub fn draw_screen(&mut self, screen: &Screen, vi: &mut Vi, ram: &mut Ram) {
        let half = screen.place.height / 2;
        // Pages that were changed here since would have to get in line behind all commands.
        let theirs = screen.bytes(half..screen.place.height);
        let can_help = pieces(theirs.start, theirs.len()).all(|piece| {
            let page = piece.start / PAGE;
            let start = piece.start % PAGE;
            ram.marks[page] & mark::COPIED != 0
                || self.drawn[page].spans.iter().any(|span| {
                    let part = span.range();
                    part.start <= start && start + piece.len() <= part.end
                })
        });
        let own = if can_help {
            0..half
        } else {
            0..screen.place.height
        };
        let bytes = screen.bytes(own.clone());
        let away = pieces(bytes.start, bytes.len()).filter_map(|piece| {
            let page = piece.start / PAGE;
            let is_away = ram.marks[page] & mark::AWAY != 0;
            let after = is_away.then(|| self.drawn[page].after(&piece))??;
            Some((page, after))
        });
        let (pages, afters): (Vec<usize>, Vec<u64>) = away.unzip();
        let after = afters.into_iter().max().unwrap_or(0);
        if can_help || !pages.is_empty() {
            let rows = can_help.then_some((*screen, half..screen.place.height));
            self.ask(pages, after, rows);
            self.receive(ram);
        }
        vi.draw(screen, own, ram);
        if can_help {
            let lines = self.wait_for(|desk| desk.lines.take());
            vi.put(screen, half, &lines);
        }
    }

    /// Waits for everything, and takes all pages and the settings back.
    pub fn recall(&mut self, pipeline: &mut Box<Pipeline>, ram: &mut Ram) {
        if self.outline.take().is_none() {
            return;
        }
        self.packet.is_last = true;
        self.send();
        *pipeline = self.wait_for(|desk| desk.pipeline.take());
        let work = std::mem::take(&mut pipeline.work);
        debug_assert_eq!(work, self.all_work, "the outline has another idea of time");
        let away = (0..PAGES)
            .filter(|page| ram.marks[*page] & mark::AWAY != 0)
            .collect();
        self.ask(away, self.number - 1, None);
        self.receive(ram);
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let mut desk = self.shared.desk();
        desk.is_closing = true;
        self.tell_helper(desk);
        if let Some(thread) = self.thread.take() {
            // It has failed before if this is an error, and the machine has heard of it.
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives an answer after some time, and says whether the machine was asleep by then.
    fn answer_after(time: Duration) -> bool {
        let shared = Shared::default();
        std::thread::scope(|scope| {
            let helper = scope.spawn(|| {
                std::thread::sleep(time);
                let mut desk = shared.desk();
                desk.answer = Some(vec![1]);
                shared.tell_machine(&desk);
                desk.machine_waits
            });
            assert_eq!(shared.wait_for(|desk| desk.answer.take()), [1]);
            helper.join().unwrap()
        })
    }

    #[test]
    fn the_machine_stays_awake_for_a_short_wait() {
        // More than once, because something else may keep the helper busy.
        assert!((0..10).any(|_| !answer_after(Duration::from_millis(5))));
        assert!(answer_after(AWAKE * 3));
    }

    /// Whether the machine is awake or not, it hears of it when the helper fails.
    #[test]
    fn nobody_waits_for_a_helper_that_has_failed() {
        for time in [Duration::ZERO, AWAKE * 2] {
            let shared = Shared::default();
            let result = std::thread::scope(|scope| {
                scope.spawn(|| {
                    let _end = End(&shared);
                    std::thread::sleep(time);
                });
                let wait = || shared.wait_for(|desk| desk.answer.take());
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(wait))
            });
            assert!(result.is_err());
        }
    }
}
