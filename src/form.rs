use crate::{
    app::{Key, Point},
    config::Rgba,
    sheet::{Frame, Sheet},
    spring::{Glider, Spring},
    widgets::{self, choice_at, holds, slider_grip, slider_share},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Button(&'static str),
    Switch,
    Slider { step: f32 },
    Choice(&'static [&'static str]),
    Drawn,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub frame: Frame,
    pub reach: Frame,
    pub radius: f32,
    pub still: bool,
}

struct Control<Id> {
    id: Id,
    kind: Kind,
    place: Place,
    open: bool,
    value: f32,
    lag: Spring,
    heat: Spring,
    ready: Spring,
    depth: Spring,
}

pub struct Form<Id> {
    controls: Vec<Control<Id>>,
    pointer: Option<Point>,
    held: Option<Id>,
    grip: f32,
    focus: Option<Id>,
    ring: Glider,
    ring_radius: Spring,
    ring_shown: Spring,
    offset: f32,
}

impl Place {
    pub fn new(frame: Frame, radius: f32) -> Self {
        Self {
            frame,
            reach: frame,
            radius,
            still: false,
        }
    }

    pub fn still(self) -> Self {
        Self {
            still: true,
            ..self
        }
    }

    pub fn reaching(self, reach: Frame) -> Self {
        Self { reach, ..self }
    }
}

impl<Id> Control<Id> {
    fn springs_mut(&mut self) -> [&mut Spring; 4] {
        [
            &mut self.lag,
            &mut self.heat,
            &mut self.ready,
            &mut self.depth,
        ]
    }

    fn settled(&self) -> bool {
        let springs = [&self.lag, &self.heat, &self.ready, &self.depth];
        springs.into_iter().all(Spring::settled)
    }
}

impl<Id> Default for Form<Id> {
    fn default() -> Self {
        Self {
            controls: Vec::new(),
            pointer: None,
            held: None,
            grip: 0.0,
            focus: None,
            ring: Glider::default(),
            ring_radius: Spring::default(),
            ring_shown: Spring::default(),
            offset: 0.0,
        }
    }
}

impl<Id: Copy + PartialEq> Form<Id> {
    pub fn lay(&mut self, places: Vec<(Id, Kind, Place)>) {
        let mut known = std::mem::take(&mut self.controls);
        for (id, kind, place) in places {
            let old = known.iter().position(|control| control.id == id);
            let control = match old.map(|index| known.swap_remove(index)) {
                Some(control) => Control {
                    kind,
                    place,
                    ..control
                },
                None => Control {
                    id,
                    kind,
                    place,
                    open: true,
                    value: 0.0,
                    lag: Spring::default(),
                    heat: Spring::default(),
                    ready: Spring::default(),
                    depth: Spring::default(),
                },
            };
            self.controls.push(control);
        }
        self.held = self.held.filter(|id| self.find(*id).is_some());
        self.focus = self.focus.filter(|id| self.find(*id).is_some());
        if self.focus.is_none() {
            self.ring_shown.set_target(0.0);
        }
        if let Some(control) = self.focus.and_then(|id| self.find(id)) {
            let (frame, radius) = (control.place.frame, control.place.radius);
            self.ring.head_to(frame);
            self.ring_radius.set_target(radius);
        }
    }

    pub fn open(&mut self, is_open: impl Fn(Id) -> bool) {
        for control in &mut self.controls {
            control.open = is_open(control.id);
        }
        if self.focus.is_some_and(|id| !is_open(id)) {
            self.focus = None;
            self.ring_shown.set_target(0.0);
        }
        self.warm();
    }

    pub fn start(&mut self, id: Id, value: f32) {
        if let Some(control) = self.find_mut(id) {
            control.value = value;
            control.lag.jump(0.0);
        }
    }

    pub fn set(&mut self, id: Id, value: f32) {
        if let Some(control) = self.find_mut(id) {
            control.lag.nudge(control.value - value);
            control.value = value;
        }
    }

    pub fn heat(&self, id: Id) -> f32 {
        self.find(id).map_or(0.0, |control| control.heat.value)
    }

    pub fn ready(&self, id: Id) -> f32 {
        let ready = self.find(id).map_or(0.0, |control| control.ready.value);
        ready.clamp(0.0, 1.0)
    }

    pub fn depth(&self, id: Id) -> f32 {
        let depth = self.find(id).map_or(0.0, |control| control.depth.value);
        depth.clamp(0.0, 1.0)
    }

