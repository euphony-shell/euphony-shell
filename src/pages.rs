use std::{
    env,
    ffi::{OsStr, OsString, c_int},
    fs::{self, File, Metadata, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStringExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::{config::READER_BYTES, paths::stem};

const KEEP_LENGTH: c_int = 1;

unsafe extern "C" {
    fn fallocate(file: c_int, mode: c_int, from: i64, length: i64) -> c_int;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    changed: SystemTime,
    size: u64,
    place: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Page {
    pub text: String,
    pub cut: bool,
    pub old: bool,
    pub stamp: Option<Stamp>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Changed,
    Locked,
    Failed(String),
}

fn stamp(facts: &Metadata) -> Option<Stamp> {
    Some(Stamp {
        changed: facts.modified().ok()?,
        size: facts.len(),
        place: facts.ino(),
    })
}

pub fn read(file: &Path) -> Result<Page, &'static str> {
    let gone = |_: io::Error| "This file cannot be opened";
    let facts = match file.metadata() {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let home = file.parent().is_some_and(Path::is_dir);
            let fresh = Page {
                text: String::new(),
                cut: false,
                old: false,
                stamp: None,
            };
            return home.then_some(fresh).ok_or("This file cannot be opened");
        }
        facts => facts.map_err(gone)?,
    };
    if !facts.is_file() {
        return Err("This is not a file with words");
    }
    let mut bytes = Vec::new();
    let mut open = File::open(file).map_err(gone)?.take(READER_BYTES + 1);
    open.read_to_end(&mut bytes).map_err(gone)?;
    let cut = bytes.len() as u64 > READER_BYTES;
    bytes.truncate(READER_BYTES as usize);
    if bytes.contains(&0) {
        return Err("This is not a file with words");
    }
    let (text, old) = match String::from_utf8(bytes) {
        Ok(text) => (text, false),
        Err(error) if cut && error.utf8_error().error_len().is_none() => {
            let end = error.utf8_error().valid_up_to();
            let mut bytes = error.into_bytes();
            bytes.truncate(end);
            (String::from_utf8(bytes).unwrap_or_default(), false)
        }
        Err(error) => (
            error.into_bytes().into_iter().map(char::from).collect(),
            true,
        ),
    };
    Ok(Page {
        text,
        cut,
        old,
        stamp: stamp(&facts),
    })
}

fn bytes_of(text: String, old: bool) -> Vec<u8> {
    if old {
        let bytes: Result<Vec<u8>, _> = text.chars().map(u8::try_from).collect();
        if let Ok(bytes) = bytes {
            return bytes;
        }
    }
    text.into_bytes()
}

pub fn save(
    file: &Path,
    text: String,
    old: bool,
    known: Option<Stamp>,
    force: bool,
) -> Result<Option<Stamp>, Refusal> {
    let failed = |error: io::Error| match error.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Refusal::Locked,
        ErrorKind::ResourceBusy => Refusal::Changed,
        _ => Refusal::Failed(error.to_string()),
    };
    let real = match file.canonicalize() {
        Ok(real) => real,
        Err(error) if error.kind() == ErrorKind::NotFound => file.to_owned(),
        Err(error) => return Err(failed(error)),
    };
    let facts = match real.metadata() {
        Ok(facts) => Some(facts),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(failed(error)),
    };
    if !force && facts.as_ref().and_then(stamp) != known {
        return Err(Refusal::Changed);
    }
    let bytes = bytes_of(text, old);
    write(&real, &bytes, facts.as_ref(), force).map_err(failed)?;
    Ok(real.metadata().ok().as_ref().and_then(stamp))
}

pub fn rescue(file: &Path, text: String, old: bool) -> io::Result<PathBuf> {
    let name = file.file_name().ok_or(ErrorKind::InvalidFilename)?;
    let bytes = bytes_of(text, old);
    let folders = [file.parent().map(PathBuf::from), env::home_dir()];
    let mut refused = ErrorKind::NotFound.into();
    for folder in folders.into_iter().flatten() {
        match set_aside(&folder, name, &bytes) {
            Err(error) => refused = error,
            kept => return kept,
        }
    }
    Err(refused)
}

