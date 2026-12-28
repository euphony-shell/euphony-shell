use std::time::{Duration, Instant};

use cosmic_text::Weight;

use super::{clear, ink, paced, unit};
use crate::{
    config::{
        LOCK_FREE_MISSES, LOCK_PAUSES,
        lock_motion::{COUNT, COUNT_ROOM},
    },
    sheet::Sheet,
    spring::Spring,
    text::Align,
};

pub(super) const WORDS: &str = "Try again in";
const UNIT: &str = "s";
const GAP: f32 = 4.0;
const ROLL: f32 = 8.0;

pub(super) struct Pause {
    misses: usize,
    until: Option<Instant>,
    left: u64,
    before: u64,
    turned: Spring,
    digits: Spring,
}

fn length(misses: usize) -> Option<Duration> {
    let index = misses.checked_sub(LOCK_FREE_MISSES + 1)?;
    LOCK_PAUSES.get(index).or(LOCK_PAUSES.last()).copied()
}

fn digits(number: u64) -> f32 {
    number.to_string().len() as f32
}

impl Pause {
    pub fn new() -> Self {
        let mut pause = Self {
            misses: 0,
            until: None,
            left: 0,
            before: 0,
            turned: paced(COUNT),
            digits: paced(COUNT_ROOM),
        };
        pause.turned.jump(1.0);
        pause
    }

    pub fn miss(&mut self, now: Instant) {
        self.misses += 1;
        if let Some(length) = length(self.misses) {
            self.until = Some(now + length);
            self.left = length.as_secs();
            self.turned.jump(1.0);
            self.digits.jump(digits(self.left));
        }
    }

    pub fn is_on(&self) -> bool {
        self.until.is_some()
    }

    pub fn next(&self, now: Instant) -> Option<Duration> {
        let left = self.until?.saturating_duration_since(now);
        Some(left.saturating_sub(Duration::from_secs(self.left.saturating_sub(1))))
    }

    pub fn count(&mut self, now: Instant) {
        let Some(until) = self.until else {
            return;
        };
        let left = until.saturating_duration_since(now);
        if left.is_zero() {
            self.until = None;
            return;
        }
        let left = left.as_millis().div_ceil(1000).max(1) as u64;
        if left != self.left {
            self.before = std::mem::replace(&mut self.left, left);
            self.turned.jump(0.0);
            self.turned.set_target(1.0);
            self.digits.set_target(digits(left));
        }
    }

    pub fn springs(&self) -> [&Spring; 2] {
        [&self.turned, &self.digits]
    }

    pub fn springs_mut(&mut self) -> [&mut Spring; 2] {
        [&mut self.turned, &mut self.digits]
    }

    pub fn draw(&self, sheet: &mut Sheet, (x, y): (f32, f32), scale: f32, shown: f32) {
        let look = ink(14.0 * scale, Weight::MEDIUM, Align::Center);
        let gap = GAP * scale;
        let words = sheet.width(WORDS, look);
        let number = sheet.width("0", look) * self.digits.value;
        let unit_wide = sheet.width(UNIT, look);
        let left = x - (words + number + unit_wide + gap * 2.0) / 2.0;
        sheet.text(WORDS, (left + words / 2.0, y), look, shown);
        let middle = left + words + gap + number / 2.0;
        let turned = unit(&self.turned) * 2.0;
        for (number, share, way) in [
            (self.before, 1.0 - turned, -1.0),
            (self.left, turned - 1.0, 1.0),
        ] {
            let share = clear(share);
            if share > 0.0 {
                let at = (middle, y + way * ROLL * (1.0 - share) * scale);
                sheet.text(&number.to_string(), at, look, shown * share);
            }
        }
        let end = left + words + number + gap * 2.0 + unit_wide / 2.0;
        sheet.text(UNIT, (end, y), look, shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pause_grows_and_never_becomes_a_lock() {
        let mut pause = Pause::new();
        let mut now = Instant::now();
        let mut waits = Vec::new();
        for _ in 0..40 {
            pause.miss(now);
            let mut seconds = 0;
            while let Some(next) = pause.next(now) {
                assert_eq!(next, Duration::from_secs(1));
                now += next;
                pause.count(now);
                seconds += 1;
            }
            waits.push(seconds);
        }
        assert_eq!(waits[..8], [0, 0, 0, 0, 5, 15, 30, 30]);
        assert_eq!(waits.iter().max(), Some(&30));
        assert!(!pause.is_on());
    }

    #[test]
    fn a_late_look_does_not_make_it_longer() {
        let mut pause = Pause::new();
        let now = Instant::now();
        (0..5).for_each(|_| pause.miss(now));
        pause.count(now + Duration::from_millis(2500));
        assert_eq!((pause.left, pause.before), (3, 5));
        let next = pause.next(now + Duration::from_millis(2500));
        assert_eq!(next, Some(Duration::from_millis(500)));
        pause.count(now + Duration::from_secs(9));
        assert!(!pause.is_on() && pause.next(now).is_none());
    }
}
