use std::{
    cell::{Ref, RefCell},
    time::Duration,
};

use smithay::{
    backend::{
        input::InputTime,
        renderer::{ImportAll, Renderer, Texture},
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{IsAlive, Logical, Point, Serial},
    wayland::compositor::{SurfaceAttributes, with_states},
};

use crate::{looks::Look, motion::Slide, state::Euphony};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Held,
    Landed,
    Returning,
}

pub struct Carry {
    pub icon: WlSurface,
    offset: Point<i32, Logical>,
    from: Point<f64, Logical>,
    at: Point<f64, Logical>,
    stage: Stage,
    shown: Slide,
    way: Slide,
    looks: RefCell<Vec<Look>>,
}

#[derive(Default)]
pub struct Carries {
    all: Vec<Carry>,
    held: bool,
}

impl Carry {
    fn new(icon: WlSurface, from: Point<f64, Logical>, now: Duration) -> Self {
        Self {
            icon,
            offset: Point::default(),
            from,
            at: from,
            stage: Stage::Held,
            shown: Slide::starting(now),
            way: Slide::starting(now),
            looks: RefCell::default(),
        }
    }

    fn advance(&mut self, now: Duration) {
        let goal = |is: bool| f64::from(u8::from(is));
        self.shown.advance(goal(self.stage != Stage::Landed), now);
        self.way.advance(goal(self.stage == Stage::Returning), now);
    }

    fn moving(&self) -> bool {
        self.stage != Stage::Held || !self.shown.rests_at(1.0)
    }

    fn gone(&self) -> bool {
        match self.stage {
            Stage::Held => false,
            Stage::Landed => self.shown.rests_at(0.0),
            Stage::Returning => self.way.rests_at(1.0),
        }
    }

    pub fn place(&self) -> Point<f64, Logical> {
        let way = self.way.value();
        let along = |from: f64, to: f64| from + (to - from) * way;
        let at = (along(self.at.x, self.from.x), along(self.at.y, self.from.y));
        Point::from(at) + self.offset.to_f64()
    }

    pub fn alpha(&self) -> f32 {
        let left = 1.0 - self.way.value().clamp(0.0, 1.0).powi(3);
        (self.shown.value().clamp(0.0, 1.0) * left) as f32
    }

    pub fn remember<R>(&self, renderer: &R)
    where
        R: Renderer + ImportAll,
        R::TextureId: Texture + Clone + 'static,
    {
        let Some(look) = Look::of_surface(renderer, &self.icon) else {
            return;
        };
        let mut looks = self.looks.borrow_mut();
        looks.retain(|old| !old.is_like(&look));
        looks.push(look);
    }

    pub fn looks(&self) -> Ref<'_, Vec<Look>> {
        self.looks.borrow()
    }
}

impl Carries {
    pub fn holding(&self) -> bool {
        self.held
    }

    pub fn moving(&self) -> bool {
        self.all.iter().any(Carry::moving)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Carry> {
        self.all.iter().rev()
    }

    pub fn follow(&mut self, at: Point<f64, Logical>) {
        for carry in &mut self.all {
            if carry.stage == Stage::Held {
                carry.at = at;
            }
        }
    }

    fn end(&mut self, stage: Stage, now: Duration) {
        self.held = false;
        for carry in &mut self.all {
            if carry.stage == Stage::Held {
                carry.stage = stage;
                carry.shown.wake(now);
                carry.way.wake(now);
            }
        }
    }

    pub fn advance(&mut self, now: Duration) {
        for carry in &mut self.all {
            carry.advance(now);
        }
        self.all.retain(|carry| !carry.gone());
    }

    pub fn committed(&mut self, surface: &WlSurface) {
        for carry in &mut self.all {
            if carry.icon == *surface {
                carry.offset += with_states(surface, |states| {
                    let mut attributes = states.cached_state.get::<SurfaceAttributes>();
                    attributes.current().buffer_delta.take().unwrap_or_default()
                });
            }
        }
    }
}

impl Euphony {
    pub fn begin_carrying(&mut self, icon: Option<WlSurface>, from: Point<f64, Logical>) {
        let now = self.clock.now().into();
        self.carries.end(Stage::Landed, now);
        self.carries.held = true;
        let icon = icon.filter(IsAlive::alive);
        let carry = icon.map(|icon| Carry::new(icon, from, now));
        self.carries.all.extend(carry);
        self.carries.follow(self.pointer_location());
        self.redraw_all();
    }

    pub fn end_carrying(&mut self, landed: bool) {
        let stage = if landed {
            Stage::Landed
        } else {
            Stage::Returning
        };
        let now = self.clock.now().into();
        self.carries.end(stage, now);
        self.redraw_all();
    }

    pub fn stop_carrying(&mut self, serial: Serial) {
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.unset_grab(self, serial, InputTime::now());
        }
        self.refresh_pointer();
    }
}
