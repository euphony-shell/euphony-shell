use smithay::{
    backend::{
        input::InputTime,
        renderer::{
            Color32F,
            element::{Id, Kind, solid::SolidColorRenderElement},
            utils::CommitCounter,
        },
    },
    desktop::{WindowSurfaceType, utils::under_from_surface_tree},
    input::pointer::CursorImageStatus,
    output::Output,
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1,
        wayland_server::{
            DisplayHandle, Resource,
            protocol::{wl_output::WlOutput, wl_surface::WlSurface},
        },
    },
    utils::{Logical, Physical, Point, Rectangle, SERIAL_COUNTER, Size},
    wayland::session_lock::{
        LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
    },
};

use euphony_ui::{
    config::{Rgba, WRONG},
    theme::theme,
};

use crate::{
    config::{LOCK_FONT, LOCK_PATIENCE, LOCK_SINK, LOCK_STATE},
    frame::backdrop,
    guard::Ward,
    login::Login,
    motion::Slide,
    state::{Euphony, is_locker},
};

const FRAMES_UNTIL_SEEN: u8 = 2;

pub fn tell_session(locked: bool) {
    let Some(path) = std::env::var_os(LOCK_STATE) else {
        return;
    };
    let word = if locked { "locked" } else { "open" };
    if let Err(error) = std::fs::write(path, word) {
        eprintln!("cannot tell the session about the lock: {error}");
    }
}

pub struct Lock {
    state: SessionLockManagerState,
    on: bool,
    owner: Option<ExtSessionLockV1>,
    pending: Option<SessionLocker>,
    surfaces: Vec<(Output, LockSurface)>,
    covered: Vec<(Output, u8)>,
    veil: Slide,
    before_sleep: bool,
    awaited: bool,
    clearing: bool,
    id: Id,
}

impl Lock {
    pub fn new(display: &DisplayHandle) -> Self {
        Self {
            state: SessionLockManagerState::new::<Euphony, _>(display, is_locker),
            on: false,
            owner: None,
            pending: None,
            surfaces: Vec::new(),
            covered: Vec::new(),
            veil: Slide::default(),
            before_sleep: false,
            awaited: false,
            clearing: false,
            id: Id::new(),
        }
    }

    pub fn shut(display: &DisplayHandle) -> Self {
        let mut lock = Self::new(display);
        lock.on = true;
        lock.veil.jump(1.0);
        lock
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn is_awaited(&self) -> bool {
        self.awaited
    }

    pub fn is_confirmed(&self) -> bool {
        self.on && self.pending.is_none()
    }

    pub fn hides_everything(&self) -> bool {
        self.on && !self.clearing && self.veil.rests_at(1.0)
    }

    pub fn moving(&self) -> bool {
        !self.veil.rests_at(f64::from(u8::from(self.on)))
            || self.pending.is_some()
            || self.before_sleep
            || self.clearing
    }

    pub fn sleep_cancelled(&mut self) {
        self.before_sleep = false;
    }

    fn is_owned(&self) -> bool {
        self.owner.as_ref().is_some_and(Resource::is_alive)
    }

    pub fn surface_on(&self, output: &Output) -> Option<&WlSurface> {
        self.surfaces
            .iter()
            .find(|(other, surface)| other == output && surface.alive())
            .map(|(_, surface)| surface.wl_surface())
    }

    pub fn sunk(&self, rect: Rectangle<f64, Logical>) -> Rectangle<f64, Logical> {
        let alpha = f64::from(self.alpha());
        let (sink, down) = LOCK_SINK;
        let share = 1.0 - sink * alpha;
        let size = (rect.size.w * share, rect.size.h * share);
        let corner = (
            rect.loc.x + (rect.size.w - size.0) / 2.0,
            rect.loc.y + (rect.size.h - size.1) / 2.0 + down * alpha,
        );
        Rectangle::new(corner.into(), size.into())
    }

    pub fn alpha(&self) -> f32 {
        self.veil.value().clamp(0.0, 1.0) as f32
    }

    pub fn veil(&self, size: Size<i32, Physical>) -> Option<SolidColorRenderElement> {
        let alpha = self.alpha();
        (alpha > 0.0).then(|| {
            SolidColorRenderElement::new(
                self.id.clone(),
                Rectangle::from_size(size),
                CommitCounter::default(),
                Color32F::from(backdrop()) * alpha,
                Kind::Unspecified,
            )
        })
    }
}

impl SessionLockHandler for Euphony {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.lock.state
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        if self.lock.on && self.lock.is_owned() {
            return;
        }
        self.lock.awaited = false;
        self.lock.owner = Some(confirmation.ext_session_lock().clone());
        self.lock.surfaces.clear();
        if self.lock.hides_everything() {
            confirmation.lock();
            return;
        }
        self.lock.pending = Some(confirmation);
        self.cover();
        let timer = Timer::from_duration(LOCK_PATIENCE);
        let waiting = self.handle.insert_source(timer, |_, _, state| {
            state.confirm_lock();
            TimeoutAction::Drop
        });
        if waiting.is_err() {
            self.confirm_lock();
        }
        self.redraw_all();
    }

