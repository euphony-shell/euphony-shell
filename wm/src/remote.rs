use std::{
    error::Error,
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
};

use smithay::{
    desktop::Window,
    output::Output,
    reexports::{
        calloop::{Interest, LoopHandle, Mode, PostAction, generic::Generic},
        wayland_protocols::xdg::shell::server::xdg_toplevel::State,
    },
};

use crate::{
    clients::{is_filled, is_fullscreen},
    input::LEFT_BUTTON,
    state::Euphony,
    switcher::Parallax,
    titles::{Hit, has_own_buttons},
};

const LONGEST_REQUEST: usize = 256;

pub struct Remote {
    path: PathBuf,
}

#[derive(Default)]
pub struct Watchers {
    streams: Vec<UnixStream>,
    told: Vec<String>,
}

#[derive(Debug, PartialEq)]
enum Request<'a> {
    Focus(&'a str),
    Close(&'a str),
    Maximize(&'a str),
    Minimize(&'a str),
    Restore(&'a str),
    Drag(&'a str),
    Picture(&'a str),
    Watch,
    Lock,
}

impl<'a> Request<'a> {
    fn parse(text: &'a str) -> Option<Self> {
        match text.split_once(' ') {
            Some(("focus", window)) => Some(Self::Focus(window)),
            Some(("close", window)) => Some(Self::Close(window)),
            Some(("maximize", window)) => Some(Self::Maximize(window)),
            Some(("minimize", window)) => Some(Self::Minimize(window)),
            Some(("restore", screen)) => Some(Self::Restore(screen)),
            Some(("drag", window)) => Some(Self::Drag(window)),
            Some(("picture", path)) => Some(Self::Picture(path)),
            None if text == "lock" => Some(Self::Lock),
            None if text == "watch" => Some(Self::Watch),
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
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        handle.insert_source(
            Generic::new(listener, Interest::READ, Mode::Level),
            |_, listener, state| {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if let Err(error) = state.serve(stream) {
                            eprintln!("cannot serve a component: {error}");
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                    Err(error) => eprintln!("cannot accept a component: {error}"),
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

impl Watchers {
    pub fn tell(&mut self, news: &str) {
        self.streams
            .retain_mut(|stream| stream.write_all(news.as_bytes()).is_ok());
    }
}

impl Euphony {
    fn serve(&mut self, stream: UnixStream) -> Result<(), Box<dyn Error>> {
        stream.set_nonblocking(true)?;
        let mut unread: Vec<u8> = Vec::new();
        self.handle.insert_source(
            Generic::new(stream, Interest::READ, Mode::Level),
            move |_, stream, state| {
                let mut chunk = [0; LONGEST_REQUEST];
                let length = match (&**stream).read(&mut chunk) {
                    Ok(0) => return Ok(PostAction::Remove),
                    Ok(length) => length,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        return Ok(PostAction::Continue);
                    }
                    Err(_) => return Ok(PostAction::Remove),
                };
                unread.extend(&chunk[..length]);
                while let Some(end) = unread.iter().position(|&byte| byte == b'\n') {
                    let line: Vec<u8> = unread.drain(..=end).collect();
                    state.obey(&line[..end], stream);
                }
                Ok(if unread.len() > LONGEST_REQUEST {
                    PostAction::Remove
                } else {
                    PostAction::Continue
                })
            },
        )?;
        Ok(())
    }

    fn obey(&mut self, line: &[u8], stream: &UnixStream) {
        let Some(request) = std::str::from_utf8(line).ok().and_then(Request::parse) else {
            eprintln!("ignored an unknown request");
            return;
        };
        if self.lock.is_on() && !matches!(request, Request::Watch) {
            return;
        }
        match request {
            Request::Focus(name) => {
                if let Some(window) = self.window_named(name) {
                    self.reveal(&window);
                }
            }
            Request::Close(name) => {
                if let Some(window) = self.window_named(name) {
                    self.ask_to_close(&window);
                }
            }
            Request::Maximize(name) => {
                if let Some(window) = self.window_named(name) {
                    let on = !is_filled(&window);
                    self.fill(&window, State::Maximized, on, None);
                }
            }
            Request::Minimize(name) => {
                if let Some(window) = self.window_named(name) {
                    self.minimize(&window);
                }
            }
            Request::Drag(name) => {
                let held = self
                    .seat
                    .get_pointer()
                    .is_some_and(|pointer| pointer.is_grabbed());
                if let Some(window) = self.window_named(name).filter(|_| held) {
                    self.focus(Some(window.clone()));
                    self.press_frame(&window, &Hit::Title, LEFT_BUTTON, self.clock.now().into());
                }
            }
            Request::Restore(screen) => {
                if let Some(window) = self.stars.latest_on(screen) {
                    self.restore(&window);
                }
            }
            Request::Lock => self.lock_screen(),
            Request::Picture(path) => self.offer_picture(Path::new(path)),
            Request::Watch => match stream.try_clone() {
                Ok(stream) => {
                    self.watchers.streams.push(stream);
                    self.watchers.told.clear();
                }
                Err(error) => eprintln!("cannot keep a component informed: {error}"),
            },
        }
    }

    pub fn inform_watchers(&mut self) {
        if self.watchers.streams.is_empty() {
            return;
        }
        let statuses: Vec<String> = self
            .space
            .outputs()
            .map(|output| self.status_of(output))
            .collect();
        let news: String = statuses
            .iter()
            .filter(|status| !self.watchers.told.contains(status))
            .cloned()
            .collect();
        if news.is_empty() {
            return;
        }
        self.watchers.told = statuses;
        self.watchers.tell(&news);
    }

    fn status_of(&self, output: &Output) -> String {
        let windows: Vec<&Window> = self
            .space
            .elements()
            .rev()
            .filter(|window| self.screen_of(window).as_ref() == Some(output))
            .collect();
        let shows = |test: fn(&Window) -> bool| windows.iter().find(|window| test(window)).copied();
        let covering = shows(is_fullscreen);
        let filling = shows(is_filled);
        let choosing = self
            .parallax
            .as_ref()
            .filter(|parallax| parallax.output == *output)
            .and_then(Parallax::chosen);
        if let Some(window) = choosing {
            return self.line_about(output, "choosing", Some(window));
        }
        let (mode, window) = match (covering, filling) {
            (Some(window), _) => ("covered", Some(window)),
            (None, Some(window)) => ("filled", Some(window)),
            (None, None) => ("free", None),
        };
        self.line_about(output, mode, window)
    }

    fn line_about(&self, output: &Output, mode: &str, window: Option<&Window>) -> String {
        let name = window
            .and_then(|window| self.name_of(window))
            .unwrap_or_default();
        let title: String = window
            .map(|window| self.title_of(window))
            .unwrap_or_default()
            .chars()
            .map(|letter| if letter.is_control() { ' ' } else { letter })
            .collect();
        let controls = if window.is_some_and(has_own_buttons) {
            "own"
        } else {
            "ours"
        };
        let active = if self.active_output().as_ref() == Some(output) {
            "here"
        } else {
            "away"
        };
        let screen = output.name();
        let stars = self.stars.count_on(&screen);
        let (desk, desks) = self.desks.position(output);
        format!(
            "screen\t{screen}\t{mode}\t{stars}\t{desk}\t{desks}\t{controls}\t{active}\t{name}\t{title}\n"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_requests_are_understood() {
        assert_eq!(Request::parse("focus abc"), Some(Request::Focus("abc")));
        assert_eq!(Request::parse("close abc"), Some(Request::Close("abc")));
        assert_eq!(Request::parse("drag abc"), Some(Request::Drag("abc")));
        assert_eq!(Request::parse("watch"), Some(Request::Watch));
        assert_eq!(Request::parse("watch closely"), None);
        assert_eq!(Request::parse("focus"), None);
        assert_eq!(Request::parse("erase everything"), None);
    }
}
