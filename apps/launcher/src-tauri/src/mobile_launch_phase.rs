//! Defer native completion until the launch result is known.

#[derive(Default)]
pub(crate) enum LaunchPhase {
    #[default]
    Launching,
    Started,
    EndedEarly(PlayTime),
}

pub(crate) type PlayTime = (i64, i64);

impl LaunchPhase {
    pub(crate) fn started(&mut self) -> Option<PlayTime> {
        match std::mem::replace(self, Self::Started) {
            Self::EndedEarly(time) => Some(time),
            _ => None,
        }
    }

    pub(crate) fn finished(&mut self, time: PlayTime) -> Option<PlayTime> {
        match self {
            Self::Launching => {
                *self = Self::EndedEarly(time);
                None
            }
            Self::Started => Some(time),
            Self::EndedEarly(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIME: PlayTime = (100, 3);

    #[test]
    fn regular_completion() {
        let mut launch = LaunchPhase::default();
        assert_eq!(launch.started(), None);
        assert_eq!(launch.finished(TIME), Some(TIME));
    }

    #[test]
    fn early_completion_waits_for_success() {
        let mut launch = LaunchPhase::default();
        assert_eq!(launch.finished(TIME), None);
        assert_eq!(launch.finished((200, 7)), None);
        assert_eq!(launch.started(), Some(TIME));
    }

    #[test]
    fn failed_launch_discards_early_completion() {
        let mut active = Some(LaunchPhase::default());
        assert_eq!(active.as_mut().unwrap().finished(TIME), None);
        let failed_launch = active.take();
        assert!(matches!(failed_launch, Some(LaunchPhase::EndedEarly(TIME))));
        assert!(active.is_none());
    }
}
