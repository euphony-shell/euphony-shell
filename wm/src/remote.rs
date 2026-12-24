use std::{
    error::Error,
    ffi::OsStr,
    fs, io,
    os::unix::net::UnixDatagram,
    path::{Path, PathBuf},
};

use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction, generic::Generic};

use crate::state::Euphony;

const LONGEST_REQUEST: usize = 256;

pub struct Remote {
    path: PathBuf,
}

#[derive(Debug, PartialEq)]
enum Request<'a> {
    Focus(&'a str),
}

impl<'a> Request<'a> {
    fn parse(text: &'a str) -> Option<Self> {
        match text.trim_end().split_once(' ')? {
            ("focus", identifier) => Some(Self::Focus(identifier)),
            _ => None,
        }
    }
}

impl Remote {
    pub fn listen(
        handle: &LoopHandle<'static, Euphony>,
        display: &OsStr,
    ) -> Result<Self, Box<dyn Error>> {
        let folder = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
        let mut name = OsStr::new("euphony-").to_owned();
        name.push(display);
        let path = Path::new(&folder).join(name);
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let socket = UnixDatagram::bind(&path)?;
        socket.set_nonblocking(true)?;
        handle.insert_source(
            Generic::new(socket, Interest::READ, Mode::Level),
            |_, socket, state| {
                let mut message = [0; LONGEST_REQUEST];
                match socket.recv(&mut message) {
                    Ok(length) => state.obey(&message[..length]),
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                    Err(error) => eprintln!("cannot read a request: {error}"),
                }
                Ok(PostAction::Continue)
            },
        )?;
        Ok(Self { path })
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Euphony {
    fn obey(&mut self, message: &[u8]) {
        let request = std::str::from_utf8(message).ok().and_then(Request::parse);
        match request {
            Some(Request::Focus(identifier)) => {
                if let Some(window) = self.window_named(identifier) {
                    self.reveal(&window);
                }
            }
            None => eprintln!("ignored an unknown request"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_requests_are_understood() {
        assert_eq!(Request::parse("focus abc\n"), Some(Request::Focus("abc")));
        assert_eq!(Request::parse("focus"), None);
        assert_eq!(Request::parse("erase everything"), None);
    }
}
