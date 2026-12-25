mod backdrop;
mod capture;
mod frames;
mod momento_window;
mod notch_window;
mod orbit_window;
mod wayland;

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    match std::env::args().nth(1).as_deref() {
        None => notch_window::run(),
        Some("orbit") => orbit_window::run(),
        Some("momento") => momento_window::run(
            std::env::args()
                .nth(2)
                .ok_or("usage: euphony-ui momento SCREEN")?,
        ),
        Some("updates") => euphony_ui::updates::run(),
        Some(other) => Err(format!("unknown command: {other}").into()),
    }
}