    pub fn frame(&self, id: Id) -> Option<Frame> {
        self.find(id).map(|control| control.place.frame)
    }

    pub fn shown(&self, id: Id) -> f32 {
        self.find(id)
            .map_or(0.0, |control| control.value + control.lag.value)
    }

    pub fn held(&self) -> Option<Id> {
        self.held
    }

    pub fn focus(&self) -> Option<Id> {
        self.focus
    }

    pub fn leave(&mut self) {
        self.focus = None;
        self.ring_shown.set_target(0.0);
    }

    pub fn scrolled(&mut self, offset: f32) {
        if self.offset != offset {
            self.offset = offset;
            self.warm();
        }
    }

    pub fn point(&mut self, at: Option<Point>) {
        self.pointer = at;
        self.warm();
    }

    pub fn press(&mut self, at: Point) -> Option<(Id, f32)> {
        self.pointer = Some(at);
        self.ring_shown.set_target(0.0);
        let id = self.under(at)?;
        self.held = Some(id);
        self.focus = Some(id);
        self.warm();
        let control = self.find(id)?;
        let frame = control.place.frame;
        let value = match control.kind {
            Kind::Button(_) | Kind::Drawn => return Some((id, 1.0)),
            Kind::Switch => 1.0 - control.value,
            Kind::Choice(options) => choice_at(frame, options.len(), at.0) as f32,
            Kind::Slider { .. } => {
                let shown = control.value + control.lag.value;
                self.grip = slider_grip(frame, shown, at.0);
                slider_share(frame, at.0 + self.grip)
            }
        };
        self.set(id, value);
        Some((id, value))
    }

    pub fn drag(&mut self, at: Point) -> Option<(Id, f32)> {
        self.pointer = Some(at);
        let grip = self.grip;
        let id = self.held?;
        let control = self.find_mut(id)?;
        if !matches!(control.kind, Kind::Slider { .. }) {
            return None;
        }
        let value = slider_share(control.place.frame, at.0 + grip);
        let moved = value != control.value;
        control.value = value;
        moved.then_some((id, value))
    }

    pub fn release(&mut self) -> Option<Id> {
        let held = self.held.take();
        self.warm();
        held
    }

    pub fn advance(&mut self, forward: bool, wanted: impl Fn(Id) -> bool) -> Option<Id> {
        let open: Vec<Id> = self
            .controls
            .iter()
            .filter(|control| control.open && wanted(control.id))
            .map(|control| control.id)
            .collect();
        let last = open.len().checked_sub(1)?;
        let now = self
            .focus
            .and_then(|focus| open.iter().position(|id| *id == focus));
        let next = match (now, forward) {
            (None, true) => 0,
            (None, false) => last,
            (Some(index), true) => (index + 1) % open.len(),
            (Some(index), false) => index.checked_sub(1).unwrap_or(last),
        };
        self.focus_on(open[next]);
        Some(open[next])
    }

    pub fn pass_focus(&mut self, from: Id, to: Id) {
        if self.focus == Some(from) {
            self.focus = Some(to);
        }
    }

    pub fn toward(&self, side: Key) -> Option<Id> {
        let middle = |[x, y, width, height]: Frame| (x + width / 2.0, y + height / 2.0);
        let focus = self.focus.and_then(|id| self.find(id))?;
        let from = middle(focus.place.frame);
        let others = self
            .controls
            .iter()
            .filter(|control| control.open && !control.place.still && control.id != focus.id);
        let near = others.filter_map(|control| {
            let to = middle(control.place.frame);
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let (along, across) = match side {
                Key::Up => (-dy, dx),
                Key::Down => (dy, dx),
                Key::Left => (-dx, dy),
                Key::Right => (dx, dy),
                _ => return None,
            };
            let ahead = along > 1.0 && across.abs() <= along;
            ahead.then_some((along + across.abs() * 2.0, control.id))
        });
        near.min_by(|(one, _), (other, _)| one.total_cmp(other))
            .map(|(_, id)| id)
    }

    pub fn focus_on(&mut self, id: Id) {
        let Some(control) = self.find(id) else { return };
        let Place {
            frame,
            radius,
            still,
            ..
        } = control.place;
        let before = self.focus.and_then(|id| self.find(id));
        let was_still = before.is_none_or(|control| control.place.still);
        self.focus = Some(id);
        if self.ring_shown.value < 0.02 {
            self.ring.jump(frame);
            self.ring_radius.jump(radius);
        } else {
            self.ring.shift(match (was_still, still) {
                (true, false) => self.offset,
                (false, true) => -self.offset,
                _ => 0.0,
            });
            self.ring.head_to(frame);
            self.ring_radius.set_target(radius);
        }
        self.ring_shown.set_target(1.0);
    }

