use std::{f64::consts::TAU, time::Duration};

use smithay::{
    desktop::Window,
    output::Output,
    utils::{IsAlive, Logical, Point, Rectangle, Size},
};

use crate::{
    config::{
        PARALLAX_DELAY, PARALLAX_DIM, PARALLAX_FRONT, PARALLAX_MARGIN, PARALLAX_NEAR,
        PARALLAX_REACH, PARALLAX_SMALLEST,
    },
    motion::Slide,
    state::Euphony,
};

type Rect = Rectangle<f64, Logical>;

#[derive(Default)]
pub struct Recent {
    order: Vec<Window>,
}

pub struct Parallax {
    windows: Vec<Window>,
    chosen: usize,
    turn: Slide,
    aim: f64,
    open: Slide,
    begun: Duration,
    closing: bool,
    pub output: Output,
    area: Rectangle<i32, Logical>,
}

pub struct Card {
    pub window: Window,
    pub rect: Rect,
    pub alpha: f32,
}

impl Recent {
    pub fn used(&mut self, window: &Window) {
        self.forget(window);
        self.order.insert(0, window.clone());
    }

    pub fn latest(&self) -> impl Iterator<Item = &Window> {
        self.order.iter()
    }

    pub fn forget(&mut self, window: &Window) {
        self.order.retain(|other| other != window);
    }
}

fn mix(from: f64, to: f64, share: f64) -> f64 {
    from + (to - from) * share
}

fn orbit(area: Rect, angle: f64, size: Size<f64, Logical>, count: usize) -> (Rect, f64) {
    let depth = (1.0 + angle.cos()) / 2.0;
    let near = depth.powf(PARALLAX_NEAR);
    let crowd = (4.0 / count.max(4) as f64).sqrt();
    let share = mix(PARALLAX_SMALLEST * crowd, PARALLAX_FRONT, near);
    let room = Size::<f64, Logical>::from((area.size.w * share, area.size.h * share));
    let fit = (room.w / size.w.max(1.0))
        .min(room.h / size.h.max(1.0))
        .min(1.0);
    let shown = Size::<f64, Logical>::from((size.w * fit, size.h * fit));
    let free = ((area.size.w - shown.w) / 2.0 - PARALLAX_MARGIN).max(0.0);
    let reach = (area.size.w * PARALLAX_REACH.0).min(free);
    let center = Point::<f64, Logical>::from((
        area.loc.x + area.size.w / 2.0 + angle.sin() * reach,
        area.loc.y + area.size.h * (0.5 + (depth - 0.72) * PARALLAX_REACH.1),
    ));
    (
        Rectangle::new(center - shown.downscale(2.0).to_point(), shown),
        depth,
    )
}

impl Parallax {
    fn step(&mut self, by: i32, now: Duration) {
        let count = self.windows.len();
        self.chosen = (self.chosen as i64 + i64::from(by)).rem_euclid(count as i64) as usize;
        self.turn.wake(now);
        self.aim += f64::from(by);
    }

    fn openness(&self) -> f64 {
        self.open.value().clamp(0.0, 1.0)
    }

    pub fn dim(&self) -> f32 {
        (self.openness() * PARALLAX_DIM) as f32
    }

    pub fn windows(&self) -> &[Window] {
        &self.windows
    }

    pub fn holds(&self, window: &Window) -> bool {
        self.openness() > 0.0 && self.windows.contains(window)
    }

    fn slots(&self) -> Vec<(usize, Rect, f64)> {
        let count = self.windows.len();
        let mut slots: Vec<_> = self
            .windows
            .iter()
            .enumerate()
            .map(|(index, window)| {
                let angle = (index as f64 - self.turn.value()) / count as f64 * TAU;
                let size = window.geometry().size.to_f64();
                let (rect, depth) = orbit(self.area.to_f64(), angle, size, count);
                (index, rect, depth)
            })
            .collect();
        slots.sort_by(|a, b| b.2.total_cmp(&a.2));
        slots
    }

    pub fn cards(&self, home: impl Fn(&Window) -> Option<Rect>) -> Vec<Card> {
        let open = self.openness();
        self.slots()
            .into_iter()
            .map(|(index, slot, depth)| {
                let window = &self.windows[index];
                let faded = 0.45 + 0.55 * depth;
                let (from, start) = match home(window) {
                    Some(place) => (place, 1.0),
                    None => {
                        let small = slot.size.upscale(0.8);
                        let middle = slot.loc + slot.size.downscale(2.0).to_point();
                        let corner = middle - small.downscale(2.0).to_point();
                        (Rectangle::new(corner, small), 0.0)
                    }
                };
                let rect = Rectangle::new(
                    (
                        mix(from.loc.x, slot.loc.x, open),
                        mix(from.loc.y, slot.loc.y, open),
                    )
                        .into(),
                    (
                        mix(from.size.w, slot.size.w, open),
                        mix(from.size.h, slot.size.h, open),
                    )
                        .into(),
                );
                Card {
                    window: window.clone(),
                    rect,
                    alpha: mix(start, faded, open) as f32,
                }
            })
            .collect()
    }