    fn unlock(&mut self) {
        if let Some(login) = &mut self.login {
            login.release();
            return;
        }
        let covered = std::mem::take(&mut self.lock.on);
        self.lock.awaited = false;
        self.lock.before_sleep = false;
        tell_session(false);
        self.lock.owner = None;
        self.lock.pending = None;
        self.lock.surfaces.clear();
        self.lock.veil.wake(self.clock.now().into());
        self.guard.calm(Ward::Locker);
        self.cursor = CursorImageStatus::default_named();
        if covered {
            self.watchers.tell("opened\n");
            self.fly_for_lock(false);
            self.lock.clearing = self.stars.clears_for_lock();
        }
        self.refresh_keyboard();
        self.refresh_pointer();
        self.redraw_all();
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        let ours = self.lock.owner.as_ref() == Some(surface.ext_session_lock());
        let Some(output) = Output::from_resource(&output).filter(|_| ours) else {
            return;
        };
        self.lock.surfaces.retain(|(other, _)| *other != output);
        self.lock.surfaces.push((output, surface));
        self.fit_lock();
        self.refresh_keyboard();
    }

    fn lock_destroyed(&mut self, lock: &ExtSessionLockV1) {
        if self.lock.owner.as_ref() == Some(lock) {
            (self.lock.owner, self.lock.pending) = (None, None);
            self.lock.surfaces.clear();
            self.end_locker();
        }
    }
}

impl Euphony {
    pub fn lock_screen(&mut self) {
        if self.lock.on && self.lock.is_owned() {
            return;
        }
        self.cut_film();
        if !self.lock.awaited {
            self.lock.awaited = true;
            self.guard.calm(Ward::Locker);
            self.mantle.look();
            self.cover_if_late();
        }
        self.start(Ward::Locker);
    }

    pub fn stay_covered(&mut self) {
        if self.lock.awaited && !self.lock.on {
            self.cover();
            self.redraw_all();
        }
    }

    fn cover_if_late(&mut self) {
        let timer = Timer::from_duration(LOCK_PATIENCE);
        let waiting = self.handle.insert_source(timer, |_, _, state| {
            state.stay_covered();
            TimeoutAction::Drop
        });
        if waiting.is_err() {
            self.stay_covered();
        }
    }

    fn cover(&mut self) {
        self.lock.covered.clear();
        self.lock.on = true;
        tell_session(true);
        self.watchers.tell("locked\n");
        if self.night.is_dark() {
            self.lock.veil.jump(1.0);
        } else {
            self.fly_for_lock(true);
            self.lock.clearing = self.stars.clears_for_lock();
        }
        self.lock.veil.wake(self.clock.now().into());
        self.let_go_of_everything();
    }

    pub fn force_open(&mut self) {
        if self.lock.on || self.lock.awaited {
            self.unlock();
            self.end_locker();
        }
    }

    pub fn cover_for_sleep(&mut self) {
        self.lock_screen();
        self.lock.before_sleep = true;
        self.lock.covered.clear();
        if !self.lock.on {
            self.lock.on = true;
            tell_session(true);
            self.watchers.tell("locked\n");
            self.let_go_of_everything();
        }
        self.hide_at_once();
        let timer = Timer::from_duration(LOCK_PATIENCE);
        let waiting = self.handle.insert_source(timer, |_, _, state| {
            state.sleep_when_covered();
            TimeoutAction::Drop
        });
        if waiting.is_err() {
            self.sleep_when_covered();
        }
        self.redraw_all();
    }

    fn sleep_when_covered(&mut self) {
        if std::mem::take(&mut self.lock.before_sleep) {
            self.set_asleep(true);
        }
    }

