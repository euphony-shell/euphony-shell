use std::f32::consts::TAU;

use crate::{
    config::{MAX_FRAME_STEP, SPRING_DAMPING, SPRING_STIFFNESS},
    style::pace,
};

const SUBSTEP: f32 = 1.0 / 480.0;
const REST: f32 = 0.0005;
const PIXEL_REST: f32 = 0.04;
const FIRST_FRAME: f32 = 1.0 / 144.0;

#[derive(Default)]
pub struct FrameClock(Option<u32>);

impl FrameClock {
    pub fn elapsed(&mut self, time: u32) -> f32 {
        self.0.replace(time).map_or(FIRST_FRAME, |last| {
            (time.wrapping_sub(last) as i32).max(0) as f32 / 1000.0
        })
    }

    pub fn reset(&mut self) {
        self.0 = None;
    }
}

pub struct Spring {
    pub value: f32,
    velocity: f32,
    target: f32,
    stiffness: f32,
    damping: f32,
}

impl Default for Spring {
    fn default() -> Self {
        Self {
            value: 0.0,
            velocity: 0.0,
            target: 0.0,
            stiffness: SPRING_STIFFNESS,
            damping: SPRING_DAMPING,
        }
    }
}

impl Spring {
    pub fn tuned(response: f32, damping: f32) -> Self {
        let mut spring = Self::default();
        spring.retune(response, damping);
        spring
    }

    pub fn retune(&mut self, response: f32, damping: f32) {
        let speed = TAU / response;
        self.stiffness = speed * speed;
        self.damping = 2.0 * speed * damping;
    }

    pub fn jump(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn nudge(&mut self, change: f32) {
        self.value += change;
    }

    pub fn shift(&mut self, change: f32) {
        self.value += change;
        self.target += change;
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    pub fn push(&mut self, velocity: f32) {
        self.velocity += velocity;
    }

    pub fn settled(&self) -> bool {
        self.value == self.target && self.velocity == 0.0
    }

    pub fn rests_at(&self, shown: bool) -> bool {
        self.settled() && self.value == f32::from(shown)
    }

    pub fn step(&mut self, elapsed: f32) {
        self.step_until(elapsed, REST);
    }

    pub fn step_pixels(&mut self, elapsed: f32) {
        self.step_until(elapsed, PIXEL_REST);
    }

    fn step_until(&mut self, elapsed: f32, rest: f32) {
        let mut remaining = elapsed.min(MAX_FRAME_STEP) * pace();
        while remaining > 0.0 {
            let dt = remaining.min(SUBSTEP);
            let force = (self.target - self.value) * self.stiffness - self.velocity * self.damping;
            self.velocity += force * dt;
            self.value += self.velocity * dt;
            remaining -= dt;
        }
        if (self.target - self.value).abs() < rest && self.velocity.abs() < rest * 10.0 {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }
}

#[derive(Default)]
pub struct Glider([Spring; 4]);

impl Glider {
    pub fn frame(&self) -> [f32; 4] {
        std::array::from_fn(|edge| self.0[edge].value)
    }

    pub fn jump(&mut self, frame: [f32; 4]) {
        for (spring, value) in self.0.iter_mut().zip(frame) {
            spring.jump(value);
        }
    }

    pub fn head_to(&mut self, frame: [f32; 4]) {
        for (spring, value) in self.0.iter_mut().zip(frame) {
            spring.set_target(value);
        }
    }

    pub fn shift(&mut self, down: f32) {
        self.0[1].shift(down);
    }

    pub fn step(&mut self, elapsed: f32) {
        for spring in &mut self.0 {
            spring.step_pixels(elapsed);
        }
    }

    pub fn settled(&self) -> bool {
        self.0.iter().all(Spring::settled)
    }
}

pub struct Ramp {
    pub value: f32,
    target: f32,
    seconds: f32,
}

impl Ramp {
    pub fn new(seconds: f32) -> Self {
        Self {
            value: 0.0,
            target: 1.0,
            seconds,
        }
    }

    pub fn head_to(&mut self, target: f32, seconds: f32) {
        self.target = target;
        self.seconds = seconds;
    }

    pub fn settled(&self) -> bool {
        self.value == self.target
    }

    pub fn step(&mut self, elapsed: f32) {
        let change = elapsed.min(MAX_FRAME_STEP / 2.0) * pace() / self.seconds;
        self.value += (self.target - self.value).clamp(-change, change);
    }
}

pub fn fade(progress: f32) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
    progress * progress * (3.0 - 2.0 * progress)
}

pub fn glide(progress: f32) -> f32 {
    let leaning = 1.0 - (1.0 - progress.clamp(0.0, 1.0)).powf(1.8);
    fade(leaning)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glide_starts_and_ends_gently() {
        assert_eq!((glide(-1.0), glide(0.0), glide(1.0)), (0.0, 0.0, 1.0));
        assert!(glide(0.05) < 0.03 && glide(0.95) > 0.99);
        assert!((0..100).all(|i| glide(i as f32 / 100.0) < glide((i + 1) as f32 / 100.0)));
    }

    #[test]
    fn a_push_swells_once_and_returns() {
        let mut spring = Spring::default();
        spring.push(crate::config::SWELL_PUSH);
        let mut peak = 0.0_f32;
        for _ in 0..200 {
            spring.step(1.0 / 144.0);
            peak = peak.max(spring.value);
        }
        assert!(peak > 0.7 && peak < 1.3);
        assert!(spring.settled() && spring.value == 0.0);
    }

    #[test]
    fn ramp_arrives_and_reverses() {
        let mut ramp = Ramp::new(0.5);
        for _ in 0..80 {
            ramp.step(1.0 / 144.0);
        }
        assert!(ramp.settled() && ramp.value == 1.0);
        ramp.head_to(0.0, 0.1);
        for _ in 0..20 {
            ramp.step(1.0 / 144.0);
        }
        assert!(ramp.settled() && ramp.value == 0.0);
    }

    #[test]
    fn settles_with_little_overshoot() {
        let mut spring = Spring::default();
        spring.set_target(1.0);
        let mut peak = 0.0_f32;
        let mut frames = 0;
        while !spring.settled() {
            spring.step(1.0 / 144.0);
            peak = peak.max(spring.value);
            frames += 1;
            assert!(frames < 144);
        }
        assert!(peak < 1.02);
    }

    #[test]
    fn frames_glide_and_stop_soon() {
        let mut glider = Glider::default();
        glider.jump([0.0, 0.0, 100.0, 50.0]);
        glider.head_to([400.0, 30.0, 100.0, 60.0]);
        glider.shift(10.0);
        assert_eq!(glider.frame(), [0.0, 10.0, 100.0, 50.0]);
        let mut frames = 0;
        while !glider.settled() {
            glider.step(1.0 / 144.0);
            frames += 1;
            assert!(frames < 100);
        }
        assert_eq!(glider.frame(), [400.0, 40.0, 100.0, 60.0]);
    }

    #[test]
    fn can_reverse_midway() {
        let mut spring = Spring::default();
        spring.set_target(1.0);
        for _ in 0..10 {
            spring.step(1.0 / 144.0);
        }
        let before = spring.value;
        spring.set_target(0.0);
        spring.step(1.0 / 144.0);
        assert!((spring.value - before).abs() < 0.1);
        for _ in 0..144 {
            spring.step(1.0 / 144.0);
        }
        assert!(spring.settled());
        assert_eq!(spring.value, 0.0);
    }
}