    fn at(&self, point: Point<f64, Logical>) -> Option<usize> {
        self.slots()
            .into_iter()
            .find(|(_, rect, _)| rect.contains(point))
            .map(|(index, ..)| index)
    }

    pub fn chosen(&self) -> Option<&Window> {
        self.windows
            .get(self.chosen)
            .filter(|_| !self.closing && self.openness() > 0.0)
    }

    fn goal(&self) -> f64 {
        let waited = self.open.value() > 0.0 || self.shown_long_enough();
        f64::from(!self.closing && waited)
    }

    fn shown_long_enough(&self) -> bool {
        self.open.at().saturating_sub(self.begun) >= PARALLAX_DELAY
    }

    pub fn moving(&self) -> bool {
        !self.turn.rests_at(self.aim) || !self.open.rests_at(1.0)
    }

    fn advance(&mut self, now: Duration) -> bool {
        self.turn.advance(self.aim, now);
        self.open.advance(self.goal(), now);
        !self.closing || !self.open.rests_at(0.0)
    }
}

impl Euphony {
    pub fn cycle_windows(&mut self, step: i32) {
        let now = self.clock.now().into();
        if let Some(parallax) = self
            .parallax
            .as_mut()
            .filter(|parallax| !parallax.closing && !parallax.windows.is_empty())
        {
            parallax.step(step, now);
            self.redraw_all();
            return;
        }
        let mut windows = self.recent.order.clone();
        windows.retain(IsAlive::alive);
        let Some(output) = self.active_output() else {
            return;
        };
        let Some(area) = self.work_area(&output) else {
            return;
        };
        if windows.is_empty() {
            return;
        }
        let from = usize::from(self.active_window().is_none());
        let mut parallax = Parallax {
            chosen: 0,
            turn: Slide::starting(now),
            aim: 0.0,
            open: Slide::starting(now),
            begun: now,
            closing: false,
            output,
            area,
            windows,
        };
        parallax.step(step - from as i32, now);
        self.parallax = Some(parallax);
        self.redraw_all();
    }

    pub fn finish_cycling(&mut self) {
        let now = self.clock.now().into();
        let Some(parallax) = self.parallax.as_mut().filter(|parallax| !parallax.closing) else {
            return;
        };
        parallax.open.wake(now);
        parallax.closing = true;
        if let Some(window) = parallax.windows.get(parallax.chosen).cloned() {
            self.reveal(&window);
        }
        self.redraw_all();
    }

    pub fn cancel_cycling(&mut self) {
        let now = self.clock.now().into();
        if let Some(parallax) = &mut self.parallax {
            parallax.open.wake(now);
            parallax.closing = true;
            self.redraw_all();
        }
    }

    pub fn cycling(&self) -> bool {
        self.parallax
            .as_ref()
            .is_some_and(|parallax| !parallax.closing)
    }

    pub fn choose_card(&mut self, at: Point<f64, Logical>) {
        let Some(parallax) = &mut self.parallax else {
            return;
        };
        match parallax.at(at) {
            Some(index) => {
                parallax.chosen = index;
                self.finish_cycling();
            }
            None => self.cancel_cycling(),
        }
    }

    pub fn drop_card(&mut self, window: &Window) {
        self.recent.forget(window);
        let Some(parallax) = &mut self.parallax else {
            return;
        };
        let Some(index) = parallax.windows.iter().position(|other| other == window) else {
            return;
        };
        parallax.windows.remove(index);
        if parallax.windows.is_empty() {
            self.parallax = None;
            return;
        }
        if index < parallax.chosen || parallax.chosen == parallax.windows.len() {
            parallax.chosen = parallax.chosen.saturating_sub(1);
        }
        parallax.aim = parallax.chosen as f64;
        parallax.turn.jump(parallax.aim);
    }

    pub fn advance_parallax(&mut self) {
        let now = self.clock.now().into();
        self.parallax.take_if(|parallax| !parallax.advance(now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: (f64, f64) = (1920.0, 1048.0);

    fn slot(index: usize, count: usize) -> (Rect, f64) {
        let area = Rect::from_size(AREA.into());
        let angle = index as f64 / count as f64 * TAU;
        orbit(area, angle, (1600.0, 900.0).into(), count)
    }

    #[test]
    fn the_chosen_window_is_in_front_and_largest() {
        for count in 2..12 {
            let (front, depth) = slot(0, count);
            assert_eq!(depth, 1.0);
            for index in 1..count {
                let (other, behind) = slot(index, count);
                assert!(behind < depth && other.size.w < front.size.w);
            }
        }
    }

    #[test]
    fn every_window_stays_on_the_screen() {
        for count in 1..16 {
            for index in 0..count {
                let (rect, _) = slot(index, count);
                assert!(rect.loc.x >= 0.0 && rect.loc.x + rect.size.w <= AREA.0);
                assert!(rect.loc.y >= 0.0 && rect.loc.y + rect.size.h <= AREA.1);
            }
        }
    }

    #[test]
    fn small_windows_are_never_enlarged() {
        let area = Rect::from_size(AREA.into());
        let (rect, _) = orbit(area, 0.0, (300.0, 200.0).into(), 3);
        assert_eq!(rect.size, (300.0, 200.0).into());
    }
}
