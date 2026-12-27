use std::time::Duration;

use smithay::{
    desktop::Window,
    utils::{Logical, Point, Rectangle},
};

use euphony_ui::style::pace;

use crate::config::{MOTION_PATIENCE, MOTION_SPEED};

const REST: f64 = 0.4;
const REST_SHARE: f64 = 0.0004;

#[derive(Default)]
pub struct Motions(Vec<Motion>);

struct Motion {
    window: Window,
    glide: Glide,
    goal: Rectangle<i32, Logical>,
    begun: Duration,
    size_before: (i32, i32),
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Spring {
    value: f64,
    speed: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    sides: [Spring; 4],
    at: Duration,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Slide {
    spring: Spring,
    at: Duration,
}

impl Spring {
    fn advance(&mut self, goal: f64, time: f64) {
        let eager = MOTION_SPEED * f64::from(pace());
        let decay = (-eager * time).exp();
        let gap = self.value - goal;
        let pull = (self.speed + eager * gap) * time;
        self.value = goal + (gap + pull) * decay;
        self.speed = (self.speed - eager * pull) * decay;
    }

    fn arrived(&self, goal: f64, rest: f64) -> bool {
        (self.value - goal).abs() < rest && self.speed.abs() < rest * MOTION_SPEED
    }
}

impl Slide {
    pub fn starting(at: Duration) -> Self {
        Self {
            spring: Spring::default(),
            at,
        }
    }

    pub fn value(&self) -> f64 {
        self.spring.value
    }

    pub fn at(&self) -> Duration {
        self.at
    }

    pub fn wake(&mut self, now: Duration) {
        if self.spring.speed == 0.0 {
            self.at = now;
        }
    }

    pub fn shift(&mut self, by: f64) {
        self.spring.value += by;
    }

    pub fn jump(&mut self, value: f64) {
        self.spring = Spring { value, speed: 0.0 };
    }

    pub fn rests_at(&self, goal: f64) -> bool {
        self.spring
            == Spring {
                value: goal,
                speed: 0.0,
            }
    }

    pub fn advance(&mut self, goal: f64, now: Duration) {
        let time = now.saturating_sub(self.at).as_secs_f64();
        self.at = self.at.max(now);
        self.spring.advance(goal, time);
        if self.spring.arrived(goal, REST_SHARE) {
            self.jump(goal);
        }
    }
}

impl Glide {
    pub fn new(rect: Rectangle<i32, Logical>, at: Duration) -> Self {
        Self {
            sides: sides(rect).map(|value| Spring { value, speed: 0.0 }),
            at,
        }
    }

    pub fn wake(&mut self, now: Duration) {
        self.at = now;
    }

    pub fn advance(&mut self, goal: Rectangle<i32, Logical>, now: Duration) {
        let time = now.saturating_sub(self.at).as_secs_f64();
        self.at = self.at.max(now);
        for (side, goal) in self.sides.iter_mut().zip(sides(goal)) {
            side.advance(goal, time);
        }
    }

    pub fn arrived(&self, goal: Rectangle<i32, Logical>) -> bool {
        self.sides
            .iter()
            .zip(sides(goal))
            .all(|(side, goal)| side.arrived(goal, REST))
    }

    pub fn rect(&self) -> Rectangle<f64, Logical> {
        let [x, y, width, height] = self.sides.map(|side| side.value);
        Rectangle::new((x, y).into(), (width.max(1.0), height.max(1.0)).into())
    }
}

fn sides(rect: Rectangle<i32, Logical>) -> [f64; 4] {
    [rect.loc.x, rect.loc.y, rect.size.w, rect.size.h].map(f64::from)
}

impl Motions {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn forget(&mut self, window: &Window) {
        self.0.retain(|motion| &motion.window != window);
    }

    pub fn rect(&self, window: &Window) -> Option<Rectangle<f64, Logical>> {
        self.0
            .iter()
            .find(|motion| &motion.window == window)
            .map(|motion| motion.glide.rect())
    }

    pub fn begin(
        &mut self,
        window: &Window,
        from: Rectangle<i32, Logical>,
        goal: Rectangle<i32, Logical>,
        now: Duration,
    ) {
        let mut glide = Glide::new(from, now);
        if let Some(index) = self.0.iter().position(|motion| &motion.window == window) {
            let old = self.0.swap_remove(index);
            glide = old.glide;
            glide.advance(old.goal, now);
        }
        self.0.push(Motion {
            window: window.clone(),
            glide,
            goal,
            begun: now,
            size_before: window.geometry().size.into(),
        });
    }

    pub fn carry(&mut self, window: &Window, by: Point<i32, Logical>) {
        for motion in self.0.iter_mut().filter(|motion| &motion.window == window) {
            motion.glide.sides[0].value += f64::from(by.x);
            motion.glide.sides[1].value += f64::from(by.y);
            motion.goal.loc += by;
        }
    }

    pub fn advance(
        &mut self,
        now: Duration,
        real_place: impl Fn(&Window) -> Option<Rectangle<i32, Logical>>,
    ) {
        self.0.retain_mut(|motion| {
            let Some(place) = real_place(&motion.window) else {
                return false;
            };
            let answered = <(i32, i32)>::from(place.size) != motion.size_before;
            if answered || now.saturating_sub(motion.begun) > MOTION_PATIENCE {
                motion.goal = place;
            }
            motion.glide.advance(motion.goal, now);
            motion.goal != place || !motion.glide.arrived(motion.goal)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_micros(6944);

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (width, height).into())
    }

    #[test]
    fn arrives_quickly_without_overshooting() {
        let goal = rect(0, 0, 1920, 1080);
        let mut glide = Glide::new(rect(600, 300, 700, 500), Duration::ZERO);
        let mut now = Duration::ZERO;
        while !glide.arrived(goal) {
            now += FRAME;
            glide.advance(goal, now);
            assert!(glide.sides[0].value >= 0.0 && glide.sides[2].value <= 1920.0);
        }
        assert!(now < Duration::from_millis(600), "{now:?}");
    }

    #[test]
    fn turns_around_midway_without_jumping() {
        let (small, large) = (rect(600, 300, 700, 500), rect(0, 0, 1920, 1080));
        let mut glide = Glide::new(small, Duration::ZERO);
        let mut now = Duration::ZERO;
        let mut biggest = 0.0_f64;
        for frame in 0..200 {
            let before = glide.sides[2].value;
            now += FRAME;
            glide.advance(if frame < 12 { large } else { small }, now);
            let step = (glide.sides[2].value - before).abs();
            if frame == 12 {
                assert!(step <= biggest, "jumped {step} after {biggest}");
            }
            biggest = biggest.max(step);
        }
        assert!(glide.arrived(small));
    }

    #[test]
    fn the_path_does_not_depend_on_the_frame_rate() {
        let goal = rect(0, 0, 1920, 1080);
        let start = Glide::new(rect(600, 300, 700, 500), Duration::ZERO);
        let (mut fine, mut coarse) = (start, start);
        for step in 1..=100 {
            fine.advance(goal, Duration::from_millis(step));
        }
        coarse.advance(goal, Duration::from_millis(100));
        assert!((fine.sides[2].value - coarse.sides[2].value).abs() < 0.001);
    }
}