fn set_aside(folder: &Path, name: &OsStr, bytes: &[u8]) -> io::Result<PathBuf> {
    let (start, ending) = name.as_encoded_bytes().split_at(stem(name, false));
    for number in 1.. {
        let mark = match number {
            1 => " (unsaved)".into(),
            _ => format!(" (unsaved {number})"),
        };
        let name = [start, mark.as_bytes(), ending].concat();
        let path = folder.join(OsString::from_vec(name));
        let mut options = OpenOptions::new();
        let mut open = match options.write(true).create_new(true).mode(0o600).open(&path) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            open => open?,
        };
        if let Err(error) = open.write_all(bytes).and_then(|()| open.sync_all()) {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
    unreachable!("there is always a free name")
}

fn make_room(file: &File, length: usize) -> io::Result<()> {
    if unsafe { fallocate(file.as_raw_fd(), KEEP_LENGTH, 0, length as i64) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if ![ErrorKind::StorageFull, ErrorKind::QuotaExceeded].contains(&error.kind()) {
        return Ok(());
    }
    file.set_len(file.metadata()?.len())?;
    Err(error)
}

fn fill(mut open: File, bytes: &[u8]) -> io::Result<()> {
    open.write_all(bytes)?;
    open.set_len(bytes.len() as u64)?;
    open.sync_all()
}

fn write(file: &Path, bytes: &[u8], facts: Option<&Metadata>, force: bool) -> io::Result<()> {
    let Some(facts) = facts else {
        let made = OpenOptions::new().write(true).create_new(true).open(file)?;
        return fill(made, bytes).inspect_err(|_| drop(fs::remove_file(file)));
    };
    let open = OpenOptions::new().write(true).open(file)?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let draft = file.with_file_name(format!(".{name}.poetics-{}", std::process::id()));
    let mut options = OpenOptions::new();
    let made = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&draft);
    let Ok(made) = made else {
        make_room(&open, bytes.len())?;
        return fill(open, bytes);
    };
    let alone = facts.nlink() == 1
        && made
            .metadata()
            .is_ok_and(|made| (made.uid(), made.gid()) == (facts.uid(), facts.gid()));
    let ready = made
        .set_permissions(facts.permissions())
        .and_then(|()| fill(made, bytes))
        .and_then(|()| {
            let now = file.metadata().ok();
            if !force && now.as_ref().and_then(stamp) != stamp(facts) {
                return Err(ErrorKind::ResourceBusy.into());
            }
            if alone {
                return fs::rename(&draft, file);
            }
            make_room(&open, bytes.len())
        });
    if ready.is_err() || alone {
        return ready.inspect_err(|_| drop(fs::remove_file(&draft)));
    }
    fill(open, bytes)?;
    fs::remove_file(&draft)
}

#[cfg(test)]
mod tests {
    use std::{
        fs::Permissions,
        os::unix::fs::{PermissionsExt, symlink},
    };

    use super::*;

    struct Shelf(PathBuf);

    impl Shelf {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("euphony-pages-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn put(&self, name: &str, content: &[u8]) -> PathBuf {
            let file = self.0.join(name);
            fs::write(&file, content).unwrap();
            file
        }
    }

    impl Drop for Shelf {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saving_keeps_the_rights_the_links_and_leaves_nothing_behind() {
        let shelf = Shelf::new("rights");
        let file = shelf.put("run.sh", b"one");
        fs::set_permissions(&file, Permissions::from_mode(0o751)).unwrap();
        let link = shelf.0.join("link");
        symlink("run.sh", &link).unwrap();
        let page = read(&link).unwrap();
        let stamp = save(&link, "two é".into(), page.old, page.stamp, false).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "two é");
        assert_eq!(file.metadata().unwrap().mode() & 0o777, 0o751);
        assert!(link.is_symlink());
        assert_eq!(fs::read_dir(&shelf.0).unwrap().count(), 2);
        save(&link, "three".into(), false, stamp, false).unwrap();
        let twin = shelf.0.join("twin");
        fs::hard_link(&file, &twin).unwrap();
        let stamp = read(&file).unwrap().stamp;
        save(&file, "4".into(), false, stamp, false).unwrap();
        assert_eq!(fs::read_to_string(&twin).unwrap(), "4");
    }

    #[test]
    fn what_others_wrote_is_never_lost_unasked() {
        let shelf = Shelf::new("others");
        let file = shelf.put("note", b"mine");
        let known = read(&file).unwrap().stamp;
        fs::write(&file, "somebody else").unwrap();
        let again = |force| save(&file, "me".into(), false, known, force);
        assert_eq!(again(false), Err(Refusal::Changed));
        assert_eq!(fs::read_to_string(&file).unwrap(), "somebody else");
        assert!(again(true).is_ok());
        let fresh = shelf.0.join("fresh");
        let page = read(&fresh).unwrap();
        assert_eq!((page.text.as_str(), page.stamp), ("", None));
        assert!(!fresh.exists());
        shelf.put("fresh", b"came first");
        let late = save(&fresh, "x".into(), false, None, false);
        assert_eq!(late, Err(Refusal::Changed));
    }

    #[test]
    fn a_full_drive_never_costs_the_old_words() {
        let file = format!("/dev/shm/euphony-pages-full-{}", std::process::id());
        fs::write(&file, "precious").unwrap();
        let open = OpenOptions::new().write(true).open(&file).unwrap();
        let huge = make_room(&open, 1 << 46).unwrap_err();
        assert_eq!(huge.kind(), ErrorKind::StorageFull);
        assert!(make_room(&open, 1 << 16).is_ok());
        assert_eq!(fs::read_to_string(&file).unwrap(), "precious");
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn unsaved_words_are_set_aside_beside_the_file() {
        let shelf = Shelf::new("aside");
        let file = shelf.put("to do.txt", b"old");
        let name = |path: PathBuf| path.file_name().unwrap().to_string_lossy().into_owned();
        let first = rescue(&file, "new é".into(), false).unwrap();
        assert_eq!(fs::read_to_string(&first).unwrap(), "new é");
        assert_eq!(first.metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(name(first), "to do (unsaved).txt");
        let second = rescue(&file, "newer".into(), false).unwrap();
        assert_eq!(name(second), "to do (unsaved 2).txt");
        assert_eq!(fs::read_to_string(&file).unwrap(), "old");
    }

    #[test]
    fn a_file_that_may_only_be_read_stays_as_it_is() {
        let shelf = Shelf::new("locked");
        let file = shelf.put("locked", b"still");
        fs::set_permissions(&file, Permissions::from_mode(0o444)).unwrap();
        let known = read(&file).unwrap().stamp;
        let late = save(&file, "x".into(), false, known, false);
        assert_eq!(late, Err(Refusal::Locked));
        assert_eq!(fs::read_to_string(&file).unwrap(), "still");
    }

    #[test]
    fn old_letters_are_written_the_old_way_while_they_can() {
        let shelf = Shelf::new("old");
        let file = shelf.put("old", &[b'c', 0xe9]);
        let page = read(&file).unwrap();
        assert_eq!((page.text.as_str(), page.old), ("cé", true));
        let stamp = save(&file, "éa".into(), true, page.stamp, false).unwrap();
        assert_eq!(fs::read(&file).unwrap(), [0xe9, b'a']);
        save(&file, "é日".into(), true, stamp, false).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "é日");
    }
}
