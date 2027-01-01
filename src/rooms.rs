use std::{
    env,
    ffi::OsString,
    fs,
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
};

use crate::{lists, paths::shown, widgets::Icon};

const MOUNTS: &str = "/proc/self/mountinfo";
const DRIVES: [&str; 3] = ["/media", "/run/media", "/mnt"];
const STANDARD: [(&str, Icon); 6] = [
    ("DESKTOP", Icon::Desk),
    ("DOCUMENTS", Icon::Page),
    ("DOWNLOAD", Icon::Arrival),
    ("MUSIC", Icon::Note),
    ("PICTURES", Icon::Picture),
    ("VIDEOS", Icon::Film),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Room {
    pub name: String,
    pub path: PathBuf,
    pub icon: Icon,
}

impl Room {
    pub fn new(path: PathBuf, icon: Icon) -> Self {
        Self {
            name: name_of(&path),
            path,
            icon,
        }
    }
}

pub fn rooms() -> Vec<Room> {
    let mut rooms = Vec::new();
    if let Some(home) = env::home_dir() {
        let named = STANDARD.map(|(name, icon)| Some(Room::new(standard(name)?, icon)));
        let named = named.into_iter().flatten();
        let named = named.filter(|room| room.path != home && room.path.is_dir());
        let named: Vec<Room> = named.collect();
        rooms.push(Room::new(home, Icon::Home));
        rooms.extend(named);
    }
    let trash = trash_place().map(|trash| trash.join("files"));
    if let Some(trash) = trash.filter(|trash| trash.is_dir()) {
        rooms.push(Room::new(trash, Icon::Trash));
    }
    rooms.push(Room::new("/".into(), Icon::Disk));
    let drives = drives(mounts()).into_iter();
    rooms.extend(drives.map(|path| Room::new(path, Icon::Disk)));
    rooms
}

pub fn trash_place() -> Option<PathBuf> {
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|data| data.is_absolute());
    let data = data.or_else(|| Some(env::home_dir()?.join(".local/share")));
    data.map(|data| data.join("Trash"))
}

pub fn name_of(folder: &Path) -> String {
    if env::home_dir().as_deref() == Some(folder) {
        return "Home".into();
    }
    if folder.ends_with("Trash/files") {
        return "Trash".into();
    }
    let name = folder.file_name().map(shown);
    name.map_or_else(|| "System".into(), Into::into)
}

pub fn standard(name: &str) -> Option<PathBuf> {
    let text = fs::read_to_string(lists::locate("user-dirs.dirs")?).ok()?;
    standard_in(&text, &env::home_dir()?, name)
}

fn standard_in(text: &str, home: &Path, name: &str) -> Option<PathBuf> {
    let start = format!("XDG_{name}_DIR=");
    let mut lines = text.lines().map(str::trim);
    let place = lines.find_map(|line| line.strip_prefix(&start))?;
    let place = place.trim_matches('"');
    match place.strip_prefix("$HOME") {
        Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
        None => Some(PathBuf::from(place)).filter(|place| place.is_absolute()),
    }
}

pub fn mounts() -> Vec<PathBuf> {
    mounted(&fs::read_to_string(MOUNTS).unwrap_or_default())
}

fn mounted(mounts: &str) -> Vec<PathBuf> {
    let places = mounts.lines().filter_map(|line| line.split(' ').nth(4));
    let places = places.map(|place| PathBuf::from(unescaped(place)));
    places.collect()
}

pub fn drive_of<'a>(mounts: &'a [PathBuf], path: &Path) -> Option<&'a Path> {
    let around = mounts.iter().filter(|mount| path.starts_with(mount));
    let nearest = around.max_by_key(|mount| mount.components().count());
    nearest.map(PathBuf::as_path)
}

fn drives(mounts: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut drives: Vec<PathBuf> = mounts
        .into_iter()
        .filter(|place| DRIVES.iter().any(|folder| place.starts_with(folder)))
        .collect();
    drives.sort();
    drives.dedup();
    drives
}

fn unescaped(place: &str) -> OsString {
    let mut bytes = Vec::new();
    let mut parts = place.split('\\');
    bytes.extend(parts.next().unwrap_or_default().bytes());
    for part in parts {
        let code = part
            .get(..3)
            .and_then(|code| u8::from_str_radix(code, 8).ok());
        bytes.extend(code);
        bytes.extend(part.bytes().skip(3));
    }
    OsString::from_vec(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_folders_can_have_any_name() {
        let home = Path::new("/home/someone");
        let find = |text, name| standard_in(text, home, name);
        let text = "XDG_MUSIC_DIR=\"$HOME/Lagu\"\n XDG_PICTURES_DIR=\"$HOME/Images\"\n";
        assert_eq!(find(text, "PICTURES"), Some(home.join("Images")));
        assert_eq!(find(text, "MUSIC"), Some(home.join("Lagu")));
        assert_eq!(find(text, "VIDEOS"), None);
        assert_eq!(
            find("XDG_MUSIC_DIR=\"/data/m\"", "MUSIC"),
            Some("/data/m".into())
        );
        assert_eq!(find("XDG_MUSIC_DIR=\"music\"", "MUSIC"), None);
        assert_eq!(find("XDG_MUSIC_DIR=\"$HOME/\"", "MUSIC"), Some(home.into()));
    }

    #[test]
    fn only_real_drives_are_listed() {
        let mounts = "\
22 1 252:1 / / rw,noatime shared:1 - ext4 /dev/mapper/data-root rw
30 22 0:26 / /run/user/1000 rw shared:9 - tmpfs tmpfs rw
90 22 8:17 / /media/someone/USB\\040One\\134 rw shared:50 - vfat /dev/sdb1 rw
91 22 8:18 / /mnt rw shared:51 - ext4 /dev/sdb2 rw
92 22 8:17 / /media/someone/USB\\040One\\134 rw shared:50 - vfat /dev/sdb1 rw
93 22 8:19 / /mediator rw shared:52 - ext4 /dev/sdb3 rw
";
        let expected = ["/media/someone/USB One\\", "/mnt"].map(PathBuf::from);
        assert_eq!(drives(mounted(mounts)), expected);
        assert!(drives(Vec::new()).is_empty());
    }

    #[test]
    fn every_path_knows_its_drive() {
        let mounts = ["/", "/media/me/Stick", "/media/me/Stick/in"].map(PathBuf::from);
        let of = |path: &str| drive_of(&mounts, Path::new(path)).unwrap().to_owned();
        assert_eq!(of("/home/me"), mounts[0]);
        assert_eq!(of("/media/me/Sticky"), mounts[0]);
        assert_eq!(of("/media/me/Stick/a"), mounts[1]);
        assert_eq!(of("/media/me/Stick/in/a"), mounts[2]);
        assert_eq!(drive_of(&[], Path::new("/home")), None);
    }

    #[test]
    fn places_have_friendly_names() {
        assert_eq!(name_of(Path::new("/")), "System");
        assert_eq!(name_of(Path::new("/srv/Trash/files")), "Trash");
        assert_eq!(name_of(Path::new("/srv/some thing")), "some thing");
        assert!(!rooms().last().unwrap().name.is_empty());
    }
}
