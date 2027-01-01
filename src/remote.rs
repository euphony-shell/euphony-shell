use std::{
    env,
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::{
        fd::{AsFd, BorrowedFd},
        unix::net::UnixStream,
    },
    path::Path,
    time::Duration,
};

use crate::level::Key;

const CHUNK: usize = 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Free,
    Filled,
    Covered,
    Choosing,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub screen: String,
    pub mode: Mode,
    pub stars: usize,
    pub desk: usize,
    pub desks: usize,
    pub controls: bool,
    pub active: bool,
    pub window: String,
    pub title: String,
}

const SOCKETS: &str = "euphony-";
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq)]
pub enum News {
    Status(Status),
    Lock(bool),
    Bump(String),
    Theme,
    Style,
    Settings,
    Shortcuts,
    Learned(String),
    Turn(String),
    Key(Key),
    Saved(String),
    Filming(Option<(String, Duration)>),
    Filmed(String),
    Unfilmed(String),
    Copying(Option<(u32, String)>),
    Power,
    Noted(String),
}

pub struct Remote {
    stream: UnixStream,
    unread: Vec<u8>,
}

impl News {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split('\t');
        match fields.next()? {
            "screen" => {}
            "power" => return Some(Self::Power),
            "noted" => return Some(Self::Noted(fields.next()?.into())),
            "copying" => {
                let Some(percent) = fields.next() else {
                    return Some(Self::Copying(None));
                };
                let percent = percent.parse().ok()?;
                return Some(Self::Copying(Some((percent, fields.next()?.into()))));
            }
            "theme" => return Some(Self::Theme),
            "style" => return Some(Self::Style),
            "settings" => return Some(Self::Settings),
            "shortcuts" => return Some(Self::Shortcuts),
            "learned" => return Some(Self::Learned(fields.next()?.into())),
            "turn" => return Some(Self::Turn(fields.next()?.into())),
            "saved" => return Some(Self::Saved(fields.next()?.into())),
            "key" => return Key::parse(fields.next()?).map(Self::Key),
            "locked" => return Some(Self::Lock(true)),
            "opened" => return Some(Self::Lock(false)),
            "bump" => return Some(Self::Bump(fields.next()?.into())),
            "filmed" => return Some(Self::Filmed(fields.next()?.into())),
            "unfilmed" => return Some(Self::Unfilmed(fields.next()?.into())),
            "filming" => {
                let Some(screen) = fields.next() else {
                    return Some(Self::Filming(None));
                };
                let since = Duration::from_secs(fields.next()?.parse().ok()?);
                return Some(Self::Filming(Some((screen.into(), since))));
            }
            _ => return None,
        }
        Some(Self::Status(Status {
            screen: fields.next()?.into(),
            mode: match fields.next()? {
                "free" => Mode::Free,
                "filled" => Mode::Filled,
                "covered" => Mode::Covered,
                "choosing" => Mode::Choosing,
                _ => return None,
            },
            stars: fields.next()?.parse().ok()?,
            desk: fields.next()?.parse().ok()?,
            desks: fields.next()?.parse().ok()?,
            controls: fields.next()? == "ours",
            active: fields.next()? == "here",
            window: fields.next()?.into(),
            title: fields.next()?.into(),
        }))
    }
}

