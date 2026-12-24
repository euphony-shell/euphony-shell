use std::{
    env,
    io::{self, Read, Write},
    os::{
        fd::{AsFd, BorrowedFd},
        unix::net::UnixStream,
    },
    path::Path,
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

#[derive(Debug, PartialEq, Eq)]
pub enum News {
    Status(Status),
    Bump(String),
    Theme,
    Key(Key),
    Saved(String),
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
            "theme" => return Some(Self::Theme),
            "saved" => return Some(Self::Saved(fields.next()?.into())),
            "key" => return Key::parse(fields.next()?).map(Self::Key),
            "bump" => return Some(Self::Bump(fields.next()?.into())),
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
        let path = Path::new(&folder).join(format!("euphony-{display}"));
        Ok(Self {
            stream: UnixStream::connect(path)?,
            unread: Vec::new(),
        })
    }

    pub fn ask(&mut self, request: &str) -> io::Result<()> {
        self.stream.write_all(format!("{request}\n").as_bytes())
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
        assert_eq!(News::parse("bump\teDP-1"), Some(News::Bump("eDP-1".into())));
        assert_eq!(
            News::parse("screen\teDP-1\tupside down\t0\t0\t1\tours\taway\t\t"),
            None
        );
        assert_eq!(News::parse("theme"), Some(News::Theme));
        assert_eq!(News::parse("nonsense"), None);
    }
}
