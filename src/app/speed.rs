//! How fast agy writes now.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const SPAN: Duration = Duration::from_secs(3);

#[derive(Debug, Default)]
pub struct Speed {
    started: Option<Instant>,
    recent: VecDeque<(Instant, usize)>,
}

impl Speed {
    pub fn add(&mut self, text: &str) {
        let now = Instant::now();
        self.forget(now);
        if self.recent.is_empty() {
            self.started = Some(now);
        }
        self.recent.push_back((now, text.chars().count()));
    }

    fn forget(&mut self, now: Instant) {
        while (self.recent.front()).is_some_and(|(t, _)| now.duration_since(*t) > SPAN) {
            self.recent.pop_front();
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Tokens per second. agy only reports the exact number at the end, so this counts four
    /// characters as one token. None while nothing is written.
    pub fn per_second(&self) -> Option<f32> {
        let now = Instant::now();
        let recent = self.recent.iter();
        let chars: usize = recent
            .filter(|(t, _)| now.duration_since(*t) <= SPAN)
            .map(|(_, n)| n)
            .sum();
        let time = now.duration_since(self.started?).clamp(SPAN / 3, SPAN);
        (chars > 0).then_some(chars as f32 / 4.0 / time.as_secs_f32())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_what_was_written_just_now() {
        let mut speed = Speed::default();
        assert_eq!(speed.per_second(), None);
        speed.add(&"x".repeat(400));
        let now = speed.per_second().unwrap();
        assert!((90.0..=100.0).contains(&now), "{now}");
        let old = Instant::now().checked_sub(SPAN * 2).unwrap();
        speed.recent[0].0 = old;
        assert_eq!(speed.per_second(), None);
    }
}
