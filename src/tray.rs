use windows_sys::Win32::UI::Shell::{NIM_ADD, NIM_MODIFY, NOTIFY_ICON_MESSAGE};

pub const ATTEMPT_LIMIT: u8 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registration {
    Stopped,
    Pending(u8),
    Registered,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Startup,
    TaskbarCreated,
    Resume,
    Retry,
}

impl Registration {
    /// None means a stale timer: no Shell call, retry or log entry.
    pub fn attempt(
        self,
        event: Event,
        mut notify: impl FnMut(NOTIFY_ICON_MESSAGE) -> bool,
    ) -> Option<Self> {
        let previous = match (event, self) {
            (Event::Retry, Self::Pending(count)) => count,
            (Event::Retry, _) => return None,
            _ => 0,
        };
        // A resume or a DPI-related TaskbarCreated can leave the old icon intact.
        let commands = if self == Self::Registered {
            [NIM_MODIFY, NIM_ADD]
        } else {
            [NIM_ADD, NIM_MODIFY]
        };
        Some(if commands.into_iter().any(&mut notify) {
            Self::Registered
        } else if previous >= ATTEMPT_LIMIT - 1 {
            Self::Stopped
        } else {
            Self::Pending(previous + 1)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_explorer_recovers_and_ignores_queued_timer_after_success() {
        let state = Registration::Stopped
            .attempt(Event::Startup, |_| false)
            .unwrap();
        assert_eq!(state, Registration::Pending(1));
        let state = state.attempt(Event::Retry, |cmd| cmd == NIM_ADD).unwrap();
        assert_eq!(state, Registration::Registered);
        assert_eq!(state.attempt(Event::Retry, |_| panic!("stale retry")), None);
    }

    #[test]
    fn existing_icon_is_updated_but_a_restarted_shell_gets_a_new_icon() {
        for event in [Event::Resume, Event::TaskbarCreated] {
            for existing in [true, false] {
                let mut calls = Vec::new();
                let next = Registration::Registered.attempt(event, |cmd| {
                    calls.push(cmd);
                    existing || cmd == NIM_ADD
                });
                assert_eq!(next, Some(Registration::Registered));
                if existing {
                    assert_eq!(calls, [NIM_MODIFY]);
                } else {
                    assert_eq!(calls, [NIM_MODIFY, NIM_ADD]);
                }
            }
        }
    }

    #[test]
    fn exhaustion_stops_retries_until_an_external_event() {
        let mut state = Registration::Stopped
            .attempt(Event::Startup, |_| false)
            .unwrap();
        for count in 1..ATTEMPT_LIMIT {
            assert_eq!(state, Registration::Pending(count));
            state = state.attempt(Event::Retry, |_| false).unwrap();
        }
        assert_eq!(state, Registration::Stopped);
        assert_eq!(state.attempt(Event::Retry, |_| panic!("over budget")), None);
        for event in [Event::Resume, Event::TaskbarCreated] {
            let retry = state.attempt(event, |_| false).unwrap();
            assert_eq!(retry, Registration::Pending(1));
            assert_eq!(
                retry.attempt(Event::Retry, |cmd| cmd == NIM_MODIFY),
                Some(Registration::Registered)
            );
        }
    }
}
