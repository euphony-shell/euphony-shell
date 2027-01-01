use std::{
    borrow::Cow,
    cmp::Ordering,
    ffi::{CString, OsString, c_char, c_int, c_ulong},
    fs, io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
};

use crate::{
    kinds::{FOLDER, Kind, Kinds, LOST, ODD},
    paths::shown,
};

const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Folder,
    File,
    Odd,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: OsString,
    pub shape: Shape,
    pub size: u64,
    pub changed: i64,
    pub kind: &'static Kind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Name,
    Size,
    Changed,
    Kind,
}

#[repr(C)]
struct Space {
    block: c_ulong,
    piece: c_ulong,
    blocks: u64,
    free: u64,
    available: u64,
    rest: [u64; 12],
}

unsafe extern "C" {
    fn statvfs(path: *const c_char, space: *mut Space) -> c_int;
}

impl Entry {
    pub fn words(&self) -> Cow<'_, str> {
        shown(&self.name)
    }

    pub fn hidden(&self) -> bool {
        self.name.as_encoded_bytes().starts_with(b".")
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sorting {
    pub order: Order,
    pub reversed: bool,
}

impl Sorting {
    pub fn compare(self, one: &Entry, other: &Entry) -> Ordering {
        let folders = (one.shape != Shape::Folder).cmp(&(other.shape != Shape::Folder));
        let by = match self.order {
            Order::Name => Ordering::Equal,
            Order::Size => other.size.cmp(&one.size),
            Order::Changed => other.changed.cmp(&one.changed),
            Order::Kind => one.kind.words.cmp(other.kind.words),
        };
        let order = by.then_with(|| natural(&one.words(), &other.words()));
        folders.then(if self.reversed {
            order.reverse()
        } else {
            order
        })
    }
}

pub fn read(folder: &Path, kinds: &Kinds) -> io::Result<Vec<Entry>> {
    let entries = fs::read_dir(folder)?.flatten().map(|item| {
        let name = item.file_name();
        let facts = match item.metadata() {
            Ok(facts) if facts.is_symlink() => fs::metadata(item.path()),
            facts => facts,
        };
        let shape = match &facts {
            Ok(facts) if facts.is_dir() => Shape::Folder,
            Ok(facts) if facts.is_file() => Shape::File,
            _ => Shape::Odd,
        };
        Entry {
            kind: match (shape, &facts) {
                (Shape::Folder, _) => &FOLDER,
                (Shape::File, _) => kinds.of(&name.to_string_lossy()),
                (Shape::Odd, Ok(_)) => &ODD,
                (Shape::Odd, Err(_)) => &LOST,
            },
            name,
            shape,
            size: match &facts {
                Ok(facts) if shape == Shape::File => facts.len(),
                _ => 0,
            },
            changed: facts.map_or(0, |facts| facts.mtime()),
        }
    });
    Ok(entries.collect())
}

pub fn free_space(folder: &Path) -> Option<u64> {
    room(folder).map(|(free, _)| free)
}

pub fn room(folder: &Path) -> Option<(u64, u64)> {
    let folder = CString::new(folder.as_os_str().as_bytes()).ok()?;
    let mut space = std::mem::MaybeUninit::<Space>::zeroed();
    unsafe {
        (statvfs(folder.as_ptr(), space.as_mut_ptr()) == 0).then(|| {
            let space = space.assume_init();
            (space.blocks > 0)
                .then_some((space.available * space.piece, space.blocks * space.piece))
        })?
    }
}

pub fn natural(one: &str, other: &str) -> Ordering {
    let (mut left, mut right) = (one, other);
    loop {
        let (Some(first), Some(second)) = (left.chars().next(), right.chars().next()) else {
            return left.len().cmp(&right.len()).then_with(|| one.cmp(other));
        };
        let order = if first.is_ascii_digit() && second.is_ascii_digit() {
            let (number, other) = (number(&mut left), number(&mut right));
            number.len().cmp(&other.len()).then(number.cmp(other))
        } else {
            left = &left[first.len_utf8()..];
            right = &right[second.len_utf8()..];
            first.to_lowercase().cmp(second.to_lowercase())
        };
        if order.is_ne() {
            return order;
        }
    }
}

fn number<'a>(text: &mut &'a str) -> &'a str {
    let end = text.find(|letter: char| !letter.is_ascii_digit());
    let (digits, rest) = text.split_at(end.unwrap_or(text.len()));
    *text = rest;
    digits.trim_start_matches('0')
}

pub fn size_words(bytes: u64) -> String {
    if bytes < 1000 {
        let ending = if bytes == 1 { "" } else { "s" };
        return format!("{bytes} byte{ending}");
    }
    let (mut value, mut unit) = (bytes as f64, "");
    for name in UNITS {
        (value, unit) = (value / 1000.0, name);
        if value < 999.5 {
            break;
        }
    }
    let places = usize::from(value < 9.95);
    format!("{value:.places$} {unit}")
}

