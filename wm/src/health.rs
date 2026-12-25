use std::{fs::File, time::Duration};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};

use crate::{config::HEALTH_MARK, state::Euphony};

impl Euphony {
    pub fn prove_health(&self, after: Duration) {
        let Some(mark) = std::env::var_os(HEALTH_MARK).filter(|mark| !mark.is_empty()) else {
            return;
        };
        let timer = Timer::from_duration(after);
        let waiting = self.handle.insert_source(timer, move |_, _, _| {
            if let Err(error) = File::create(&mark) {
                eprintln!("this version cannot be marked as healthy: {error}");
            }
            TimeoutAction::Drop
        });
        if let Err(error) = waiting {
            eprintln!("this version will not be marked as healthy: {error}");
        }
    }
}
