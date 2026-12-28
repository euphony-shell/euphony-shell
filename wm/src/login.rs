use std::{process::ExitStatus, time::Duration};

use smithay::{
    backend::renderer::{
        Color32F,
        element::{Id, Kind, solid::SolidColorRenderElement},
        utils::{CommitCounter, with_renderer_surface_state},
    },
    output::Output,
    utils::{Physical, Rectangle, Size},
};

use crate::{
    config::{CURTAIN, NIGHT_STEP},
    state::Euphony,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Desktop,
    Login,
}

pub struct Login {
    level: f64,
    at: Duration,
    ready: bool,
    released: bool,
    leaving: bool,
    id: Id,
}

impl Login {
    pub fn new() -> Self {
        Self {
            level: 1.0,
            at: Duration::ZERO,
            ready: false,
            released: false,
            leaving: false,
            id: Id::new(),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    pub fn is_leaving(&self) -> bool {
        self.leaving
    }

    pub fn release(&mut self) {
        self.released = true;
    }

    fn goal(&self) -> f64 {
        f64::from(u8::from(self.leaving || !self.ready))
    }

    pub fn moving(&self) -> bool {
        self.level != self.goal()
    }

    fn advance(&mut self, now: Duration) {
        let time = now.saturating_sub(self.at).min(NIGHT_STEP);
        self.at = now;
        let step = time.as_secs_f64() / CURTAIN.as_secs_f64();
        let way = self.goal() - self.level;
        self.level += way.clamp(-step, step);
    }

    pub fn is_over(&self) -> bool {
        self.leaving && !self.moving()
    }

    pub fn curtain(&self, size: Size<i32, Physical>) -> Option<SolidColorRenderElement> {
        let alpha = (self.level * self.level * (3.0 - 2.0 * self.level)) as f32;
        (alpha > 0.0).then(|| {
            SolidColorRenderElement::new(
                self.id.clone(),
                Rectangle::from_size(size),
                CommitCounter::default(),
                Color32F::BLACK * alpha,
                Kind::Unspecified,
            )
        })
    }
}

impl Default for Login {
    fn default() -> Self {
        Self::new()
    }
}

impl Euphony {
    pub fn advance_login(&mut self) {
        let now = self.clock.now().into();
        if let Some(login) = &mut self.login {
            login.advance(now);
        }
    }

    pub fn notice_login(&mut self, output: &Output) {
        let Some(login) = self.login.as_mut().filter(|login| !login.ready) else {
            return;
        };
        let painted = self.lock.surface_on(output).is_some_and(|surface| {
            with_renderer_surface_state(surface, |state| state.buffer().is_some()) == Some(true)
        });
        if painted {
            login.ready = true;
            self.mark_healthy();
            self.redraw_all();
        }
    }

    pub fn login_ended(&mut self, status: Option<ExitStatus>) -> bool {
        let Some(login) = &mut self.login else {
            return false;
        };
        let released = std::mem::take(&mut login.released);
        let welcome = released && status.is_some_and(|status| status.success());
        if welcome {
            login.leaving = true;
            self.redraw_all();
        }
        welcome
    }

    pub fn finish_login(&mut self) {
        if self.login.as_ref().is_some_and(Login::is_over) {
            self.quit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curtain_opens_and_shuts_without_a_jump() {
        let mut login = Login::new();
        let mut now = Duration::from_secs(5);
        login.advance(now);
        assert!(login.level == 1.0 && !login.moving() && !login.is_over());
        login.ready = true;
        for goal in [0.0, 1.0] {
            login.leaving = goal == 1.0;
            let mut frames = 0;
            while login.moving() {
                let before = login.level;
                now += Duration::from_millis(if frames == 3 { 900 } else { 7 });
                login.advance(now);
                assert!((login.level - before).abs() < 0.11);
                frames += 1;
            }
            assert!(login.level == goal && frames > 40);
        }
        assert!(login.is_over());
    }
}
