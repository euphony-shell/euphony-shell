use std::{
    ffi::{CString, c_char, c_int},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::kinds::{Family, Kind};

const MAY_READ: c_int = 4;
const MAY_WRITE: c_int = 2;
const START: usize = 30;
const PIECES: usize = 200;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub inside: Option<usize>,
    pub sides: Option<(u32, u32)>,
    pub changed: Option<i64>,
    pub made: Option<i64>,
    pub access: &'static str,
    pub link: Option<PathBuf>,
}

unsafe extern "C" {
    fn access(path: *const c_char, mode: c_int) -> c_int;
}

impl Facts {
    pub fn read(path: &Path, kind: &Kind) -> Self {
        let known = fs::metadata(path).ok();
        let known = known.as_ref();
        let folder = known.is_some_and(fs::Metadata::is_dir);
        let picture = kind.family == Family::Picture;
        Self {
            inside: folder
                .then(|| Some(fs::read_dir(path).ok()?.count()))
                .flatten(),
            sides: picture.then(|| sides(path)).flatten(),
            changed: known.and_then(|known| seconds(known.modified().ok()?)),
            made: known.and_then(|known| seconds(known.created().ok()?)),
            access: match [MAY_READ, MAY_WRITE].map(|mode| may(path, mode)) {
                [true, true] => "Read and write",
                [true, false] => "Read only",
                [false, true] => "Write only",
                [false, false] => "No access",
            },
            link: fs::read_link(path).ok(),
        }
    }
}

fn seconds(time: SystemTime) -> Option<i64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_secs()).ok()
}

fn may(path: &Path, mode: c_int) -> bool {
    let path = CString::new(path.as_os_str().as_bytes());
    path.is_ok_and(|path| unsafe { access(path.as_ptr(), mode) == 0 })
}

pub(crate) fn sides(path: &Path) -> Option<(u32, u32)> {
    let mut file = File::open(path).ok()?;
    let mut start = [0; START];
    file.read_exact(&mut start).ok()?;
    if start.starts_with(b"\xff\xd8") {
        return photo_sides(&mut file);
    }
    let short = |at: usize| u32::from(u16::from_le_bytes([start[at], start[at + 1]]));
    let long = |at: usize| short(at) | short(at + 2) << 16;
    let sides = match &start {
        [0x89, b'P', b'N', b'G', ..] => (long(16).swap_bytes(), long(20).swap_bytes()),
        [b'G', b'I', b'F', b'8', ..] => (short(6), short(8)),
        [b'B', b'M', ..] => (long(18), (long(22) as i32).unsigned_abs()),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            rest @ ..,
        ] => match rest {
            [b'V', b'P', b'8', b'X', ..] => (
                (long(24) & 0xff_ffff) + 1,
                short(27) + (u32::from(start[29]) << 16) + 1,
            ),
            [b'V', b'P', b'8', b'L', ..] => {
                ((long(21) & 0x3fff) + 1, (long(21) >> 14 & 0x3fff) + 1)
            }
            _ => (short(26) & 0x3fff, short(28) & 0x3fff),
        },
        _ => return None,
    };
    (sides.0 > 0 && sides.1 > 0).then_some(sides)
}

