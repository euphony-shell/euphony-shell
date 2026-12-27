use std::{error::Error, process::ExitCode};

use euphony_shell::{
    config::{HEALTHY_AFTER, SHARE_SESSION, TERMINAL},
    guard::Ward,
    hardware,
    lock::tell_session,
    state::Euphony,
};

fn main() -> ExitCode {
    let command = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let command = if command.is_empty() {
        TERMINAL
    } else {
        &command
    };
    match run(command) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(3),
        Err(error) => {
            eprintln!("Euphony Shell cannot start: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: &str) -> Result<bool, Box<dyn Error>> {
    let (mut event_loop, mut state) = hardware::start()?;
    tell_session(false);
    state.start(Ward::Components);
    state.darken_when_idle(state.night_limit());
    state.follow_mode();
    state.prove_health(HEALTHY_AFTER);
    state.launch(SHARE_SESSION);
    state.launch(command);
    event_loop.run(None, &mut state, Euphony::after_events)?;
    Ok(!state.failed)
}
