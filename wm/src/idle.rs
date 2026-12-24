use std::time::{Duration, Instant};

use smithay::{
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_server::{DisplayHandle, protocol::wl_surface::WlSurface},
    },
    utils::IsAlive,
    wayland::{
        compositor::get_parent,
        idle_inhibit::{IdleInhibitHandler, IdleInhibitManagerState},
    },
};

use crate::state::{Euphony, owns};

pub struct Idle {
    since: Instant,
    watching: Vec<WlSurface>,
    _state: IdleInhibitManagerState,
}

impl Idle {
    pub fn new(display: &DisplayHandle) -> Self {
        Self {
            since: Instant::now(),
            watching: Vec::new(),
            _state: IdleInhibitManagerState::new::<Euphony>(display),
        }
    }

    pub fn touched(&mut self) {
        self.since = Instant::now();
    }
}

impl IdleInhibitHandler for Euphony {
    fn inhibit(&mut self, surface: WlSurface) {
        self.idle.watching.push(surface);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        if let Some(index) = self.idle.watching.iter().position(|held| *held == surface) {
            self.idle.watching.swap_remove(index);
            self.idle.touched();
        }
    }
}

impl Euphony {
    pub fn lock_when_idle(&mut self, after: Duration) {
        self.idle.touched();
        let timer = Timer::from_duration(after);
        let waiting = self.handle.insert_source(timer, move |_, _, state| {
            if state.is_watched() {
                state.idle.touched();
            }
            let left = after.saturating_sub(state.idle.since.elapsed());
            if !left.is_zero() {
                return TimeoutAction::ToDuration(left);
            }
            state.lock_screen();
            TimeoutAction::ToDuration(after)
        });
        if let Err(error) = waiting {
            eprintln!("the screen will not lock by itself: {error}");
        }
    }

    fn is_watched(&mut self) -> bool {
        self.idle.watching.retain(IsAlive::alive);
        self.idle.watching.iter().any(|surface| {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            self.space.elements().any(|window| owns(window, &root))
        })
    }
}