fn photo_sides(file: &mut (impl Read + Seek)) -> Option<(u32, u32)> {
    file.seek(SeekFrom::Start(2)).ok()?;
    for _ in 0..PIECES {
        let mut head = [0; 4];
        file.read_exact(&mut head).ok()?;
        let [0xff, mark, high, low] = head else {
            return None;
        };
        if matches!(mark, 0xc0..=0xcf) && !matches!(mark, 0xc4 | 0xc8 | 0xcc) {
            let mut frame = [0; 5];
            file.read_exact(&mut frame).ok()?;
            let [_, down @ .., x, y] = frame;
            let side = |bytes| u32::from(u16::from_be_bytes(bytes));
            return Some((side([x, y]), side(down)));
        }
        let rest = u16::from_be_bytes([high, low]).checked_sub(2)?;
        file.seek(SeekFrom::Current(i64::from(rest))).ok()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::{
        io::Cursor,
        os::unix::fs::{PermissionsExt, symlink},
    };

    use super::*;
    use crate::kinds::{FOLDER, Kinds};

    #[test]
    fn a_file_and_a_folder_tell_what_is_known_about_them() {
        let folder = std::env::temp_dir().join(format!("euphony-facts-{}", std::process::id()));
        fs::create_dir_all(folder.join("inside")).unwrap();
        let file = folder.join("words.txt");
        fs::write(&file, "hello").unwrap();
        symlink("words.txt", folder.join("link")).unwrap();
        let kinds = Kinds::default();
        let facts = Facts::read(&file, kinds.of("words.txt"));
        assert_eq!((facts.access, facts.inside), ("Read and write", None));
        assert!(facts.changed >= facts.made && facts.changed > Some(1_700_000_000));
        assert_eq!((facts.link, facts.sides), (None, None));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o400)).unwrap();
        let link = Facts::read(&folder.join("link"), kinds.of("link"));
        assert_eq!(link.link, Some("words.txt".into()));
        assert_eq!(link.access, "Read only");
        assert_eq!(Facts::read(&folder, &FOLDER).inside, Some(3));
        fs::remove_dir_all(&folder).unwrap();
        let gone = Facts::read(&folder, &FOLDER);
        assert_eq!((gone.access, gone.changed), ("No access", None));
    }

    #[test]
    fn the_size_of_a_picture_is_read_without_opening_all_of_it() {
        let path = std::env::temp_dir().join(format!("euphony-sides-{}", std::process::id()));
        let read = |bytes: &[u8]| {
            let mut padded = bytes.to_vec();
            padded.resize(bytes.len().max(START), 0);
            fs::write(&path, padded).unwrap();
            sides(&path)
        };
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x07\x80\0\0\x04\x38";
        assert_eq!(read(png), Some((1920, 1080)));
        assert_eq!(read(b"GIF89a\x40\x01\xf0\0"), Some((320, 240)));
        let mut bitmap = b"BM".to_vec();
        bitmap.resize(18, 0);
        bitmap.extend(64_i32.to_le_bytes());
        bitmap.extend((-48_i32).to_le_bytes());
        assert_eq!(read(&bitmap), Some((64, 48)));
        let wide = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\x7f\x07\0\x37\x04\0";
        assert_eq!(read(wide), Some((1920, 1080)));
        let plain = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\0\0\0\x9d\x01\x2a\x80\x07\x38\x04";
        assert_eq!(read(plain), Some((1920, 1080)));
        let packed = (1919_u32 | 1079 << 14).to_le_bytes();
        let sharp = [b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f", &packed[..]].concat();
        assert_eq!(read(&sharp), Some((1920, 1080)));
        assert_eq!(read(b"no picture at all, only words in here"), None);
        assert_eq!(read(b"GIF89a"), None);
        fs::remove_file(&path).unwrap();
        assert_eq!(sides(&path), None);
    }

    #[test]
    fn a_broken_photo_never_holds_anything_up() {
        let photo = |pieces: &[&[u8]]| photo_sides(&mut Cursor::new(pieces.concat()));
        let start = b"\xff\xd8";
        let notes = b"\xff\xe1\0\x06abcd";
        let frame = b"\xff\xc2\0\x11\x08\x04\x38\x07\x80";
        assert_eq!(photo(&[start, notes, notes, frame]), Some((1920, 1080)));
        assert_eq!(photo(&[start, b"\xff\xe1\0\0", frame]), None);
        assert_eq!(photo(&[start, b"\xff\xe1\xff"]), None);
        assert_eq!(photo(&[start, &b"\xff\xfe\0\x02".repeat(PIECES + 1)]), None);
    }
}
