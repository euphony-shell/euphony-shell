use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use euphony_ui::{
    config::{SWAY_GLIDE, SWAY_REACH, SWAY_ZOOM},
    spring::Spring,
};
use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::{
    config::{SWAY_MEMORY, SWAY_STEP},
    state::Euphony,
};

pub const DESKTOP: usize = 0;
pub const LOCK: usize = 1;

pub struct Sway {
    at: [Spring; 2],
    lean: [Spring; 2],
    seen: [Cell<Option<Instant>>; 2],
    stepped: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drift {
    pub zoom: f64,
    pub by: (f64, f64),
}

impl Default for Sway {
    fn default() -> Self {
        let (response, damping) = SWAY_GLIDE;
        let glide = || Spring::tuned(response, damping);
        Self {
            at: [glide(), glide()],
            lean: [glide(), glide()],
            seen: Default::default(),
            stepped: None,
        }
    }
}

impl Sway {
    pub fn seen(&self, place: usize) {
        self.seen[place].set(Some(Instant::now()));
    }

    fn is_seen(&self, place: usize) -> bool {
        let seen = self.seen[place].get();
        seen.is_some_and(|seen| seen.elapsed() < SWAY_MEMORY)
    }

    fn rides(&self) -> bool {
        [DESKTOP, LOCK].into_iter().any(|place| {
            let lean = &self.lean[place];
            self.is_seen(place) && (lean.value > 0.0 || lean.target() > 0.0)
        })
    }

    fn advance(&mut self, now: Duration, pointer: Point<f64, Logical>, wanted: [bool; 2]) {
        let elapsed = self.stepped.replace(now);
        let elapsed = elapsed.map_or(0.0, |before| {
            now.saturating_sub(before).min(SWAY_STEP).as_secs_f32()
        });
        for (lean, wanted) in self.lean.iter_mut().zip(wanted) {
            lean.set_target(f32::from(wanted));
        }
        let goals = [pointer.x as f32, pointer.y as f32];
        let rides = self.rides();
        for (at, goal) in self.at.iter_mut().zip(goals) {
            if rides {
                at.set_target(goal);
                at.step_pixels(elapsed);
            } else {
                at.jump(goal);
            }
        }
        for (lean, seen) in self.lean.iter_mut().zip(&self.seen) {
            if seen.get().is_some() {
                lean.step(elapsed);
            } else {
                lean.jump(lean.target());
            }
        }
    }

    pub fn moving(&self) -> bool {
        self.rides()
            && self
                .at
                .iter()
                .chain(&self.lean)
                .any(|spring| !spring.settled())
    }

    pub fn drift(&self, area: Rectangle<i32, Logical>, place: usize) -> Drift {
        let lean = f64::from(self.lean[place].value.clamp(0.0, 1.0));
        let share = |at: f32, start: i32, length: i32| {
            let half = f64::from(length.max(1)) / 2.0;
            ((f64::from(at) - f64::from(start) - half) / half).clamp(-1.0, 1.0)
        };
        let [x, y] = [self.at[0].value, self.at[1].value];
        Drift {
            zoom: 1.0 + (f64::from(SWAY_ZOOM) - 1.0) * lean,
            by: (
                share(x, area.loc.x, area.size.w) * f64::from(SWAY_REACH.0) * lean,
                share(y, area.loc.y, area.size.h) * f64::from(SWAY_REACH.1) * lean,
            ),
        }
    }
}

impl Drift {
    pub fn part(&self, picture: (f64, f64), size: Size<i32, Logical>) -> Rectangle<f64, Logical> {
        let (across, down) = (f64::from(size.w.max(1)), f64::from(size.h.max(1)));
        let scale = (across / picture.0).max(down / picture.1) * self.zoom;
        let seen = (across / scale, down / scale);
        let corner = (
            (picture.0 - seen.0) / 2.0 + self.by.0 / scale,
            (picture.1 - seen.1) / 2.0 + self.by.1 / scale,
        );
        Rectangle::new(corner.into(), seen.into())
    }
}

impl Euphony {
    pub fn advance_sway(&mut self) {
        let pointer = self.pointer_location();
        let now = self.clock.now().into();
        self.sway.advance(now, pointer, self.style.sway);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: (i32, i32) = (1920, 1080);

    fn settle(sway: &mut Sway, pointer: (f64, f64), wanted: [bool; 2]) -> u32 {
        for frame in 0..2000 {
            sway.seen(DESKTOP);
            sway.advance(
                Duration::from_millis(1000 + 7 * u64::from(frame)),
                pointer.into(),
                wanted,
            );
            if !sway.moving() {
                return frame;
            }
        }
        panic!("it never rests");
    }

    #[test]
    fn it_follows_the_pointer_and_never_shows_an_edge() {
        let area = Rectangle::from_size(AREA.into());
        let mut sway = Sway::default();
        settle(&mut sway, (960.0, 540.0), [true, false]);
        assert_eq!(sway.drift(area, DESKTOP).by, (0.0, 0.0));
        for (at, side) in [((0.0, 0.0), -1.0), ((1919.0, 1079.0), 1.0)] {
            sway.stepped = None;
            assert!(settle(&mut sway, at, [true, false]) > 20);
            let drift = sway.drift(area, DESKTOP);
            assert!(drift.by.0 * side > f64::from(SWAY_REACH.0) * 0.99);
            for picture in [(1920.0, 1080.0), (3840.0, 2160.0), (1080.0, 1920.0)] {
                let part = drift.part(picture, AREA.into());
                assert!(part.loc.x >= 0.0 && part.loc.x + part.size.w <= picture.0);
                assert!(part.loc.y >= 0.0 && part.loc.y + part.size.h <= picture.1);
            }
        }
        let still = sway.drift(area, LOCK);
        assert_eq!((still.zoom, still.by), (1.0, (0.0, 0.0)));
    }

    #[test]
    fn a_frame_that_comes_late_does_not_jump() {
        let area = Rectangle::from_size(AREA.into());
        let mut sway = Sway::default();
        settle(&mut sway, (0.0, 0.0), [true, false]);
        let before = sway.drift(area, DESKTOP).by.0;
        sway.advance(Duration::from_secs(60), (1919.0, 0.0).into(), [true, false]);
        let moved = sway.drift(area, DESKTOP).by.0 - before;
        assert!(
            moved > 0.0 && moved < f64::from(SWAY_REACH.0) * 0.4,
            "{moved}"
        );
    }

    #[test]
    fn nobody_watching_means_no_motion() {
        let mut sway = Sway::default();
        sway.advance(Duration::from_secs(1), (5.0, 5.0).into(), [true, true]);
        assert!(!sway.moving());
        sway.advance(Duration::from_secs(2), (900.0, 5.0).into(), [true, true]);
        assert!(!sway.moving() && sway.at[0].value == 900.0);
    }
}
