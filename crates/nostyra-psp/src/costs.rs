//! What the pictures of a game take, for the tools that measure.

use std::fmt::{self, Display, Formatter};

use crate::clock::MICROSECOND;
use crate::console::Console;
use crate::profile::Unit;
use crate::renderer::Work;
use crate::system::status;

/// Everything that was counted up to now.
#[derive(Clone, Default)]
pub struct Costs {
    pub work: Work,
    /// Milliseconds.
    pub lists: f64,
    pub show: f64,
    /// For drawing on the machine's own thread, and for waiting until others have drawn.
    pub waited: f64,
    pub busy: u64,
    pub idle: u64,
    pub calls: u64,
    pub instructions: u64,
    pub misses: u64,
}

/// The costs of one picture, on average.
pub struct Average(Costs, f64);

impl Costs {
    pub fn since(&self, before: &Self, pictures: u32) -> Average {
        Average(self.minus(before), f64::from(pictures.max(1)))
    }

    pub fn minus(&self, before: &Self) -> Self {
        let (now, then) = (self, before);
        Self {
            work: Work {
                passes: now.work.passes - then.work.passes,
                vertices: now.work.vertices - then.work.vertices,
                faces: now.work.faces - then.work.faces,
                dots: now.work.dots - then.work.dots,
                vertex_time: now.work.vertex_time - then.work.vertex_time,
                dot_time: now.work.dot_time - then.work.dot_time,
            },
            lists: now.lists - then.lists,
            show: now.show - then.show,
            waited: now.waited - then.waited,
            busy: now.busy - then.busy,
            idle: now.idle - then.idle,
            calls: now.calls - then.calls,
            instructions: now.instructions - then.instructions,
            misses: now.misses - then.misses,
        }
    }
}

impl Display for Average {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Self(costs, count) = self;
        let per = |value: u64| value as f64 / count;
        let work = &costs.work;
        writeln!(
            f,
            "        busy {:.0}% of the time, {:.2}M instructions, {:.0} calls, {:.0} misses",
            100.0 * costs.busy as f64 / (costs.busy + costs.idle).max(1) as f64,
            per(costs.instructions) / 1e6,
            per(costs.calls),
            per(costs.misses),
        )?;
        writeln!(
            f,
            "        {:.1} passes, {:.0} vertices, {:.0} faces, {:.0}k dots",
            per(work.passes),
            per(work.vertices),
            per(work.faces),
            per(work.dots) / 1e3,
        )?;
        write!(
            f,
            "        lists {:.2} ms, vertices {:.2} ms, dots {:.2} ms, show {:.2} ms, \
             waited {:.2} ms",
            costs.lists / count,
            work.vertex_time / count,
            work.dot_time / count,
            costs.show / count,
            costs.waited / count,
        )
    }
}

impl Console {
    pub fn costs(&self) -> Costs {
        let profile = &self.bus.profile;
        Costs {
            work: self.bus.ge.renderer.work(),
            lists: profile.time[Unit::Lists as usize],
            show: profile.time[Unit::Show as usize],
            waited: self.bus.ge.renderer.waited,
            busy: profile.busy,
            idle: profile.idle,
            calls: profile.calls,
            instructions: profile.instructions,
            misses: self.bus.misses,
        }
    }

    /// Where the program is, for those who look for mistakes.
    pub fn describe(&self) -> String {
        let mut text = format!(
            "at {} us, {} MHz, frame {:x?}, last miss {:08x}\n",
            self.clock / MICROSECOND,
            self.kernel.megahertz[0],
            self.kernel.frame,
            self.bus.last_miss,
        );
        for (number, thread) in self.kernel.threads.iter().enumerate() {
            if thread.uid == 0 {
                continue;
            }
            let is_current = number == self.kernel.current as usize;
            let cpu = if is_current { &self.cpu } else { &thread.cpu };
            let name = String::from_utf8_lossy(&thread.name);
            let state = match thread.status {
                status::READY if is_current => "runs",
                status::READY => "ready",
                status::WAITING => "waits",
                _ => "ended",
            };
            text += &format!(
                "  {:x} {:24} {state:5} priority {:x} pc {:08x} ra {:08x} waits for {} {:x} {:x?}\n",
                thread.uid,
                name.trim_end_matches('\0'),
                thread.priority,
                cpu.pc,
                cpu.r[31],
                thread.wait.kind,
                thread.wait.object,
                thread.wait.wanted,
            );
        }
        text
    }

    #[cfg(feature = "profile")]
    pub fn kinds(&self) -> String {
        let names = crate::op::NAMES;
        let profile = &self.bus.profile;
        let all = profile.instructions.max(1) as f64;
        let mut kinds: Vec<_> = profile.kinds.iter().zip(names).collect();
        kinds.sort_unstable_by(|a, b| b.cmp(a));
        let mut text = String::new();
        for (count, name) in kinds.iter().take(50) {
            text += &format!("{name} {:.1}%  ", **count as f64 * 100.0 / all);
        }
        let mut pairs: Vec<_> = profile.pairs.iter().enumerate().collect();
        pairs.sort_unstable_by(|a, b| b.1.cmp(a.1));
        text += "\n";
        for (pair, count) in pairs.iter().take(70) {
            let (a, b) = (names[pair / 256], names[pair % 256]);
            text += &format!("{a} {b} {:.2}%  ", **count as f64 * 100.0 / all);
        }
        text
    }
}
