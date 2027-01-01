use std::{
    ffi::{OsString, c_uint},
    fs::{self, DirBuilder, File},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Component, Path, PathBuf},
};

use crate::{
    clock,
    paths::{decode, encode, rename_new, spare},
};

const LONGEST: usize = 230;

unsafe extern "C" {
    fn getuid() -> c_uint;
}

#[derive(Debug, Clone)]
pub struct Trash {
    home: PathBuf,
}

struct Can {
    place: PathBuf,
    top: Option<PathBuf>,
}

fn on_a_drive() -> String {
    format!(".Trash-{}", unsafe { getuid() })
}

impl Can {
    fn open(place: PathBuf, top: Option<PathBuf>) -> io::Result<Self> {
        let folders = ["files", "info"].map(|folder| place.join(folder));
        let known = [&place, &folders[0], &folders[1]];
        if known.into_iter().any(|folder| folder.is_symlink()) {
            return Err(io::Error::other("this Trash is somewhere else"));
        }
        for folder in folders {
            let mut builder = DirBuilder::new();
            builder.recursive(true).mode(0o700);
            builder.create(folder)?;
        }
        Ok(Self { place, top })
    }

    fn of(kept: &Path) -> Option<Self> {
        let place = kept.parent()?.parent()?;
        let own = place.file_name()? == &*on_a_drive();
        let top = place.parent().filter(|_| own).map(PathBuf::from);
        let place = place.into();
        Some(Self { place, top })
    }

    fn note(&self, name: &Path) -> PathBuf {
        let mut name = OsString::from(name);
        name.push(".trashinfo");
        self.place.join("info").join(name)
    }
}

impl Trash {
    pub fn new(home: PathBuf) -> Self {
        Self { home }
    }

    pub fn files(&self) -> PathBuf {
        self.home.join("files")
    }

    pub fn is_files(&self, folder: &Path) -> bool {
        folder == self.files() || folder.ends_with(format!("{}/files", on_a_drive()))
    }

    pub fn shows(&self, folder: &Path) -> bool {
        folder.ancestors().any(|folder| self.is_files(folder))
    }

    pub fn keeps(&self, path: &Path) -> bool {
        let real = |folder: &Path| fs::canonicalize(folder).ok();
        let home = real(&self.home).unwrap_or_else(|| self.home.clone());
        let folder = path.parent().and_then(real);
        folder.is_some_and(|folder| Self::new(home).shows(&folder))
    }

    fn can_for(&self, path: &Path) -> io::Result<Can> {
        let drive = path.symlink_metadata()?.dev();
        let same = |folder: &Path| folder.metadata().is_ok_and(|facts| facts.dev() == drive);
        let own = Can::open(self.home.clone(), None)?;
        if same(&own.place) {
            return Ok(own);
        }
        let folders = path.ancestors().skip(1);
        let top = folders.take_while(|folder| same(folder)).last();
        let top = top.ok_or(io::ErrorKind::NotFound)?;
        Can::open(top.join(on_a_drive()), Some(top.into()))
    }

