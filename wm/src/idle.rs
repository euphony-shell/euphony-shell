use std::time::{Duration, Instant};

use smithay::{
    reexports::{
        calloop::{
            RegistrationToken,
            timer::{TimeoutAction, Timer},
        },
        wayland_server::{DisplayHandle, protocol::wl_surface::WlSurface},
    },
    utils::IsAlive,
    wayland::{
        compositor::get_parent,
        idle_inhibit::{IdleInhibitHandler, IdleInhibitManagerState},
    },
};

use crate::{
    config::SLEEP,
    state::{Euphony, owns},
};

pub struct Idle {
    since: Instant,
    night: Option<RegistrationToken>,
    sleep: Option<RegistrationToken>,
    watching: Vec<WlSurface>,
    _state: IdleInhibitManagerState,
}

impl Idle {
    pub fn new(display: &DisplayHandle) -> Self {
        Self {
            since: Instant::now(),
            night: None,
            sleep: None,
            watching: Vec::new(),
            _state: IdleInhibitManagerState::new::<Euphony>(display),
        }
    }

    pub fn touched(&mut self) {
        self.since = Instant::now();
    }
}

fn minutes(count: u32) -> Duration {
    Duration::from_secs(u64::from(count) * 60)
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
    pub fn night_limit(&self) -> Option<Duration> {
        self.choices.screens_off.map(minutes)
    }

    pub fn sleep_limit(&self) -> Option<Duration> {
        self.choices.sleep_when(self.plugged).map(minutes)
    }

    pub fn darken_when_idle(&mut self, after: Option<Duration>) {
        let old = self.idle.night.take();
        self.idle.night = self.when_idle(old, after, Self::fall_asleep);
    }

    pub fn sleep_when_idle(&mut self, after: Option<Duration>) {
        let old = self.idle.sleep.take();
        self.idle.sleep = self.when_idle(old, after, |state| state.launch(SLEEP));
    }

    fn when_idle(
        &mut self,
        old: Option<RegistrationToken>,
        after: Option<Duration>,
        act: fn(&mut Self),
    ) -> Option<RegistrationToken> {
        self.idle.touched();
        if let Some(timer) = old {
            self.handle.remove(timer);
        }
        let after = after?;
        let timer = Timer::from_duration(after);
        self.handle
            .insert_source(timer, move |_, _, state| {
                if state.is_watched() {
                    state.idle.touched();
                }
                let left = after.saturating_sub(state.idle.since.elapsed());
                if !left.is_zero() {
                    return TimeoutAction::ToDuration(left);
                }
                act(state);
                TimeoutAction::ToDuration(after)
            })
            .inspect_err(|error| eprintln!("nothing happens when nobody is there: {error}"))
            .ok()
    }

    fn is_watched(&mut self) -> bool {
        self.idle.watching.retain(IsAlive::alive);
        if self.lock.is_on() {
            return false;
        }
        if self.film.is_some() {
            return true;
        }
        self.idle.watching.iter().any(|surface| {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            self.space.elements().any(|window| owns(window, &root))
        })
    }
}