impl Remote {
    pub fn connect() -> io::Result<Self> {
        let missing = |name| io::Error::other(format!("{name} is not set"));
        let folder = env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| missing("XDG_RUNTIME_DIR"))?;
        let display = env::var("WAYLAND_DISPLAY").map_err(|_| missing("WAYLAND_DISPLAY"))?;
        let path = Path::new(&folder).join(format!("{SOCKETS}{display}"));
        Ok(Self {
            stream: UnixStream::connect(path)?,
            unread: Vec::new(),
        })
    }

    pub fn unlock() -> io::Result<()> {
        let missing = || io::Error::other("XDG_RUNTIME_DIR is not set");
        let folder = env::var_os("XDG_RUNTIME_DIR").ok_or_else(missing)?;
        for entry in std::fs::read_dir(folder)?.flatten() {
            if !entry.file_name().to_string_lossy().starts_with(SOCKETS) {
                continue;
            }
            let Ok(stream) = UnixStream::connect(entry.path()) else {
                continue;
            };
            stream.set_read_timeout(Some(PATIENCE))?;
            let mut remote = Self {
                stream,
                unread: Vec::new(),
            };
            remote.ask("unlock")?;
            if remote.answers()?.next().as_deref() == Some("unlocked") {
                return Ok(());
            }
        }
        Err(io::Error::other("no Euphony answered"))
    }

    pub fn ask(&mut self, request: &str) -> io::Result<()> {
        self.stream.write_all(format!("{request}\n").as_bytes())
    }

    pub fn tell(mut self, requests: &[&str]) -> io::Result<()> {
        for request in requests {
            self.ask(request)?;
        }
        self.stream.shutdown(Shutdown::Write)?;
        self.stream.set_read_timeout(Some(PATIENCE))?;
        let mut rest = [0; CHUNK];
        while matches!(self.stream.read(&mut rest), Ok(1..)) {}
        Ok(())
    }

    pub fn answers(&self) -> io::Result<impl Iterator<Item = String> + use<>> {
        let lines = BufReader::new(self.stream.try_clone()?).lines();
        Ok(lines.map_while(Result::ok))
    }

    pub fn watch(mut self) -> io::Result<Self> {
        self.ask("watch")?;
        self.stream.set_nonblocking(true)?;
        Ok(self)
    }

    pub fn news(&mut self) -> io::Result<Vec<News>> {
        let mut chunk = [0; CHUNK];
        loop {
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(length) => self.unread.extend(&chunk[..length]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => return Err(error),
            }
        }
        let mut news = Vec::new();
        while let Some(end) = self.unread.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.unread.drain(..=end).collect();
            news.extend(News::parse(
                String::from_utf8_lossy(&line).trim_end_matches('\n'),
            ));
        }
        Ok(news)
    }
}

impl AsFd for Remote {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_message_waits_until_the_shell_has_read_it() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let shell = std::thread::spawn(move || {
            let mut heard = String::new();
            BufReader::new(&theirs).read_to_string(&mut heard).unwrap();
            heard
        });
        let remote = Remote {
            stream: ours,
            unread: Vec::new(),
        };
        remote.tell(&["focus a", "turn b"]).unwrap();
        assert_eq!(shell.join().unwrap(), "focus a\nturn b\n");
    }

    #[test]
    fn lines_from_the_shell_are_understood() {
        let line = "screen\teDP-1\tfilled\t2\t1\t3\tours\there\tabc\tMy window";
        let Some(News::Status(status)) = News::parse(line) else {
            panic!("not a status");
        };
        assert_eq!((status.mode, status.stars), (Mode::Filled, 2));
        assert_eq!((status.desk, status.desks), (1, 3));
        assert!(status.controls && status.active);
        assert_eq!((&*status.screen, &*status.window), ("eDP-1", "abc"));
        assert_eq!(status.title, "My window");
        assert_eq!(News::parse("locked"), Some(News::Lock(true)));
        assert_eq!(News::parse("opened"), Some(News::Lock(false)));
        assert_eq!(News::parse("bump\teDP-1"), Some(News::Bump("eDP-1".into())));
        assert_eq!(
            News::parse("screen\teDP-1\tupside down\t0\t0\t1\tours\taway\t\t"),
            None
        );
        assert_eq!(News::parse("theme"), Some(News::Theme));
        assert_eq!(News::parse("style"), Some(News::Style));
        assert_eq!(News::parse("copying"), Some(News::Copying(None)));
        assert_eq!(
            News::parse("copying\t42\tBig file.iso"),
            Some(News::Copying(Some((42, "Big file.iso".into()))))
        );
        assert_eq!(News::parse("copying\tmany\tx"), None);
        assert_eq!(News::parse("filming"), Some(News::Filming(None)));
        let film = Some(("eDP-1".into(), Duration::from_secs(75)));
        assert_eq!(News::parse("filming\teDP-1\t75"), Some(News::Filming(film)));
        assert_eq!(News::parse("settings"), Some(News::Settings));
        let learned = Some(News::Learned("Super+T".into()));
        assert_eq!(News::parse("learned\tSuper+T"), learned);
        assert_eq!(News::parse("turn\ta"), Some(News::Turn("a".into())));
        assert_eq!(News::parse("noted\tCore"), Some(News::Noted("Core".into())));
        assert_eq!(News::parse("nonsense"), None);
    }
}