#[cfg(test)]
mod tests {
    use std::{os::unix::fs::symlink, os::unix::net::UnixListener};

    use super::*;

    fn entry(name: &str, shape: Shape, size: u64, changed: i64) -> Entry {
        Entry {
            name: name.into(),
            shape,
            size,
            changed,
            kind: match shape {
                Shape::Folder => &FOLDER,
                _ => Kinds::default().of(name),
            },
        }
    }

    #[test]
    fn names_are_sorted_the_way_people_count() {
        let mut names = [
            "song 10.mp3",
            "Song 2.mp3",
            "song 1.mp3",
            "song 02.mp3",
            "éclair",
            "Zebra",
            "apple",
            "9",
            "10",
        ];
        names.sort_by(|one, other| natural(one, other));
        assert_eq!(
            names.join(", "),
            "9, 10, apple, song 1.mp3, Song 2.mp3, song 02.mp3, song 10.mp3, Zebra, éclair"
        );
    }

    #[test]
    fn folders_come_first_in_every_order() {
        let mut entries = [
            entry("big", Shape::File, 900, 1),
            entry("new", Shape::File, 5, 90),
            entry("folder", Shape::Folder, 0, 50),
        ];
        let names = |entries: &[Entry]| {
            let names = entries.iter().map(|entry| entry.words().into_owned());
            names.collect::<Vec<_>>().join(" ")
        };
        let mut sorted = |order: Order, reversed| {
            let sorting = Sorting { order, reversed };
            entries.sort_by(|one, other| sorting.compare(one, other));
            names(&entries)
        };
        assert_eq!(sorted(Order::Changed, false), "folder new big");
        assert_eq!(sorted(Order::Size, false), "folder big new");
        assert_eq!(sorted(Order::Name, false), "folder big new");
        assert_eq!(sorted(Order::Name, true), "folder new big");
        let mut entries = ["b", "a", "c"].map(|name| entry(name, Shape::File, 0, 0));
        entries[1].kind = &ODD;
        let sorting = Sorting {
            order: Order::Kind,
            reversed: false,
        };
        entries.sort_by(|one, other| sorting.compare(one, other));
        assert_eq!(names(&entries), "b c a");
    }

    #[test]
    fn a_folder_is_read_without_following_it_into_trouble() {
        let folder = std::env::temp_dir().join(format!("euphony-folder-{}", std::process::id()));
        fs::create_dir_all(folder.join("inside")).unwrap();
        fs::write(folder.join("words.txt"), "hello").unwrap();
        fs::write(folder.join(".secret"), "").unwrap();
        symlink("words.txt", folder.join("link")).unwrap();
        symlink("inside", folder.join("door")).unwrap();
        symlink("nowhere", folder.join("lost")).unwrap();
        let socket = UnixListener::bind(folder.join("socket")).unwrap();
        let mut entries = read(&folder, &Kinds::default()).unwrap();
        entries.sort_by(|one, other| natural(&one.words(), &other.words()));
        let seen: Vec<_> = entries
            .iter()
            .map(|entry| (entry.words(), entry.shape, entry.size))
            .collect();
        let expected = [
            (".secret", Shape::File, 0),
            ("door", Shape::Folder, 0),
            ("inside", Shape::Folder, 0),
            ("link", Shape::File, 5),
            ("lost", Shape::Odd, 0),
            ("socket", Shape::Odd, 0),
            ("words.txt", Shape::File, 5),
        ];
        assert_eq!(
            seen,
            expected.map(|(name, shape, size)| (name.into(), shape, size))
        );
        assert!(entries[0].hidden() && !entries[1].hidden());
        assert!(entries[6].changed > 1_700_000_000);
        let kinds = entries.iter().map(|entry| entry.kind.words);
        let kinds: Vec<_> = kinds.collect();
        assert_eq!(
            kinds[2..6],
            ["Folder", "File", "Broken link", "Special file"]
        );
        assert!(free_space(&folder).unwrap() > 0);
        drop(socket);
        fs::remove_dir_all(&folder).unwrap();
        assert!(read(&folder, &Kinds::default()).is_err() && free_space(&folder).is_none());
    }

    #[test]
    fn sizes_are_short() {
        let sizes = [
            0,
            1,
            999,
            1000,
            9949,
            9950,
            999_499,
            999_500,
            59_400_000_000,
        ];
        assert_eq!(
            sizes.map(size_words),
            [
                "0 bytes",
                "1 byte",
                "999 bytes",
                "1.0 KB",
                "9.9 KB",
                "10 KB",
                "999 KB",
                "1.0 MB",
                "59 GB"
            ]
        );
    }
}
