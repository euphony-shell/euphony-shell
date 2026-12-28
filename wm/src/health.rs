use std::{fs, time::Duration};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::{config::HEALTH_MARK, state::Euphony};

impl Euphony {
    pub fn prove_health(&self, after: Duration) {
        let timer = Timer::from_duration(after);
        let waiting = self.handle.insert_source(timer, move |_, _, state| {
            state.mark_healthy();
            TimeoutAction::Drop
        });
        if let Err(error) = waiting {
            eprintln!("this version will not be marked as healthy: {error}");
        }
    }

    pub fn mark_healthy(&self) {
        let mark = std::env::var_os(HEALTH_MARK).filter(|mark| !mark.is_empty());
        if let Some(Err(error)) = mark.map(|mark| fs::write(mark, "ready\n")) {
            eprintln!("this version cannot be marked as healthy: {error}");
        }
    }
}
