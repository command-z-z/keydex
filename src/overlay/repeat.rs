//! Compositor-paced repeats for cursor and wheel movement only.
use crate::session::Key;
use smithay_client_toolkit::seat::keyboard::RepeatInfo;
use std::time::{Duration, Instant};

struct Held {
    key: Key,
    raw: u32,
    next: Instant,
}

#[derive(Default)]
pub(super) struct Repeat {
    timing: Option<(Duration, Duration)>,
    held: Option<Held>,
}

impl Repeat {
    pub(super) fn configure(&mut self, info: RepeatInfo) {
        self.stop();
        self.timing = match info {
            RepeatInfo::Disable => None,
            RepeatInfo::Repeat { delay, rate } => Some((
                Duration::from_millis(delay.into()),
                Duration::from_nanos(1_000_000_000u64.div_ceil(rate.get().min(30).into())),
            )),
        };
    }

    pub(super) fn press(&mut self, key: Key, raw: u32) {
        self.stop();
        if let Some((delay, _)) = self.timing
            && matches!(key, Key::Letter('h' | 'j' | 'k' | 'l') | Key::Arrow(_))
        {
            self.held = Some(Held {
                key,
                raw,
                next: Instant::now() + delay,
            });
        }
    }

    pub(super) fn release(&mut self, raw: u32) {
        if self.held.as_ref().is_some_and(|held| held.raw == raw) {
            self.stop();
        }
    }

    pub(super) fn stop(&mut self) {
        self.held = None;
    }

    pub(super) fn remaining(&self) -> Option<Duration> {
        let next = self.held.as_ref()?.next;
        Some(next.saturating_duration_since(Instant::now()))
    }

    pub(super) fn take_due(&mut self) -> Option<Key> {
        self.take_at(Instant::now())
    }

    fn take_at(&mut self, now: Instant) -> Option<Key> {
        let held = self.held.as_mut()?;
        if now < held.next {
            return None;
        }
        // A slow frame should not cause a burst of stale input.
        let (_, interval) = self.timing?;
        held.next = now + interval;
        Some(held.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Key::{Arrow, Enter, Letter, Space};

    fn enabled(delay: u32, rate: u32) -> Repeat {
        let mut repeat = Repeat::default();
        repeat.configure(RepeatInfo::Repeat {
            delay,
            rate: rate.try_into().unwrap(),
        });
        repeat
    }

    #[test]
    fn only_navigation_keys_repeat_and_a_new_press_resets_the_timer() {
        let mut repeat = enabled(0, 25);
        for key in [Arrow('j'), Letter('h'), Letter('l'), Letter('k')] {
            repeat.press(key, 10);
            assert_eq!(repeat.take_due(), Some(key));
        }
        for key in [Enter, Space, Letter('y'), Letter('g'), Letter('v')] {
            repeat.press(Letter('j'), 10);
            repeat.press(key, 20);
            assert_eq!(repeat.remaining(), None);
        }
    }

    #[test]
    fn release_matches_raw_key_and_stop_preserves_configuration() {
        let mut repeat = enabled(10000, 10);
        repeat.press(Letter('l'), 10);
        repeat.release(11);
        assert!(repeat.remaining().is_some());
        assert_eq!(repeat.take_due(), None);
        repeat.release(10);
        assert!(repeat.remaining().is_none());
        repeat.press(Arrow('k'), 15);
        repeat.stop();
        assert!(repeat.remaining().is_none());
        repeat.press(Arrow('k'), 15);
        assert!(repeat.remaining().is_some());
        repeat.configure(RepeatInfo::Disable);
        assert!(repeat.remaining().is_none());
        repeat.press(Arrow('k'), 15);
        assert!(repeat.remaining().is_none());
    }

    #[test]
    fn delay_and_rate_are_respected_without_catching_up_after_a_stall() {
        for (rate, nanos) in [(10, 100_000_000), (200, 33_333_334)] {
            let mut repeat = enabled(250, rate);
            let before = Instant::now();
            repeat.press(Letter('h'), 1);
            let deadline = repeat.held.as_ref().unwrap().next;
            assert!(deadline >= before + Duration::from_millis(250));
            let resumed = deadline + Duration::from_secs(3);
            assert_eq!(repeat.take_at(resumed), Some(Letter('h')));
            assert_eq!(
                repeat.held.as_ref().unwrap().next,
                resumed + Duration::from_nanos(nanos)
            );
            assert_eq!(repeat.take_at(resumed), None);
        }
    }
}
