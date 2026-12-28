use std::io;

use euphony_ui::vitals::is_plugged;
use smithay::reexports::{
    calloop::{Interest, LoopHandle, Mode, PostAction, generic::Generic},
    udev::MonitorBuilder,
};

use crate::{config::FOLLOW_MODE, state::Euphony};

pub fn watch(handle: &LoopHandle<'static, Euphony>) -> io::Result<()> {
    let news = MonitorBuilder::new()?
        .match_subsystem("power_supply")?
        .listen()?;
    handle
        .insert_source(
            Generic::new(news, Interest::READ, Mode::Level),
            |_, news, state| {
                if news.iter().count() > 0 {
                    state.look_at_charger();
                    state.watchers.tell("power\n");
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(())
}

impl Euphony {
    pub fn look_at_charger(&mut self) {
        let plugged = is_plugged();
        if plugged != self.plugged {
            self.plugged = plugged;
            self.follow_mode();
        }
    }

    pub fn follow_mode(&mut self) {
        if self.login.is_some() {
            return;
        }
        self.launch(FOLLOW_MODE);
        self.sleep_when_idle(self.sleep_limit());
    }
}