    pub fn adjust(&mut self, up: bool) -> Option<(Id, f32)> {
        let id = self.focus?;
        self.focus_on(id);
        let control = self.find(id)?;
        let change = if up { 1.0 } else { -1.0 };
        let value = match control.kind {
            Kind::Button(_) | Kind::Drawn => return None,
            Kind::Switch => f32::from(up),
            Kind::Choice(options) => {
                (control.value + change).clamp(0.0, options.len() as f32 - 1.0)
            }
            Kind::Slider { step } => (control.value + change * step).clamp(0.0, 1.0),
        };
        if value == control.value {
            return None;
        }
        self.set(id, value);
        Some((id, value))
    }

    pub fn push(&mut self) -> Option<(Id, f32)> {
        let id = self.focus?;
        self.focus_on(id);
        let control = self.find(id)?;
        let value = match control.kind {
            Kind::Button(_) | Kind::Drawn => return Some((id, 1.0)),
            Kind::Switch => 1.0 - control.value,
            Kind::Choice(options) => (control.value + 1.0) % options.len() as f32,
            Kind::Slider { .. } => return None,
        };
        self.set(id, value);
        Some((id, value))
    }

    pub fn step(&mut self, elapsed: f32) {
        for control in &mut self.controls {
            for spring in control.springs_mut() {
                spring.step(elapsed);
            }
        }
        self.ring.step(elapsed);
        self.ring_radius.step_pixels(elapsed);
        self.ring_shown.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.controls.iter().all(Control::settled)
            && self.ring.settled()
            && self.ring_radius.settled()
            && self.ring_shown.settled()
    }

    pub fn draw(&self, sheet: &mut Sheet, id: Id, ground: Rgba, opacity: f32) {
        let Some(control) = self.find(id) else { return };
        let (frame, heat) = (control.place.frame, control.heat.value);
        let shown = control.value + control.lag.value;
        match control.kind {
            Kind::Button(label) => widgets::button(sheet, frame, label, heat, opacity),
            Kind::Switch => widgets::switch(sheet, frame, shown, heat),
            Kind::Slider { .. } => widgets::slider(sheet, frame, shown, heat, ground),
            Kind::Choice(options) => widgets::choice(sheet, frame, options, shown),
            Kind::Drawn => {}
        }
    }

    pub fn draw_ring(&self, sheet: &mut Sheet) {
        let still = self.focus.and_then(|id| self.find(id));
        let still = still.is_none_or(|control| control.place.still);
        let [x, y, width, height] = self.ring.frame();
        let y = if still { y } else { y - self.offset };
        let opacity = self.ring_shown.value.clamp(0.0, 1.0);
        widgets::focus_ring(
            sheet,
            [x, y, width, height],
            self.ring_radius.value,
            opacity,
        );
    }

    fn find(&self, id: Id) -> Option<&Control<Id>> {
        self.controls.iter().find(|control| control.id == id)
    }

    fn find_mut(&mut self, id: Id) -> Option<&mut Control<Id>> {
        self.controls.iter_mut().find(|control| control.id == id)
    }

    fn under(&self, (x, y): Point) -> Option<Id> {
        let hit = self.controls.iter().filter(|control| {
            let y = if control.place.still {
                y
            } else {
                y + self.offset
            };
            control.open && holds(control.place.reach, (x, y))
        });
        hit.max_by_key(|control| control.place.still)
            .map(|control| control.id)
    }

