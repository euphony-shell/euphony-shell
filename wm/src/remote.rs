use std::{
    cell::Cell,
    error::Error,
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    net::Shutdown,
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};

use smithay::{
    desktop::Window,
    output::Output,
    reexports::{
        calloop::{Interest, LoopHandle, Mode, PostAction, generic::Generic},
        rustix::net::sockopt::socket_peercred,
        wayland_protocols::xdg::shell::server::xdg_toplevel::State,
    },
};

use crate::{
    clients::{is_filled, is_fullscreen},
    config::UNTRUSTED_CALLERS,
    input::LEFT_BUTTON,
    state::Euphony,
    switcher::Parallax,
    titles::{Hit, has_own_buttons},
    trust::is_ours,
};

const LONGEST_REQUEST: usize = 256;
const READS_AT_ONCE: usize = 8;

static REFUSED: AtomicBool = AtomicBool::new(false);

pub struct Remote {
    path: PathBuf,
}

#[derive(Default)]
pub struct Watchers {
    streams: Vec<(RawFd, UnixStream)>,
    told: Vec<String>,
}

struct Stranger(Rc<Cell<usize>>);

impl Drop for Stranger {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(1));
    }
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

    fn is_public(&self) -> bool {
        matches!(self, Self::Lock | Self::Unlock)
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
        let strangers = Rc::new(Cell::new(0));
        let mut crowded = false;
        handle.insert_source(
            Generic::new(listener, Interest::READ, Mode::Level),
            move |_, listener, state| {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let peer = socket_peercred(&stream);
                        let stranger = match peer.is_ok_and(|peer| is_ours(peer.pid.as_raw_pid())) {
                            true => None,
                            false if strangers.get() < UNTRUSTED_CALLERS => {
                                strangers.set(strangers.get() + 1);
                                Some(Stranger(strangers.clone()))
                            }
                            false => {
                                if !std::mem::replace(&mut crowded, true) {
                                    log!("refused a program, too many are calling");
                                }
                                return Ok(PostAction::Continue);
                            }
                        };
                        if let Err(error) = state.serve(stream, stranger) {
                            log!("cannot serve a component: {error}");
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                    Err(error) => log!("cannot accept a component: {error}"),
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
        self.streams.retain_mut(|(_, stream)| {
            let told = stream.write_all(news.as_bytes()).is_ok();
            if !told {
                let _ = stream.shutdown(Shutdown::Both);
            }
            told
        });
    }
}

impl Euphony {
    fn serve(
        &mut self,
        stream: UnixStream,
        stranger: Option<Stranger>,
    ) -> Result<(), Box<dyn Error>> {
        stream.set_nonblocking(true)?;
        let mut unread: Vec<u8> = Vec::new();
        self.handle.insert_source(
            Generic::new(stream, Interest::READ, Mode::Level),
            move |_, stream, state| {
                let trusted = stranger.is_none();
                let mut chunk = [0; LONGEST_REQUEST];
                for _ in 0..READS_AT_ONCE {
                    let length = match (&**stream).read(&mut chunk) {
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                        Ok(0) | Err(_) => 0,
                        Ok(length) => length,
                    };
                    unread.extend(&chunk[..length]);
                    let mut welcome = length > 0;
                    while welcome {
                        let Some(end) = unread.iter().position(|&byte| byte == b'\n') else {
                            break;
                        };
                        let line: Vec<u8> = unread.drain(..=end).collect();
                        welcome = state.obey(&line[..end], stream, trusted);
                    }
                    if !welcome || unread.len() > LONGEST_REQUEST {
                        state.caller_left(stream);
                        return Ok(PostAction::Remove);
                    }
                }
                Ok(PostAction::Continue)
            },
        )?;
        Ok(())
    }

    fn caller_left(&mut self, stream: &UnixStream) {
        let caller = stream.as_raw_fd();
        self.recorder_left(stream);
        self.learner = self.learner.filter(|learner| *learner != caller);
        self.watchers
            .streams
            .retain(|(origin, _)| *origin != caller);
    }

    fn obey(&mut self, line: &[u8], stream: &UnixStream, trusted: bool) -> bool {
        let request = std::str::from_utf8(line).ok().and_then(Request::parse);
        let Some(request) = request.filter(|request| trusted || request.is_public()) else {
            if trusted {
                log!("ignored an unknown request");
            } else if !REFUSED.swap(true, Ordering::Relaxed) {
                let program = socket_peercred(stream)
                    .ok()
                    .and_then(|peer| fs::read_link(format!("/proc/{}/exe", peer.pid)).ok())
                    .unwrap_or_default();
                log!(
                    "refused a request from {}, it is not part of Euphony",
                    program.display()
                );
            }
            return trusted;
        };
        let harmless = matches!(
            request,
            Request::Watch | Request::Unlock | Request::Noted(_)
        );
        if self.lock.is_on() && !harmless {
            return true;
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
                let output = self.space.outputs().find(|output| output.name() == screen);
                let latest = output.and_then(|output| self.stars_on(output).last().cloned());
                if let Some(window) = latest {
                    self.restore(&window);
                }
            }
            Request::Lock => self.lock_screen(),
            Request::Unlock => {
                self.force_open();
                if let Err(error) = (&*stream).write_all(b"unlocked\n") {
                    log!("cannot answer about the lock: {error}");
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
                Ok(copy) => {
                    self.watchers.streams.push((stream.as_raw_fd(), copy));
                    self.watchers.told.clear();
                    self.announce_film();
                }
                Err(error) => log!("cannot keep a component informed: {error}"),
            },
        }
        true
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
            .filter(|parallax| self.is_served(&parallax.output, output))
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
        let here = self.active_output();
        let active = if here.is_some_and(|here| self.is_served(&here, output)) {
            "here"
        } else {
            "away"
        };
        let screen = output.name();
        let stars = self
            .stars_on(output)
            .filter(|window| !self.stars.flying(window))
            .count();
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
    fn who_stops_listening_is_told_to_call_again() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        let mut watchers = Watchers::default();
        let copy = ours.try_clone().unwrap();
        watchers.streams.push((ours.as_raw_fd(), copy));
        let news = "x".repeat(4096);
        for _ in 0..1000 {
            watchers.tell(&news);
        }
        assert!(watchers.streams.is_empty());
        let patience = std::time::Duration::from_secs(5);
        theirs.set_read_timeout(Some(patience)).unwrap();
        let mut heard = Vec::new();
        theirs.read_to_end(&mut heard).unwrap();
        assert!(!heard.is_empty());
    }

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

    #[test]
    fn programs_outside_euphony_may_only_lock_and_unlock() {
        let public = ["lock", "unlock"];
        for text in [
            "lock", "unlock", "watch", "learn", "next", "cut", "focus a", "noted a",
        ] {
            let request = Request::parse(text).unwrap();
            assert_eq!(request.is_public(), public.contains(&text), "{text}");
        }
    }
}