    fn let_go_of_everything(&mut self) {
        self.cut_film();
        self.cancel_cycling();
        self.super_alone = false;
        self.titles.let_go();
        self.cursor = CursorImageStatus::Hidden;
        let serial = SERIAL_COUNTER.next_serial();
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.unset_grab(self);
        }
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.unset_grab(self, serial, InputTime::now());
        }
        self.refresh_keyboard();
        self.refresh_pointer();
    }

    fn confirm_lock(&mut self) {
        if let Some(confirmation) = self.lock.pending.take() {
            self.hide_at_once();
            confirmation.lock();
            self.redraw_all();
        }
    }

    fn hide_at_once(&mut self) {
        self.stars.land();
        self.lock.clearing = false;
        self.lock.veil.jump(1.0);
    }

    pub fn advance_lock(&mut self) {
        self.lock.clearing &= self.stars.clears_for_lock();
        let covers = self.lock.on && (self.lock.alpha() > 0.0 || self.stars.left_for_lock());
        let goal = f64::from(u8::from(covers));
        self.lock.veil.advance(goal, self.clock.now().into());
    }

    pub fn count_covered(&mut self, output: &Output) {
        let awaited = self.lock.pending.is_some() || self.lock.before_sleep;
        if !awaited || !self.lock.hides_everything() {
            return;
        }
        match self
            .lock
            .covered
            .iter_mut()
            .find(|(other, _)| other == output)
        {
            Some((_, frames)) => *frames = frames.saturating_add(1),
            None => self.lock.covered.push((output.clone(), 1)),
        }
        let seen = |output: &Output| {
            self.lock
                .covered
                .iter()
                .any(|(other, frames)| other == output && *frames >= FRAMES_UNTIL_SEEN)
        };
        if self.space.outputs().all(seen) {
            self.confirm_lock();
            self.sleep_when_covered();
        }
    }

    pub fn keep_locked(&mut self) {
        if !self.lock.on || self.login.as_ref().is_some_and(Login::is_leaving) {
            return;
        }
        self.lock.surfaces.retain(|(_, surface)| surface.alive());
        if !self.lock.is_owned() && self.guard.is_idle(Ward::Locker) {
            self.start(Ward::Locker);
        }
        self.refresh_keyboard();
        let under = self.lock_under(self.pointer_location());
        let pointer = self.seat.get_pointer();
        if pointer
            .is_some_and(|pointer| pointer.current_focus() != under.map(|(surface, _)| surface))
        {
            self.refresh_pointer();
        }
    }

    pub fn fit_lock(&self) {
        for (output, surface) in &self.lock.surfaces {
            if let Some(area) = self.space.output_geometry(output) {
                let size = (area.size.w.max(0) as u32, area.size.h.max(0) as u32);
                surface.with_pending_state(|state| state.size = Some(size.into()));
                surface.send_configure();
            }
        }
    }

    pub fn lock_target(&self) -> Option<WlSurface> {
        let main = self.main_output();
        main.and_then(|output| self.lock.surface_on(&output))
            .or_else(|| {
                let mut surfaces = self.lock.surfaces.iter();
                let (_, surface) = surfaces.find(|(_, surface)| surface.alive())?;
                Some(surface.wl_surface())
            })
            .cloned()
    }

    pub fn lock_under(&self, at: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.output_under(at).next()?;
        let corner = self.space.output_geometry(output)?.loc;
        let surface = self.lock.surface_on(output)?;
        under_from_surface_tree(surface, at, corner, WindowSurfaceType::ALL)
            .map(|(surface, corner)| (surface, corner.to_f64()))
    }
}

fn hex([r, g, b, _]: Rgba) -> String {
    format!("{r:02x}{g:02x}{b:02x}")
}

pub fn locker_look() -> Vec<String> {
    let theme = theme();
    let mut look: Vec<String> = [
        "--ignore-empty-password",
        "--show-failed-attempts",
        "--indicator-idle-visible",
        "--indicator-radius=84",
        "--indicator-thickness=6",
    ]
    .map(String::from)
    .into();
    look.push(format!("--font={LOCK_FONT}"));
    let clear = "00000000".to_owned();
    for (part, color) in [
        ("color", hex(theme.backdrop)),
        ("inside-color", hex(theme.panel)),
        ("inside-clear-color", hex(theme.panel)),
        ("inside-caps-lock-color", hex(theme.panel)),
        ("inside-ver-color", hex(theme.panel)),
        ("inside-wrong-color", hex(theme.panel)),
        ("ring-color", hex(theme.raised)),
        ("ring-clear-color", hex(theme.muted)),
        ("ring-caps-lock-color", hex(theme.muted)),
        ("ring-ver-color", hex(theme.accent)),
        ("ring-wrong-color", hex(WRONG)),
        ("key-hl-color", hex(theme.accent)),
        ("bs-hl-color", hex(theme.muted)),
        ("separator-color", clear.clone()),
        ("line-color", clear.clone()),
        ("line-clear-color", clear.clone()),
        ("line-caps-lock-color", clear.clone()),
        ("line-ver-color", clear.clone()),
        ("line-wrong-color", clear),
        ("text-color", hex(theme.text)),
        ("text-clear-color", hex(theme.text)),
        ("text-caps-lock-color", hex(theme.text)),
        ("text-ver-color", hex(theme.text)),
        ("text-wrong-color", hex(theme.text)),
    ] {
        look.push(format!("--{part}={color}"));
    }
    look
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_written_the_way_the_locker_reads_them() {
        assert_eq!(hex([1, 160, 255, 9]), "01a0ff");
    }
}
