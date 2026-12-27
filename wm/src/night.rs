use std::time::Duration;

use smithay::{
    backend::renderer::{
        Color32F,
        element::{Id, Kind, solid::SolidColorRenderElement},
        utils::CommitCounter,
    },
    utils::{Physical, Rectangle, Size},
};

use crate::{
    config::{NIGHT_FALL, NIGHT_LIFT, NIGHT_STEP},
    state::Euphony,
};

pub struct Night {
    on: bool,
    level: f64,
    at: Duration,
    noticed: bool,
    swallowed: Vec<u32>,
    id: Id,
}

impl Default for Night {
    fn default() -> Self {
        Self {
            on: false,
            level: 0.0,
            at: Duration::ZERO,
            noticed: false,
            swallowed: Vec::new(),
            id: Id::new(),
        }
    }
}

impl Night {
    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn is_dark(&self) -> bool {
        self.on && self.level >= 1.0
    }

    pub fn has_just_fallen(&mut self) -> bool {
        let dark = self.is_dark();
        !std::mem::replace(&mut self.noticed, dark) && dark
    }

    pub fn moving(&self) -> bool {
        self.level != f64::from(u8::from(self.on))
    }

    pub fn alpha(&self) -> f32 {
        (self.level * self.level * (3.0 - 2.0 * self.level)) as f32
    }

    pub fn veil(&self, size: Size<i32, Physical>) -> Option<SolidColorRenderElement> {
        let alpha = self.alpha();
        (alpha > 0.0).then(|| {
            SolidColorRenderElement::new(
                self.id.clone(),
                Rectangle::from_size(size),
                CommitCounter::default(),
                Color32F::BLACK * alpha,
                Kind::Unspecified,
            )
        })
    }

    fn turn(&mut self, on: bool, now: Duration) {
        if !self.moving() {
            self.at = now;
        }
        self.on = on;
    }

    pub fn advance(&mut self, now: Duration) {
        let time = now.saturating_sub(self.at).min(NIGHT_STEP).as_secs_f64();
        self.at = self.at.max(now);
        let step = if self.on {
            time / NIGHT_FALL.as_secs_f64()
        } else {
            -time / NIGHT_LIFT.as_secs_f64()
        };
        self.level = (self.level + step).clamp(0.0, 1.0);
    }
}

impl Euphony {
    pub fn fall_asleep(&mut self) {
        if !self.night.on {
            self.night.turn(true, self.clock.now().into());
            self.redraw_all();
        }
    }

    pub fn end_night(&mut self) -> bool {
        self.idle.touched();
        let slept = self.night.on;
        if slept {
            self.night.turn(false, self.clock.now().into());
        }
        slept
    }

    pub fn stir(&mut self) {
        if self.end_night() {
            self.light_screens();
            self.redraw_all();
        }
    }

    pub fn swallows(&mut self, code: u32, pressed: bool) -> bool {
        let slept = self.night.on;
        self.stir();
        if pressed {
            if slept {
                self.night.swallowed.push(code);
            }
            return slept;
        }
        let held = self.night.swallowed.len();
        self.night.swallowed.retain(|other| *other != code);
        self.night.swallowed.len() < held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(night: &mut Night, from: Duration, time: Duration) -> Duration {
        let end = from + time;
        let mut now = from;
        while now < end {
            now += Duration::from_millis(5);
            night.advance(now);
        }
        now
    }

    #[test]
    fn it_turns_around_midway_without_a_jump() {
        let mut night = Night::default();
        night.turn(true, Duration::from_secs(1));
        let now = run(&mut night, Duration::from_secs(1), NIGHT_FALL / 2);
        let before = night.alpha();
        assert!(before > 0.3 && before < 0.7);
        night.turn(false, now);
        assert_eq!(night.alpha(), before);
        run(&mut night, now, NIGHT_LIFT);
        assert!(!night.moving() && night.alpha() == 0.0);
    }

    #[test]
    fn a_slow_screen_does_not_skip_the_fade() {
        let mut night = Night::default();
        night.turn(true, Duration::ZERO);
        run(&mut night, Duration::ZERO, NIGHT_FALL * 2);
        assert!(night.is_dark());
        assert!(night.has_just_fallen() && !night.has_just_fallen());
        night.turn(false, Duration::from_secs(60));
        night.advance(Duration::from_secs(62));
        assert!(night.alpha() > 0.9);
    }
}
