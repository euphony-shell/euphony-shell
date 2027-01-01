use std::cell::Cell;

use smithay::{
    desktop::{Window, layer_map_for_output},
    output::Output,
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State,
    utils::{Logical, Point, Rectangle, Size},
};

use crate::{
    clients::{
        answer, ask_size, change_state, has_state, is_always_whole, is_filled, is_fullscreen, tell,
        unanswered_size,
    },
    config::RESTORED_SHARE,
    desks::Goal,
    snap::{Side, set_snapped, snapped},
    state::{Euphony, centered},
    titles::below_title,
};

type Rect = Rectangle<i32, Logical>;

#[derive(Default)]
struct Before(Cell<Option<Rect>>);

pub fn before(window: &Window) -> &Cell<Option<Rect>> {
    &window.user_data().get_or_insert(Before::default).0
}

pub fn shift_memory(window: &Window, shifts: &[(Rect, Point<i32, Logical>)]) {
    let before = before(window);
    before.set(before.get().map(|rect| {
        let middle = rect.loc + rect.size.downscale(2).to_point();
        let shift = shifts.iter().find(|(area, _)| area.contains(middle));
        Rect::new(
            rect.loc + shift.map_or_else(Point::default, |(_, shift)| *shift),
            rect.size,
        )
    }));
}

impl Euphony {
    pub fn work_area(&self, output: &Output) -> Option<Rect> {
        let whole = self.space.output_geometry(output)?;
        let mut room = layer_map_for_output(output).non_exclusive_zone();
        room.loc += whole.loc;
        Some(room)
    }

    pub fn room_for(&self, window: &Window, output: &Output) -> Option<Rect> {
        self.crown(window, output);
        if is_fullscreen(window) {
            self.space.output_geometry(output)
        } else {
            self.work_area(output)
        }
    }

    pub fn settled_place(&self, window: &Window) -> Option<Rect> {
        let mut place = self.space.element_geometry(window)?;
        if let Some(asked) = unanswered_size(window) {
            place.size = asked;
        }
        Some(place)
    }

    pub fn arranged_place(&self, window: &Window, output: &Output) -> Option<Rect> {
        let room = self.room_for(window, output)?;
        if is_filled(window) {
            Some(below_title(room, window))
        } else {
            snapped(window).map(|side| below_title(side.rect(room), window))
        }
    }

    pub fn rearrange(&mut self, output: &Output) {
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        for window in windows {
            if self.screen_of(&window).as_ref() != Some(output) {
                continue;
            }
            let goal = self.arranged_place(&window, output);
            let place = self.space.element_geometry(&window);
            if let (Some(goal), Some(place)) = (goal, place)
                && goal != place
            {
                ask_size(&window, goal.size);
                tell(&window);
                self.move_smoothly(&window, place, goal);
            }
        }
        self.refresh_titles();
    }

    pub fn fill(&mut self, window: &Window, state: State, on: bool, output: Option<Output>) {
        let place = self.settled_place(window);
        let output = output
            .or_else(|| self.screen_of(window))
            .or_else(|| self.active_output());
        let Some(output) = output else {
            return;
        };
        let was_filled = is_filled(window);
        change_state(window, state, on);
        let filled = is_filled(window);
        if filled && !was_filled && snapped(window).is_none() {
            before(window).set(place);
        }
        if filled {
            set_snapped(window, None);
        }
        let Some(area) = self.room_for(window, &output) else {
            return;
        };
        let area = below_title(area, window);
        let goal = match (filled, was_filled) {
            (true, _) => Some(area),
            (false, true) => Some(restored(before(window).take(), area)),
            (false, false) => None,
        };
        if let Some(goal) = goal {
            ask_size(window, goal.size);
        }
        answer(window);
        if place.is_some()
            && let Some(goal) = goal
        {
            self.glide_to(window, goal);
        }
    }

    pub fn toggle_fill(&mut self, state: State) {
        if let Some(window) = self
            .active_window()
            .filter(|window| !is_always_whole(window))
        {
            self.fill(&window, state, !has_state(&window, state), None);
        }
    }

    pub fn glide_to(&mut self, window: &Window, goal: Rect) {
        let Some(place) = self.space.element_geometry(window) else {
            return;
        };
        self.homes.retain(|home| &home.window != window);
        self.move_smoothly(window, place, goal);
    }

    fn move_smoothly(&mut self, window: &Window, place: Rect, goal: Rect) {
        self.motions
            .begin(window, place, goal, self.clock.now().into());
        self.space.relocate_element(window, goal.loc);
        self.space.refresh();
        self.redraw_all();
    }

    pub fn corner_of(&self, output: &Output) -> Option<(i32, i32)> {
        let area = self.space.output_geometry(output)?;
        Some((area.loc.x, area.loc.y))
    }

    pub fn screen_beside(&self, output: &Output, step: i32) -> Option<Output> {
        let mut screens: Vec<_> = self.space.outputs().collect();
        screens.sort_by_key(|screen| self.corner_of(screen));
        let index = screens.iter().position(|screen| *screen == output)?;
        let index = index.checked_add_signed(step as isize)?;
        screens.get(index).map(|screen| (*screen).clone())
    }

