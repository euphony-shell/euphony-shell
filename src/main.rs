mod backdrop;
mod capture;
mod flight;
mod frames;
mod notch_window;
mod orbit_window;
mod wayland;

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    match std::env::args().nth(1).as_deref() {
        None => notch_window::run(),
        Some("orbit") => orbit_window::run(),
        Some(other) => Err(format!("unknown command: {other}").into()),
    }
}