    pub fn discard(&self, path: &Path) -> io::Result<PathBuf> {
        let name = path.file_name().ok_or(io::ErrorKind::PermissionDenied)?;
        let folder = path.parent().unwrap_or(Path::new("/"));
        let path = fs::canonicalize(folder)?.join(name);
        let folder = path.symlink_metadata()?.is_dir();
        let can = self.can_for(&path)?;
        let place = can.top.as_ref().and_then(|top| path.strip_prefix(top).ok());
        let stamp = clock::stamp().unwrap_or_default();
        let (day, time) = stamp.split_once('_').unwrap_or_default();
        let note = format!(
            "[Trash Info]\nPath={}\nDeletionDate={day}T{}\n",
            encode(place.unwrap_or(&path)),
            time.replace('-', ":")
        );
        let mut number = 1;
        loop {
            let name = if number == 1 && name.len() <= LONGEST {
                name.into()
            } else {
                spare(name, folder, number)
            };
            number += 1;
            let (kept, info) = (can.place.join("files").join(&name), can.note(name.as_ref()));
            let mut file = match File::create_new(&info) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                file => file?,
            };
            let moved = file
                .write_all(note.as_bytes())
                .and_then(|()| file.sync_all())
                .and_then(|()| rename_new(&path, &kept));
            let Err(error) = moved else { return Ok(kept) };
            fs::remove_file(info)?;
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
        }
    }

    pub fn origin(&self, kept: &Path) -> Option<PathBuf> {
        if !kept.parent().is_some_and(|folder| self.is_files(folder)) {
            return None;
        }
        let can = Can::of(kept)?;
        let note = fs::read_to_string(can.note(kept.file_name()?.as_ref())).ok()?;
        let place = note.lines().find_map(|line| line.strip_prefix("Path="))?;
        let place = decode(place);
        let climbs = |part: Component| part == Component::ParentDir;
        if place.is_relative() != can.top.is_some() || place.components().any(climbs) {
            return None;
        }
        let Some(top) = can.top else {
            return Some(place);
        };
        let place = top.join(place);
        let top = fs::canonicalize(top).ok()?;
        let folder = fs::canonicalize(place.parent()?);
        let away = folder.is_ok_and(|folder| !folder.starts_with(top));
        (!away).then_some(place)
    }

    pub fn forget(&self, kept: &Path) {
        let listed = kept.parent().is_some_and(|folder| self.is_files(folder));
        let can = Can::of(kept).filter(|_| listed);
        if let Some((can, name)) = can.zip(kept.file_name()) {
            let _ = fs::remove_file(can.note(name.as_ref()));
        }
    }

    pub fn erase(&self, kept: &Path) -> io::Result<()> {
        if !self.keeps(kept) {
            return Err(io::Error::other("it is not in Trash"));
        }
        if kept.symlink_metadata()?.is_dir() {
            fs::remove_dir_all(kept)?;
        } else {
            fs::remove_file(kept)?;
        }
        self.forget(kept);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn room(name: &str) -> (PathBuf, Trash) {
        let home =
            std::env::temp_dir().join(format!("euphony-trash-{name}-{}", std::process::id()));
        fs::create_dir_all(home.join("letters/deep")).unwrap();
        let home = fs::canonicalize(home).unwrap();
        (home.clone(), Trash::new(home.join("Trash")))
    }

    #[test]
    fn a_discarded_file_remembers_where_it_was() {
        let (home, trash) = room("origin");
        let path = home.join("letters/to é.txt");
        fs::write(&path, "first").unwrap();
        let kept = trash.discard(&path).unwrap();
        assert_eq!(kept, trash.files().join("to é.txt"));
        let note = fs::read_to_string(home.join("Trash/info/to é.txt.trashinfo")).unwrap();
        let lines: Vec<&str> = note.lines().collect();
        assert_eq!(lines[0], "[Trash Info]");
        assert!(lines[1].starts_with("Path=/") && lines[1].ends_with("/letters/to%20%C3%A9.txt"));
        let date = lines[2].strip_prefix("DeletionDate=").unwrap();
        assert_eq!((date.len(), &date[10..11], &date[13..14]), (19, "T", ":"));
        assert_eq!(trash.origin(&kept).unwrap(), path);

        fs::write(&path, "second").unwrap();
        fs::write(trash.files().join("to é (2).txt"), "a stray").unwrap();
        let other = trash.discard(&path).unwrap();
        assert_eq!(other, trash.files().join("to é (3).txt"));
        assert_eq!(fs::read(&kept).unwrap(), b"first");
        assert_eq!(fs::read_dir(home.join("Trash/info")).unwrap().count(), 2);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn only_what_is_really_in_trash_can_be_erased() {
        let (home, trash) = room("erase");
        let letter = home.join("letters/deep/a");
        fs::write(&letter, "").unwrap();
        assert!(trash.erase(&letter).is_err());
        symlink(home.join("letters"), home.join("way")).unwrap();
        let way = trash.discard(&home.join("way")).unwrap();
        let through = way.join("deep/a");
        assert!(trash.shows(through.parent().unwrap()));
        assert!(trash.erase(&through).is_err());
        trash.erase(&way).unwrap();
        assert!(letter.exists() && !way.is_symlink());
        assert!(trash.erase(&trash.files()).is_err());
        let kept = trash.discard(&home.join("letters")).unwrap();
        trash.erase(&kept.join("deep/a")).unwrap();
        trash.erase(&kept).unwrap();
        assert!(!home.join("letters").exists());
        assert_eq!(fs::read_dir(home.join("Trash/info")).unwrap().count(), 0);
        assert_eq!(fs::read_dir(trash.files()).unwrap().count(), 0);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_drive_only_gives_back_to_itself() {
        let (home, trash) = room("drive");
        let drive = home.join("drive");
        let place = drive.join(on_a_drive());
        for folder in ["files", "info"] {
            fs::create_dir_all(place.join(folder)).unwrap();
        }
        fs::create_dir(drive.join("songs")).unwrap();
        symlink(home.join("letters"), drive.join("way")).unwrap();
        let kept = place.join("files/a");
        let letters = home.join("letters");
        let away = letters.join("a").display().to_string();
        for (told, wanted) in [
            ("songs/a", Some(drive.join("songs/a"))),
            ("gone/a", Some(drive.join("gone/a"))),
            ("../letters/a", None),
            ("songs/%2E%2E/%2E%2E/letters/a", None),
            ("way/a", None),
            (&away, None),
        ] {
            let note = format!("[Trash Info]\nPath={told}\n");
            fs::write(place.join("info/a.trashinfo"), note).unwrap();
            assert_eq!(trash.origin(&kept), wanted, "{told}");
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_trash_that_leads_away_is_left_alone() {
        let (home, _) = room("away");
        let place = home.join("Trash");
        symlink(home.join("letters"), &place).unwrap();
        assert!(Can::open(place.clone(), None).is_err());
        assert_eq!(fs::read_dir(home.join("letters")).unwrap().count(), 1);
        fs::remove_file(&place).unwrap();
        fs::create_dir(&place).unwrap();
        symlink(home.join("letters"), place.join("files")).unwrap();
        assert!(Can::open(place.clone(), None).is_err());
        assert!(!place.join("info").exists());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_trash_that_cannot_take_a_file_leaves_no_trace() {
        let (home, _) = room("inside");
        let trash = Trash::new(home.join("letters/deep/Trash"));
        assert!(trash.discard(&home.join("letters")).is_err());
        assert!(trash.discard(&home.join("missing")).is_err());
        assert!(home.join("letters/deep").is_dir());
        let info = home.join("letters/deep/Trash/info");
        assert_eq!(fs::read_dir(info).unwrap().count(), 0);
        fs::remove_dir_all(home).unwrap();
    }
}
