use std::{env, io, os::unix::net::UnixDatagram, path::Path};

pub fn focus(window: &str) -> io::Result<()> {
    let missing = |name| io::Error::other(format!("{name} is not set"));
    let folder = env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| missing("XDG_RUNTIME_DIR"))?;
    let display = env::var("WAYLAND_DISPLAY").map_err(|_| missing("WAYLAND_DISPLAY"))?;
    let path = Path::new(&folder).join(format!("euphony-{display}"));
    UnixDatagram::unbound()?.send_to(format!("focus {window}").as_bytes(), path)?;
    Ok(())
}
