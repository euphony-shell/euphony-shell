use std::{cell::Cell, time::Duration};

use euphony_ui::theme::{light, theme};
use smithay::{
    backend::renderer::element::solid::SolidColorBuffer,
    desktop::Window,
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State,
    utils::{Logical, Point, Rectangle},
};

use crate::{
    config::{SNAP_GAP, SNAP_REACH, SNAP_STRENGTH, SNAP_TOP_REACH},
    desks::Goal,
    motion::{Glide, Slide},
    state::Euphony,
    titles::{below_title, has_own_buttons},
    windows::{before, is_filled, is_fullscreen},
};

type Rect = Rectangle<i32, Logical>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Side {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Whole,
    Side(Side),
}

#[derive(Debug, PartialEq, Eq)]
enum Push {
    To(Side),
    Whole,
    Further,
}

#[derive(Default)]
struct Snapped(Cell<Option<Side>>);

pub struct Preview {
    glide: Glide,
    goal: Rect,
    fade: Slide,
    zone: Option<Zone>,
    pub tint: SolidColorBuffer,
}

pub fn snapped(window: &Window) -> Option<Side> {
    window.user_data().get_or_insert(Snapped::default).0.get()
}

pub fn set_snapped(window: &Window, side: Option<Side>) {
    window
        .user_data()
        .get_or_insert(Snapped::default)
        .0
        .set(side);
    square_edges(window);
}

pub fn square_edges(window: &Window) {
    let square = snapped(window).is_some() || !has_own_buttons(window);
    let Some(toplevel) = window.toplevel() else {
        return;
    };
    toplevel.with_pending_state(|pending| {
        for state in [
            State::TiledLeft,
            State::TiledRight,
            State::TiledTop,
            State::TiledBottom,
        ] {
            if square {
                pending.states.set(state);
            } else {
                pending.states.unset(state);
            }
        }
    });
}

impl Side {
    pub fn rect(self, area: Rect) -> Rect {
        let along = |start: i32, length: i32, side: i32| {
            let half = length / 2 - SNAP_GAP * 3 / 2;
            match side {
                0 => (start + SNAP_GAP, length - SNAP_GAP * 2),
                1.. => (start + length / 2 + SNAP_GAP / 2, half),
                _ => (start + SNAP_GAP, half),
            }
        };
        let (x, width) = along(area.loc.x, area.size.w, self.x);
        let (y, height) = along(area.loc.y, area.size.h, self.y);
        Rect::new((x, y).into(), (width, height).into())
    }

    fn pushed(self, towards: Side) -> Push {
        let (along, across, push) = if towards.x != 0 {
            (self.x, self.y, towards.x)
        } else {
            (self.y, self.x, towards.y)
        };
        let along = match along {
            along if along == push => return Push::Further,
            0 => push,
            _ if across == 0 => return Push::Whole,
            _ => 0,
        };
        Push::To(if towards.x != 0 {
            Side {
                x: along,
                y: across,
            }
        } else {
            Side {
                x: across,
                y: along,
            }
        })
    }
}

impl Zone {
    pub fn at(point: Point<f64, Logical>, area: Rect) -> Option<Self> {
        let (width, height) = (f64::from(area.size.w), f64::from(area.size.h));
        let at = point - area.loc.to_f64();
        let third = |at: f64, length: f64, share: f64| {
            if at < length / share {
                -1
            } else if at > length - length / share {
                1
            } else {
                0
            }
        };
        let (column, row) = (third(at.x, width, 6.0), third(at.y, height, 4.0));
        let side = |x: i32, y: i32| Some(Self::Side(Side { x, y }));
        if at.y < SNAP_TOP_REACH && column == 0 {
            Some(Self::Whole)
        } else if at.y < SNAP_REACH {
            side(column, -1)
        } else if at.y > height - SNAP_REACH {
            side(column, 1)
        } else if at.x < SNAP_REACH {
            side(-1, row)
        } else if at.x > width - SNAP_REACH {
            side(1, row)
        } else {
            None
        }
    }

    fn rect(self, area: Rect) -> Rect {
        match self {
            Self::Whole => area,
            Self::Side(side) => side.rect(area),
        }
    }
}

impl Preview {
    pub fn rect(&self) -> Rectangle<f64, Logical> {
        self.glide.rect()
    }

    pub fn alpha(&self) -> f32 {
        self.fade.value() as f32
    }

    fn advance(&mut self, now: Duration) -> bool {
        self.glide.advance(self.goal, now);
        let target = f64::from(self.zone.is_some());
        self.fade.advance(target, now);
        let [r, g, b] = light(theme().accent).map(|channel| channel * SNAP_STRENGTH);
        let tint = [r, g, b, SNAP_STRENGTH];
        self.tint
            .update(self.glide.rect().size.to_i32_round(), tint);
        self.zone.is_some() || !self.fade.rests_at(0.0)
    }

    fn moving(&self) -> bool {
        !self.fade.rests_at(f64::from(self.zone.is_some())) || !self.glide.arrived(self.goal)
    }
}