    pub fn throw(&mut self, step: i32) {
        let Some(window) = self.active_window() else {
            return;
        };
        let Some((from, to)) = self.screen_of(&window).and_then(|output| {
            let target = self.screen_beside(&output, step)?;
            let room = |output| {
                let room = self.room_for(&window, output)?;
                Some(if snapped(&window).is_some() {
                    room
                } else {
                    below_title(room, &window)
                })
            };
            Some((room(&output)?, room(&target)?))
        }) else {
            return;
        };
        let Some(place) = self.space.element_geometry(&window) else {
            return;
        };
        let carried = |rect: Rect| within(Rect::new(rect.loc - from.loc + to.loc, rect.size), to);
        let goal = if is_filled(&window) {
            let before = before(&window);
            before.set(before.get().map(carried));
            to
        } else if let Some(side) = snapped(&window) {
            let before = before(&window);
            before.set(before.get().map(carried));
            below_title(side.rect(to), &window)
        } else {
            carried(place)
        };
        if goal.size != place.size {
            ask_size(&window, goal.size);
        }
        tell(&window);
        self.glide_to(&window, goal);
        self.active_screen = self.screen_of(&window);
    }

    pub fn look(&mut self, towards: Side) {
        let next = self
            .active_window()
            .filter(|window| !is_fullscreen(window))
            .and_then(|window| self.neighbour(&window, towards));
        match next {
            Some(window) => self.focus(Some(window)),
            None if towards.x != 0 => self.visit_screen(towards.x),
            None => self.switch_desk(Goal::Step(towards.y)),
        }
    }

    fn neighbour(&self, window: &Window, towards: Side) -> Option<Window> {
        let screen = self.screen_of(window);
        let here = self.space.element_location(window)?;
        self.space
            .elements()
            .filter(|other| *other != window && self.screen_of(other) == screen)
            .filter_map(|other| {
                let there = self.space.element_location(other)?;
                let gap = (there.x - here.x) * towards.x + (there.y - here.y) * towards.y;
                let backwards = towards.x + towards.y < 0;
                match gap {
                    1.. => Some((gap, other)),
                    0 if backwards => Some((i32::MAX, other)),
                    _ => None,
                }
            })
            .min_by_key(|(gap, _)| *gap)
            .map(|(_, other)| other.clone())
    }

    pub fn visit_screen(&mut self, step: i32) {
        let current = self.active_output();
        let Some(target) = current.and_then(|output| self.screen_beside(&output, step)) else {
            return;
        };
        let Some(area) = self.space.output_geometry(&target) else {
            return;
        };
        let middle = area.loc + Point::from((area.size.w / 2, area.size.h / 2));
        self.move_pointer(middle.to_f64(), smithay::backend::input::InputTime::now());
        self.active_screen = Some(target.clone());
        let window = self.top_window_on(&target);
        self.focus(window);
    }

    pub fn unfill_under(&mut self, window: &Window, pointer: Point<f64, Logical>) {
        let area = self
            .screen_of(window)
            .and_then(|output| self.work_area(&output));
        let (Some(place), Some(area)) = (self.space.element_geometry(window), area) else {
            return;
        };
        set_snapped(window, None);
        change_state(window, State::Maximized, false);
        change_state(window, State::Fullscreen, false);
        let area = below_title(area, window);
        let size = restored(before(window).take(), area).size;
        let share = |at: f64, start: i32, length: i32, new: i32| {
            at - (at - f64::from(start)) / f64::from(length.max(1)) * f64::from(new)
        };
        let corner = Point::from((
            share(pointer.x, place.loc.x, place.size.w, size.w),
            if pointer.y < f64::from(place.loc.y) {
                f64::from(place.loc.y)
            } else {
                share(pointer.y, place.loc.y, place.size.h, size.h)
            },
        ));
        ask_size(window, size);
        tell(window);
        self.glide_to(window, Rect::new(corner.to_i32_round(), size));
    }
}

fn restored(before: Option<Rect>, area: Rect) -> Rect {
    let smaller = |rect: &Rect| rect.size.w < area.size.w || rect.size.h < area.size.h;
    match before.filter(smaller) {
        Some(rect) => within(rect, area),
        None => {
            let share = |length: i32| (f64::from(length) * RESTORED_SHARE) as i32;
            let size = Size::from((share(area.size.w), share(area.size.h)));
            Rect::new(centered(area, Rect::from_size(size)), size)
        }
    }
}

fn within(rect: Rect, area: Rect) -> Rect {
    let size = Size::from((rect.size.w.min(area.size.w), rect.size.h.min(area.size.h)));
    let last = area.loc + Point::from((area.size.w - size.w, area.size.h - size.h));
    Rect::new(
        (
            rect.loc.x.clamp(area.loc.x, last.x),
            rect.loc.y.clamp(area.loc.y, last.y),
        )
            .into(),
        size,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (i32, i32) = (1920, 1080);

    #[test]
    fn restored_windows_always_fit_their_screen() {
        let area = Rect::new((1920, 0).into(), SCREEN.into());
        let huge = Rect::new((100, -50).into(), (1990, 1156).into());
        for before in [None, Some(area), Some(huge)] {
            let fresh = restored(before, area);
            assert!(area.contains_rect(fresh) && fresh.size.w < area.size.w);
        }
    }

    #[test]
    fn a_window_that_already_fits_is_left_alone() {
        let area = Rect::from_size(SCREEN.into());
        let small = Rect::new((40, 60).into(), (700, 500).into());
        assert_eq!(within(small, area), small);
    }
}
