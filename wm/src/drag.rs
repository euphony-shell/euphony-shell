use smithay::{
    desktop::Window,
    input::pointer::{
        AxisFrame, ButtonEvent, Focus, GestureHoldBeginEvent, GestureHoldEndEvent,
        GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent,
        GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData,
        MotionEvent, PointerGrab, PointerInnerHandle, RelativeMotionEvent,
    },
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::{ResizeEdge, State},
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER, Size},
    wayland::{compositor::with_states, shell::xdg::SurfaceCachedState},
};

use crate::{
    config::{DRAG_THRESHOLD, SMALLEST_WINDOW},
    snap::{set_snapped, snapped},
    state::Euphony,
    windows::is_filled,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Drag {
    Move,
    Resize(Edges),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edges {
    x: i32,
    y: i32,
}

pub struct Resizing {
    pub window: Window,
    edges: Edges,
    rect: Rectangle<i32, Logical>,
    finished: bool,
}

struct DragGrab {
    start: GrabStartData<Euphony>,
    window: Window,
    drag: Drag,
    rect: Rectangle<i32, Logical>,
    moving: bool,
}

impl Edges {
    pub fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn from_client(edge: ResizeEdge) -> Self {
        let (x, y) = match edge {
            ResizeEdge::Top => (0, -1),
            ResizeEdge::Bottom => (0, 1),
            ResizeEdge::Left => (-1, 0),
            ResizeEdge::Right => (1, 0),
            ResizeEdge::TopLeft => (-1, -1),
            ResizeEdge::BottomLeft => (-1, 1),
            ResizeEdge::TopRight => (1, -1),
            ResizeEdge::BottomRight => (1, 1),
            _ => (0, 0),
        };
        Self { x, y }
    }

    pub fn nearest(rect: Rectangle<i32, Logical>, at: Point<f64, Logical>) -> Self {
        let side = |at: f64, start: i32, length: i32| {
            if at < f64::from(start) + f64::from(length) / 2.0 {
                -1
            } else {
                1
            }
        };
        Self {
            x: side(at.x, rect.loc.x, rect.size.w),
            y: side(at.y, rect.loc.y, rect.size.h),
        }
    }

    fn stretch(self, size: Size<i32, Logical>, by: Point<f64, Logical>) -> Size<i32, Logical> {
        Size::from((
            size.w + self.x * by.x.round() as i32,
            size.h + self.y * by.y.round() as i32,
        ))
    }

    fn corner(
        self,
        rect: Rectangle<i32, Logical>,
        size: Size<i32, Logical>,
    ) -> Point<i32, Logical> {
        let shift = |edge: i32, old: i32, new: i32| if edge < 0 { old - new } else { 0 };
        rect.loc
            + Point::from((
                shift(self.x, rect.size.w, size.w),
                shift(self.y, rect.size.h, size.h),
            ))
    }
}

impl Euphony {
    pub fn drag(&mut self, window: &Window, drag: Drag, button: u32) {
        let (Some(pointer), Some(rect)) =
            (self.seat.get_pointer(), self.space.element_geometry(window))
        else {
            return;
        };
        if matches!(drag, Drag::Resize(_)) && window.toplevel().is_none_or(is_filled) {
            return;
        }
        self.homes.retain(|home| &home.window != window);
        if let Drag::Resize(edges) = drag {
            self.motions.forget(window);
            set_snapped(window, None);
            self.resizing = Some(Resizing {
                window: window.clone(),
                edges,
                rect,
                finished: false,
            });
        }
        let grab = DragGrab {
            start: GrabStartData {
                focus: None,
                button,
                location: pointer.current_location(),
            },
            window: window.clone(),
            drag,
            rect,
            moving: false,
        };
        pointer.set_grab(self, grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
    }

    pub fn keep_resize_anchor(&mut self, window: &Window) -> bool {
        let Some(resizing) = &self.resizing else {
            return false;
        };
        if &resizing.window != window {
            return false;
        }
        let size = window.geometry().size;
        let corner = resizing.edges.corner(resizing.rect, size);
        let last = resizing.finished
            && window.toplevel().is_none_or(|toplevel| {
                toplevel.with_pending_state(|state| state.size) == Some(size)
            });
        if self.space.element_location(window) != Some(corner) {
            self.space.relocate_element(window, corner);
        }
        if last {
            self.resizing = None;
        }
        true
    }
}

impl DragGrab {
    fn arranged(&self) -> bool {
        self.window.toplevel().is_some_and(is_filled) || snapped(&self.window).is_some()
    }

    fn carry(&mut self, state: &mut Euphony, at: Point<f64, Logical>) {
        let moved = at - self.start.location;
        if !self.moving {
            if moved.x.hypot(moved.y) < DRAG_THRESHOLD {
                return;
            }
            self.moving = true;
            if self.arranged() {
                state.unfill_under(&self.window, at);
                self.start.location = at;
                let place = state.space.element_location(&self.window);
                self.rect.loc = place.unwrap_or(self.rect.loc);
                self.rect.size = self
                    .window
                    .toplevel()
                    .and_then(|toplevel| toplevel.with_pending_state(|state| state.size))
                    .unwrap_or(self.rect.size);
                return;
            }
        }
        let corner = self.rect.loc + moved.to_i32_round();
        let old = state.space.element_location(&self.window).unwrap_or(corner);
        state.motions.carry(&self.window, corner - old);
        state.space.relocate_element(&self.window, corner);
        state.aim(&self.window, at);
    }

    fn stretch(&self, edges: Edges, at: Point<f64, Logical>) {
        let Some(toplevel) = self.window.toplevel() else {
            return;
        };
        let (least, most) = with_states(toplevel.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let limits = cached.current();
            (limits.min_size, limits.max_size)
        });
        let limit = |wanted: i32, least: i32, most: i32| {
            let most = if most > 0 { most } else { i32::MAX };
            wanted.min(most).max(least).max(SMALLEST_WINDOW)
        };
        let wanted = edges.stretch(self.rect.size, at - self.start.location);
        toplevel.with_pending_state(|state| {
            state.states.set(State::Resizing);
            state.size = Some(Size::from((
                limit(wanted.w, least.w, most.w),
                limit(wanted.h, least.h, most.h),
            )));
        });
        toplevel.send_pending_configure();
    }
}

impl PointerGrab<Euphony> for DragGrab {
    fn motion(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        handle.motion(state, None, event);
        if !self.window.alive() {
            return;
        }
        match self.drag {
            Drag::Move => self.carry(state, event.location),
            Drag::Resize(edges) => self.stretch(edges, event.location),
        }
    }

    fn relative_motion(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(state, None, event);
    }

    fn button(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        event: &ButtonEvent,
    ) {
        handle.button(state, event);
        if !handle.current_pressed().contains(&self.start.button) {
            handle.unset_grab(self, state, event.serial, event.time, true);
        }
    }

    fn axis(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        details: AxisFrame,
    ) {
        handle.axis(state, details);
    }

    fn frame(&mut self, state: &mut Euphony, handle: &mut PointerInnerHandle<'_, Euphony>) {
        handle.frame(state);
    }

    fn gesture_swipe_begin(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        event: &GestureSwipeBeginEvent,
    ) {
        handle.gesture_swipe_begin(state, event);
    }

    fn gesture_swipe_update(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        event: &GestureSwipeUpdateEvent,
    ) {
        handle.gesture_swipe_update(state, event);
    }

    fn gesture_swipe_end(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        event: &GestureSwipeEndEvent,
    ) {
        handle.gesture_swipe_end(state, event);
    }

    fn gesture_pinch_begin(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        event: &GesturePinchBeginEvent,
    ) {
        handle.gesture_pinch_begin(state, event);
    }

    fn gesture_pinch_update(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        event: &GesturePinchUpdateEvent,
    ) {
        handle.gesture_pinch_update(state, event);
    }

    fn gesture_pinch_end(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        event: &GesturePinchEndEvent,
    ) {
        handle.gesture_pinch_end(state, event);
    }

    fn gesture_hold_begin(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        event: &GestureHoldBeginEvent,
    ) {
        handle.gesture_hold_begin(state, event);
    }

    fn gesture_hold_end(
        &mut self,
        state: &mut Euphony,
        handle: &mut PointerInnerHandle<'_, Euphony>,
        event: &GestureHoldEndEvent,
    ) {
        handle.gesture_hold_end(state, event);
    }

    fn start_data(&self) -> &GrabStartData<Euphony> {
        &self.start
    }

    fn unset(&mut self, state: &mut Euphony) {
        if self.drag == Drag::Move && self.window.alive() {
            state.release_aim(&self.window, self.rect);
        }
        if let Some(resizing) = &mut state.resizing {
            resizing.finished = true;
        }
        if matches!(self.drag, Drag::Resize(_))
            && self.window.alive()
            && let Some(toplevel) = self.window.toplevel()
        {
            toplevel.with_pending_state(|pending| {
                pending.states.unset(State::Resizing);
            });
            toplevel.send_pending_configure();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_opposite_corner_stays_put_while_resizing() {
        let rect = Rectangle::new((100, 100).into(), (400, 300).into());
        let edges = Edges::nearest(rect, (120.0, 110.0).into());
        let size = edges.stretch(rect.size, (-50.0, -20.0).into());
        assert_eq!(size, (450, 320).into());
        assert_eq!(edges.corner(rect, size), (50, 80).into());
    }

    #[test]
    fn dragging_the_right_side_keeps_the_left_side() {
        let rect = Rectangle::new((100, 100).into(), (400, 300).into());
        let edges = Edges::from_client(ResizeEdge::Right);
        let size = edges.stretch(rect.size, (30.0, 99.0).into());
        assert_eq!(size, (430, 300).into());
        assert_eq!(edges.corner(rect, size), rect.loc);
    }
}