impl Euphony {
    pub fn push_window(&mut self, towards: Side) {
        let Some(window) = self.active_window() else {
            return;
        };
        let fullscreen = window.toplevel().is_some_and(is_fullscreen);
        let push = match snapped(&window) {
            _ if fullscreen => Push::Further,
            Some(side) => side.pushed(towards),
            None => Push::To(towards),
        };
        match push {
            Push::To(side) => self.snap(&window, side),
            Push::Whole => {
                if let Some(toplevel) = window.toplevel().cloned() {
                    self.fill(&toplevel, State::Maximized, true, None);
                }
            }
            Push::Further if towards.x != 0 => self.throw(towards.x),
            Push::Further => self.carry_to_desk(Goal::Step(towards.y)),
        }
    }

    pub fn snap(&mut self, window: &Window, side: Side) {
        let area = self
            .screen_of(window)
            .and_then(|output| self.work_area(&output));
        let (Some(area), Some(toplevel)) = (area, window.toplevel()) else {
            return;
        };
        if !is_filled(toplevel) && snapped(window).is_none() {
            before(window).set(self.settled_place(window));
        }
        set_snapped(window, Some(side));
        toplevel.with_pending_state(|pending| {
            pending.states.unset(State::Maximized);
            pending.states.unset(State::Fullscreen);
        });
        let goal = below_title(side.rect(area), window);
        toplevel.with_pending_state(|pending| pending.size = Some(goal.size));
        toplevel.send_pending_configure();
        self.glide_to(window, goal);
    }

    pub fn aim(&mut self, window: &Window, pointer: Point<f64, Logical>) {
        let area = self.space.output_under(pointer).next().and_then(|output| {
            Some((self.space.output_geometry(output)?, self.work_area(output)?))
        });
        let zone = area.and_then(|(area, room)| Some((Zone::at(pointer, area)?, room)));
        let Some(place) = self.space.element_geometry(window) else {
            return;
        };
        if zone.is_none() && self.preview.is_none() {
            return;
        }
        let now = self.clock.now().into();
        let preview = self.preview.get_or_insert_with(|| Preview {
            glide: Glide::new(place, now),
            goal: place,
            fade: Slide::starting(now),
            zone: None,
            tint: SolidColorBuffer::default(),
        });
        if preview.moving() || preview.zone != zone.map(|(zone, _)| zone) {
            preview.advance(now);
        } else {
            preview.glide.wake(now);
            preview.fade.wake(now);
        }
        preview.zone = zone.map(|(zone, _)| zone);
        preview.goal = zone.map_or(place, |(zone, area)| zone.rect(area));
    }

    pub fn release_aim(&mut self, window: &Window, size_before: Rect) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        let zone = preview.zone.take();
        match zone {
            Some(Zone::Side(side)) => self.snap(window, side),
            Some(Zone::Whole) => {
                if let Some(toplevel) = window.toplevel().cloned() {
                    self.fill(&toplevel, State::Maximized, true, None);
                }
            }
            None => return,
        }
        before(window).set(Some(size_before));
    }

    pub fn advance_preview(&mut self) {
        let now = self.clock.now().into();
        self.preview.take_if(|preview| !preview.advance(now));
    }

    pub fn preview_moving(&self) -> bool {
        self.preview.as_ref().is_some_and(Preview::moving)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Side = Side { x: -1, y: 0 };
    const RIGHT: Side = Side { x: 1, y: 0 };
    const UP: Side = Side { x: 0, y: -1 };
    const DOWN: Side = Side { x: 0, y: 1 };

    #[test]
    fn pushing_combines_sides_into_corners_and_back() {
        assert_eq!(LEFT.pushed(UP), Push::To(Side { x: -1, y: -1 }));
        assert_eq!(UP.pushed(LEFT), Push::To(Side { x: -1, y: -1 }));
        assert_eq!(Side { x: -1, y: -1 }.pushed(DOWN), Push::To(LEFT));
        assert_eq!(Side { x: -1, y: -1 }.pushed(RIGHT), Push::To(UP));
    }

    #[test]
    fn pushing_back_fills_and_pushing_again_goes_further() {
        assert_eq!(LEFT.pushed(RIGHT), Push::Whole);
        assert_eq!(DOWN.pushed(UP), Push::Whole);
        assert_eq!(LEFT.pushed(LEFT), Push::Further);
        assert_eq!(Side { x: 1, y: 1 }.pushed(DOWN), Push::Further);
    }

    #[test]
    fn opposite_halves_leave_one_gap_between_them() {
        let area = Rect::new((1920, 0).into(), (1920, 1080).into());
        let (left, right) = (LEFT.rect(area), RIGHT.rect(area));
        assert_eq!(right.loc.x - (left.loc.x + left.size.w), SNAP_GAP);
        assert_eq!(left.loc.x - area.loc.x, SNAP_GAP);
        assert_eq!(3840 - (right.loc.x + right.size.w), SNAP_GAP);
    }

    #[test]
    fn screen_edges_choose_the_zone() {
        let area = Rect::from_size((1920, 1080).into());
        let zone = |x: f64, y: f64| Zone::at((x, y).into(), area);
        assert_eq!(zone(960.0, 5.0), Some(Zone::Whole));
        assert_eq!(zone(5.0, 540.0), Some(Zone::Side(LEFT)));
        assert_eq!(zone(5.0, 1000.0), Some(Zone::Side(Side { x: -1, y: 1 })));
        assert_eq!(zone(960.0, 540.0), None);
    }
}
