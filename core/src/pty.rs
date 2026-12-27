use std::{
    ffi::{CStr, OsStr, OsString, c_char, c_int, c_ulong},
    fs::{File, OpenOptions},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{ffi::OsStrExt, fs::OpenOptionsExt, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

const READ_WRITE: c_int = 0o2;
const NO_TERMINAL: c_int = 0o400;
const CLOSED_ON_EXEC: c_int = 0o2000000;
const TAKE_TERMINAL: c_ulong = 0x540e;
const SET_SIZE: c_ulong = 0x5414;
const LETTERS_ARE_UTF8: u32 = 0o40000;
const LEFT: [&str; 6] = [
    "TERM_PROGRAM_VERSION",
    "VTE_VERSION",
    "WINDOWID",
    "COLUMNS",
    "LINES",
    "TERMCAP",
];

unsafe extern "C" {
    fn posix_openpt(flags: c_int) -> c_int;
    fn grantpt(terminal: c_int) -> c_int;
    fn unlockpt(terminal: c_int) -> c_int;
    fn ptsname_r(terminal: c_int, name: *mut c_char, length: usize) -> c_int;
    fn setsid() -> c_int;
    fn ioctl(file: c_int, request: c_ulong, ...) -> c_int;
    fn tcgetattr(file: c_int, settings: *mut [u32; 32]) -> c_int;
    fn tcsetattr(file: c_int, when: c_int, settings: *const [u32; 32]) -> c_int;
    fn tcgetpgrp(file: c_int) -> c_int;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Size {
    pub rows: u16,
    pub columns: u16,
    pub width: u16,
    pub height: u16,
}

pub struct Pty {
    pub file: File,
    pub child: Child,
}

fn check(result: c_int) -> io::Result<c_int> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

pub fn shell() -> OsString {
    let known = |shell: &OsString| Path::new(shell).is_file();
    std::env::var_os("SHELL")
        .filter(known)
        .unwrap_or_else(|| "/bin/sh".into())
}

impl Pty {
    pub fn open(words: &[OsString], folder: Option<&Path>, size: Size) -> io::Result<Self> {
        let flags = READ_WRITE | NO_TERMINAL | CLOSED_ON_EXEC;
        let own = unsafe { OwnedFd::from_raw_fd(check(posix_openpt(flags))?) };
        let raw = own.as_raw_fd();
        let mut name = [0; 128];
        unsafe {
            check(grantpt(raw))?;
            check(unlockpt(raw))?;
            if ptsname_r(raw, name.as_mut_ptr(), name.len()) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let name = unsafe { CStr::from_ptr(name.as_ptr()) };
        let other = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(NO_TERMINAL)
            .open(OsStr::from_bytes(name.to_bytes()))?;
        let mut settings = [0; 32];
        unsafe {
            check(tcgetattr(other.as_raw_fd(), &mut settings))?;
            settings[0] |= LETTERS_ARE_UTF8;
            check(tcsetattr(other.as_raw_fd(), 0, &settings))?;
        }
        let file = File::from(own);
        fit(&file, size)?;
        let shell = shell();
        let mut command = Command::new(words.first().unwrap_or(&shell));
        command.args(words.iter().skip(1));
        if let Some(folder) = folder.filter(|folder| folder.is_dir()) {
            command.current_dir(folder);
            command.env("PWD", folder);
        }
        for name in LEFT {
            command.env_remove(name);
        }
        command
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env("TERM_PROGRAM", "euphony-core")
            .stdin(Stdio::from(other.try_clone()?))
            .stdout(Stdio::from(other.try_clone()?))
            .stderr(Stdio::from(other));
        unsafe {
            command.pre_exec(|| {
                check(setsid())?;
                check(ioctl(0, TAKE_TERMINAL, 0)).map(|_| ())
            });
        }
        let child = command.spawn()?;
        Ok(Self { file, child })
    }
}

pub fn fit(file: &File, size: Size) -> io::Result<()> {
    check(unsafe { ioctl(file.as_raw_fd(), SET_SIZE, &raw const size) }).map(|_| ())
}

pub fn front(file: &File) -> Option<u32> {
    let group = unsafe { tcgetpgrp(file.as_raw_fd()) };
    u32::try_from(group).ok().filter(|group| *group > 0)
}

pub fn folder_of(process: u32) -> Option<PathBuf> {
    let place = std::fs::read_link(format!("/proc/{process}/cwd")).ok()?;
    place.is_dir().then_some(place)
}

pub fn name_of(process: u32) -> Option<String> {
    let name = std::fs::read_to_string(format!("/proc/{process}/comm")).ok()?;
    Some(name.trim().into())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    const SIZE: Size = Size {
        rows: 7,
        columns: 33,
        width: 330,
        height: 140,
    };

    fn read_until(pty: &mut Pty, wanted: &str) -> String {
        let mut words = String::new();
        let mut piece = [0; 4096];
        while !words.contains(wanted) {
            match pty.file.read(&mut piece) {
                Ok(count) if count > 0 => words += &String::from_utf8_lossy(&piece[..count]),
                _ => break,
            }
        }
        words
    }

    #[test]
    fn a_program_gets_a_real_terminal() {
        let script =
            "stty size; echo $TERM; pwd; stty -a | grep -o ' iutf8'; tty; read x; echo got $x";
        let words = ["/bin/sh", "-c", script].map(OsString::from);
        let mut pty = Pty::open(&words, Some(Path::new("/usr")), SIZE).unwrap();
        let begun = read_until(&mut pty, "/dev/pts/");
        for wanted in ["7 33", "xterm-256color", "/usr", " iutf8"] {
            assert!(begun.contains(wanted), "{wanted} {begun}");
        }
        assert_eq!(front(&pty.file), Some(pty.child.id()));
        assert_eq!(folder_of(pty.child.id()), Some("/usr".into()));
        assert_eq!(name_of(pty.child.id()).as_deref(), Some("sh"));
        pty.file.write_all(b"hello\r").unwrap();
        assert!(read_until(&mut pty, "got hello").contains("got hello"));
        assert!(pty.child.wait().unwrap().success());
    }

    #[test]
    fn a_missing_program_is_reported() {
        let words = ["/no/such/program"].map(OsString::from);
        assert!(Pty::open(&words, None, SIZE).is_err());
    }
}
