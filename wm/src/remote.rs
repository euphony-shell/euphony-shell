use std::{
    error::Error,
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::net::{UnixListener, UnixStream},
    },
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
    Film(&'a str),
    Share(&'a str),
    Filmed(&'a str),
    Unfilmed(&'a str),
    Copying(&'a str, &'a str),
    Copied,
    Next,
    Cut,
    Watch,
    Lock,
    Unlock,
    Noted(&'a str),
    Learn,
    Turn(&'a str),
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
            Some(("film", wish)) => Some(Self::Film(wish)),
            Some(("share", wish)) => Some(Self::Share(wish)),
            Some(("filmed", path)) => Some(Self::Filmed(path)),
            Some(("unfilmed", reason)) => Some(Self::Unfilmed(reason)),
            Some(("copying", rest)) => rest
                .split_once(' ')
                .filter(|(percent, _)| percent.parse::<u32>().is_ok_and(|percent| percent <= 100))
                .map(|(percent, name)| Self::Copying(percent, name)),
            None if text == "copied" => Some(Self::Copied),
            Some(("turn", page)) => Some(Self::Turn(page)),
            None if text == "learn" => Some(Self::Learn),
            None if text == "next" => Some(Self::Next),
            None if text == "cut" => Some(Self::Cut),
            None if text == "lock" => Some(Self::Lock),
            None if text == "unlock" => Some(Self::Unlock),
            Some(("noted", app)) => Some(Self::Noted(app)),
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
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        return Ok(PostAction::Continue);
                    }
                    Ok(0) | Err(_) => {
                        state.recorder_left(stream);
                        state.learner = state.learner.filter(|fd| *fd != stream.as_raw_fd());
                        return Ok(PostAction::Remove);
                    }
                    Ok(length) => length,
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
        let harmless = matches!(
            request,
            Request::Watch | Request::Unlock | Request::Noted(_)
        );
        if self.lock.is_on() && !harmless {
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
            Request::Unlock => {
                self.force_open();
                if let Err(error) = (&*stream).write_all(b"unlocked\n") {
                    eprintln!("cannot answer about the lock: {error}");
                }
            }
            Request::Noted(app) => {
                if self.lock.is_on() {
                    let app = app.replace('\t', " ");
                    self.watchers.tell(&format!("noted\t{app}\n"));
                }
            }
            Request::Learn => self.learner = Some(stream.as_raw_fd()),
            Request::Turn(page) => self.watchers.tell(&format!("turn\t{page}\n")),
            Request::Picture(path) => self.offer_picture(Path::new(path)),
            Request::Film(wish) => self.start_film(wish, stream),
            Request::Share(wish) => self.start_sharing(wish, stream),
            Request::Next => self.want_shot(stream),
            Request::Cut => self.cut_film(),
            Request::Filmed(path) => self.watchers.tell(&format!("filmed\t{path}\n")),
            Request::Unfilmed(reason) => self.watchers.tell(&format!("unfilmed\t{reason}\n")),
            Request::Copying(percent, name) => {
                let name = name.replace('\t', " ");
                self.watchers.tell(&format!("copying\t{percent}\t{name}\n"));
            }
            Request::Copied => self.watchers.tell("copying\n"),
            Request::Watch => match stream.try_clone() {
                Ok(stream) => {
                    self.watchers.streams.push(stream);
                    self.watchers.told.clear();
                    self.announce_film();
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
        assert_eq!(Request::parse("next"), Some(Request::Next));
        assert_eq!(Request::parse("cut"), Some(Request::Cut));
        assert_eq!(Request::parse("learn"), Some(Request::Learn));
        assert_eq!(Request::parse("turn a"), Some(Request::Turn("a")));
        assert_eq!(Request::parse("unlock"), Some(Request::Unlock));
        assert_eq!(Request::parse("noted a b"), Some(Request::Noted("a b")));
        assert_eq!(
            Request::parse("film eDP-1 0 0 640 480"),
            Some(Request::Film("eDP-1 0 0 640 480"))
        );
        assert_eq!(
            Request::parse("share window abc"),
            Some(Request::Share("window abc"))
        );
        assert_eq!(Request::parse("watch closely"), None);
        assert_eq!(Request::parse("focus"), None);
        assert_eq!(Request::parse("erase everything"), None);
    }
}
