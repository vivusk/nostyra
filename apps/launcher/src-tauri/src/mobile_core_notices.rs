//! What a core tells the player while a game runs. The native screens ask for a notice after
//! every frame, so a text that a core repeats is shown at most once every 5 seconds.

use std::time::{Duration, Instant};

const REPEAT_AFTER: Duration = Duration::from_secs(5);

/// The texts of the last 5 seconds, and when each was shown.
#[derive(Default)]
pub struct CoreNotices(Vec<(String, Instant)>);

impl CoreNotices {
    /// The new ones of `messages` as one notice.
    pub fn notice(&mut self, messages: Vec<String>, now: Instant) -> Option<String> {
        self.0
            .retain(|(_, shown)| now.duration_since(*shown) < REPEAT_AFTER);
        let mut new = Vec::new();
        for text in messages {
            if !text.is_empty() && self.0.iter().all(|(shown, _)| *shown != text) {
                self.0.push((text.clone(), now));
                new.push(text);
            }
        }
        (!new.is_empty()).then(|| new.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_text_waits_five_seconds() {
        let mut notices = CoreNotices::default();
        let start = Instant::now();
        let mut notice = |texts: &[&str], seconds| {
            let texts = texts.iter().map(|&text| text.to_owned()).collect();
            notices.notice(texts, start + Duration::from_secs(seconds))
        };
        assert_eq!(notice(&[], 0), None);
        assert_eq!(
            notice(&["encrypted", "full"], 0).unwrap(),
            "encrypted\nfull"
        );
        // By turns, too, and it ends for a caller that asks until there is nothing.
        assert_eq!(notice(&["encrypted"], 1), None);
        assert_eq!(notice(&["full", "", "disc 2"], 4).unwrap(), "disc 2");
        assert_eq!(notice(&["encrypted"], 5).unwrap(), "encrypted");
        assert_eq!(notice(&["encrypted", "disc 2"], 8), None);
    }
}
