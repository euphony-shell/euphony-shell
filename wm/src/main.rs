#[macro_use]
extern crate euphony_ui;

use std::{error::Error, panic, process::ExitCode};

use euphony_shell::{
    config::{HEALTHY_AFTER, LOG_PATIENCE, SHARE_SESSION, TERMINAL},
    gpus,
    guard::Ward,
    hardware,
    lock::tell_session,
    login::{Login, Purpose},
    rank,
    state::Euphony,
};
use euphony_ui::log::{finish, write_aside};

fn main() -> ExitCode {
    write_aside();
    let report = panic::take_hook();
    panic::set_hook(Box::new(move |news| {
        finish(LOG_PATIENCE);
        report(news);
    }));
    let code = start();
    finish(LOG_PATIENCE);
    code
}

fn start() -> ExitCode {
    gpus::stop_driver_record();
    rank::make_room();
    let command = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let purpose = if command == "login" {
        Purpose::Login
    } else {
        Purpose::Desktop
    };
    let command = if command.is_empty() {
        TERMINAL
    } else {
        &command
    };
    match run(command, purpose) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(3),
        Err(error) => {
            log!("Euphony Shell cannot start: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: &str, purpose: Purpose) -> Result<bool, Box<dyn Error>> {
    let (mut event_loop, mut state) = hardware::start(purpose)?;
    state.darken_when_idle(state.night_limit());
    if purpose == Purpose::Desktop {
        tell_session(false);
        state.start(Ward::Components);
        state.follow_mode();
        state.prove_health(HEALTHY_AFTER);
        state.dress_login();
        state.launch(SHARE_SESSION);
        state.launch(command);
    }
    event_loop.run(None, &mut state, Euphony::after_events)?;
    let left = state.login.as_ref().is_none_or(Login::is_leaving);
    Ok(left && !state.failed)
}
