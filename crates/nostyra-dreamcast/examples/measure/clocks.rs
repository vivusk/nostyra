//! Where a frame ran and how fast the processors were, as Linux and Android tell it. Between
//! frames these choose slower processors and lower clocks, which looks like a slow program.

use std::fs;

/// Processors that share one clock.
struct Group {
    name: String,
    clock_file: String,
    processors: Vec<usize>,
}

pub struct Clocks {
    groups: Vec<Group>,
}

/// After one frame: the group that the program's own thread was on, and all clocks in MHz.
pub struct Sample {
    group: Option<usize>,
    clocks: Vec<f64>,
}

impl Clocks {
    /// No groups where the system does not tell.
    pub fn open() -> Self {
        let folder = "/sys/devices/system/cpu/cpufreq";
        let mut groups: Vec<Group> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path().display().to_string();
                let processors = fs::read_to_string(format!("{path}/related_cpus")).ok()?;
                let mut processors: Vec<usize> = processors
                    .split_whitespace()
                    .filter_map(|number| number.parse().ok())
                    .collect();
                processors.sort_unstable();
                let (first, last) = (processors.first()?, processors.last()?);
                Some(Group {
                    name: format!("cpu{first}-{last}"),
                    clock_file: format!("{path}/scaling_cur_freq"),
                    processors,
                })
            })
            .collect();
        groups.sort_by(|a, b| a.processors.cmp(&b.processors));
        Self { groups }
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    pub fn sample(&self) -> Sample {
        let stat = fs::read_to_string("/proc/thread-self/stat").unwrap_or_default();
        // The name, in parentheses, can hold spaces. Field 39 is the processor, 3 comes next.
        let processor = stat
            .rsplit(')')
            .next()
            .and_then(|rest| rest.split_whitespace().nth(36))
            .and_then(|number| number.parse::<usize>().ok());
        let clock = |group: &Group| {
            let text = fs::read_to_string(&group.clock_file).unwrap_or_default();
            text.trim().parse().unwrap_or(0.0) / 1000.0
        };
        Sample {
            group: self
                .groups
                .iter()
                .position(|group| processor.is_some_and(|own| group.processors.contains(&own))),
            clocks: self.groups.iter().map(clock).collect(),
        }
    }

    /// For each group: how many of these frames the own thread was on it, its average clock
    /// in them, and its average clock in all frames.
    pub fn describe<'a>(&self, samples: impl Iterator<Item = &'a Sample>) -> String {
        let samples: Vec<&Sample> = samples.collect();
        let average = |clocks: Vec<f64>| {
            clocks.iter().fold(0.0, |sum, clock| sum + clock) / clocks.len().max(1) as f64
        };
        let parts = self.groups.iter().enumerate().map(|(i, group)| {
            let own = samples.iter().filter(|sample| sample.group == Some(i));
            let own: Vec<f64> = own.map(|sample| sample.clocks[i]).collect();
            let all = average(samples.iter().map(|sample| sample.clocks[i]).collect());
            let share = 100 * own.len() / samples.len().max(1);
            let own = average(own);
            format!(
                "{} {share:3}% at {own:4.0} (in all frames {all:4.0} MHz)",
                group.name
            )
        });
        parts.collect::<Vec<_>>().join(", ")
    }
}