    fn warm(&mut self) {
        let hot = self
            .held
            .or_else(|| self.pointer.and_then(|at| self.under(at)));
        for control in &mut self.controls {
            control.heat.set_target(f32::from(Some(control.id) == hot));
            let held = Some(control.id) == self.held;
            control.depth.set_target(f32::from(held));
            control.ready.set_target(f32::from(control.open));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_go_to_the_nearest_neighbour_on_their_side() {
        let mut form = Form::default();
        let place = |index: usize| {
            let (column, row) = ((index % 3) as f32, (index / 3) as f32);
            Place::new([column * 200.0, row * 150.0, 184.0, 110.0], 10.0)
        };
        form.lay((0..8).map(|id| (id, Kind::Drawn, place(id))).collect());
        assert_eq!(form.toward(Key::Down), None);
        let mut walk = |from, side| {
            form.focus_on(from);
            form.toward(side)
        };
        assert_eq!(walk(4, Key::Up), Some(1));
        assert_eq!(walk(4, Key::Down), Some(7));
        assert_eq!(walk(4, Key::Left), Some(3));
        assert_eq!(walk(4, Key::Right), Some(5));
        assert_eq!(walk(0, Key::Up), None);
        assert_eq!(walk(5, Key::Right), None);
        assert_eq!(walk(5, Key::Down), None);
    }

    const WORDS: [&str; 3] = ["One", "Two", "Three"];

    fn form() -> Form<char> {
        let mut form = Form::default();
        let place = |y: f32| Place::new([100.0, y, 216.0, 24.0], 12.0);
        form.lay(vec![
            ('p', Kind::Drawn, place(0.0).still()),
            ('b', Kind::Button("Go"), place(100.0)),
            ('s', Kind::Switch, place(200.0)),
            ('r', Kind::Slider { step: 0.1 }, place(300.0)),
            ('c', Kind::Choice(&WORDS), place(400.0)),
        ]);
        form
    }

    fn rest(form: &mut Form<char>) {
        for _ in 0..200 {
            form.step(1.0 / 144.0);
        }
        assert!(form.settled());
    }

    #[test]
    fn the_pointer_reaches_every_kind_of_control() {
        let mut form = form();
        assert_eq!(form.press((110.0, 110.0)), Some(('b', 1.0)));
        assert_eq!(form.release(), Some('b'));
        assert_eq!(form.press((110.0, 210.0)), Some(('s', 1.0)));
        form.release();
        assert_eq!(form.press((110.0, 210.0)), Some(('s', 0.0)));
        form.release();
        assert_eq!(form.press((208.0, 310.0)), Some(('r', 0.5)));
        assert_eq!(form.drag((900.0, 0.0)), Some(('r', 1.0)));
        assert_eq!(form.drag((901.0, 0.0)), None);
        form.release();
        assert_eq!(form.press((300.0, 410.0)), Some(('c', 2.0)));
        assert_eq!(form.drag((110.0, 410.0)), None);
        form.release();
        assert_eq!(form.press((20.0, 20.0)), None);
    }

    #[test]
    fn a_pressed_knob_keeps_its_place_under_the_pointer() {
        let mut form = form();
        form.start('r', 0.5);
        assert_eq!(form.press((212.0, 310.0)), Some(('r', 0.5)));
        assert_eq!(form.drag((232.0, 310.0)), Some(('r', 0.6)));
    }

    #[test]
    fn values_glide_without_a_jump() {
        let mut form = form();
        form.start('r', 0.2);
        form.set('r', 0.9);
        assert!((form.shown('r') - 0.2).abs() < 1e-6);
        form.step(0.03);
        let before = form.shown('r');
        form.set('r', 0.1);
        assert!((form.shown('r') - before).abs() < 1e-6 && before > 0.21);
        rest(&mut form);
        assert_eq!(form.shown('r'), 0.1);
    }

    #[test]
    fn scrolling_moves_what_is_under_the_pointer() {
        let mut form = form();
        form.point(Some((110.0, 110.0)));
        rest(&mut form);
        assert_eq!((form.heat('b'), form.heat('s')), (1.0, 0.0));
        form.scrolled(100.0);
        rest(&mut form);
        assert_eq!((form.heat('b'), form.heat('s')), (0.0, 1.0));
        assert_eq!(form.press((110.0, 10.0)), Some(('p', 1.0)));
    }

    #[test]
    fn the_keyboard_goes_around_and_skips_what_is_closed() {
        let mut form = form();
        form.open(|id| id != 's');
        let all = |_| true;
        let order: Vec<char> = (0..5).filter_map(|_| form.advance(true, all)).collect();
        assert_eq!(order, ['p', 'b', 'r', 'c', 'p']);
        assert_eq!(form.advance(false, |id| id != 'c'), Some('r'));
        assert_eq!(form.advance(true, all), Some('c'));
        assert_eq!(form.adjust(true), Some(('c', 1.0)));
        assert_eq!(form.push(), Some(('c', 2.0)));
        assert_eq!(form.push(), Some(('c', 0.0)));
        assert_eq!(form.adjust(false), None);
        form.advance(false, all);
        assert_eq!(form.adjust(true), Some(('r', 0.1)));
        assert_eq!(form.push(), None);
        form.open(|id| id != 'r');
        assert_eq!(form.focus(), None);
    }
}
