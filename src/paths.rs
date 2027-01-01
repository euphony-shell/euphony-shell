use std::{
    borrow::Cow,
    ffi::{CString, OsStr, OsString, c_char, c_int, c_uint},
    fmt::Write,
    io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

const HERE: c_int = -100;
const NEVER_REPLACE: c_uint = 1;
const UNSUPPORTED: c_int = 22;
const LONGEST: usize = 200;

unsafe extern "C" {
    fn renameat2(
        from_folder: c_int,
        from: *const c_char,
        to_folder: c_int,
        to: *const c_char,
        flags: c_uint,
    ) -> c_int;
}

pub fn encode(path: &Path) -> String {
    let mut words = String::new();
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()/:@&=+$,".contains(byte) {
            words.push(char::from(*byte));
        } else {
            let _ = write!(words, "%{byte:02X}");
        }
    }
    words
}

pub fn decode(words: &str) -> PathBuf {
    let mut bytes = Vec::new();
    let mut rest = words.as_bytes();
    while let Some((byte, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| *byte == b'%');
        let code = code.and_then(|code| u8::from_str_radix(str::from_utf8(code).ok()?, 16).ok());
        bytes.push(code.unwrap_or(*byte));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    OsString::from_vec(bytes).into()
}

pub fn address(path: &Path) -> String {
    format!("file://{}", encode(path))
}

pub fn from_address(address: &str) -> Option<PathBuf> {
    let place = address.trim().strip_prefix("file://")?;
    let path = decode(&place[place.find('/')?..]);
    path.file_name().is_some().then_some(path)
}

pub fn shown(name: &OsStr) -> Cow<'_, str> {
    let words = name.to_string_lossy();
    if words.contains(char::is_control) {
        words
            .replace(
                char::is_control,
                char::REPLACEMENT_CHARACTER.encode_utf8(&mut [0; 4]),
            )
            .into()
    } else {
        words
    }
}

pub fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

pub fn stem(name: &OsStr, folder: bool) -> usize {
    let whole = name.len();
    if folder {
        return whole;
    }
    let stem = Path::new(name).file_stem().map_or(whole, OsStr::len);
    let inner = Path::new(OsStr::from_bytes(&name.as_bytes()[..stem]));
    let packed = inner.extension().is_some_and(|ending| ending == "tar");
    if packed { stem - 4 } else { stem }
}

pub fn spare(name: &OsStr, folder: bool, number: usize) -> OsString {
    let (stem, ending) = name.as_bytes().split_at(stem(name, folder));
    let words = String::from_utf8_lossy(stem);
    let counted = words.strip_suffix(')').and_then(|words| {
        let (words, count) = words.rsplit_once(" (")?;
        let digits = !count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit());
        digits.then_some(words)
    });
    let kept = counted.map_or(stem, |words| &stem[..words.len().min(stem.len())]);
    let kept = &kept[..kept.len().min(LONGEST)];
    let kept = match str::from_utf8(kept) {
        Err(error) if error.error_len().is_none() => &kept[..error.valid_up_to()],
        _ => kept,
    };
    let count = format!(" ({number})");
    OsString::from_vec([kept, count.as_bytes(), ending].concat())
}

pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let (one, other) = (
        CString::new(from.as_os_str().as_bytes())?,
        CString::new(to.as_os_str().as_bytes())?,
    );
    let done = unsafe { renameat2(HERE, one.as_ptr(), HERE, other.as_ptr(), NEVER_REPLACE) };
    if done == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() != Some(UNSUPPORTED) {
        return Err(error);
    }
    if exists(to) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_written_like_the_rest_of_the_system_does() {
        assert_eq!(
            address(Path::new("/tmp/sky é #1 (a+b).png")),
            "file:///tmp/sky%20%C3%A9%20%231%20(a+b).png"
        );
        assert_eq!(
            address(Path::new("/a/b~c!d*e'f(g)h&i=j:k@l+m$n,o;p?q[r]s%t")),
            "file:///a/b~c!d*e'f(g)h&i=j:k@l+m$n,o%3Bp%3Fq%5Br%5Ds%25t"
        );
    }

    #[test]
    fn a_shown_name_stays_on_one_line() {
        assert_eq!(
            shown("cat.png\n\n.sh".as_ref()),
            "cat.png\u{fffd}\u{fffd}.sh"
        );
        assert_eq!(shown("to é.txt".as_ref()), "to é.txt");
    }

    #[test]
    fn an_address_leads_back_to_the_same_file() {
        for path in ["/tmp/sky é #1 (a+b).png", "/a/100%", "/a/%41"] {
            let path = Path::new(path);
            assert_eq!(from_address(&address(path)).as_deref(), Some(path));
        }
        let strange = PathBuf::from(OsStr::from_bytes(b"/a/\xff\xfe"));
        assert_eq!(decode(&encode(&strange)), strange);
        let far = from_address("file://laptop/home/a\r").unwrap();
        assert_eq!(far, Path::new("/home/a"));
        assert_eq!(decode("/50%/%zz/%4"), Path::new("/50%/%zz/%4"));
        for wrong in ["https://a/b", "file://", "file:///", "file:///a/..", "# a"] {
            assert_eq!(from_address(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn spare_names_count_up_and_keep_the_ending() {
        let spare = |name: &str, number| spare(name.as_ref(), false, number);
        assert_eq!(spare("notes.txt", 2), "notes (2).txt");
        assert_eq!(spare("notes (2).txt", 3), "notes (3).txt");
        assert_eq!(spare("notes ().txt", 2), "notes () (2).txt");
        assert_eq!(spare("song (live)", 2), "song (live) (2)");
        assert_eq!(spare("old.tar.gz", 2), "old (2).tar.gz");
        assert_eq!(spare(".bashrc", 2), ".bashrc (2)");
        assert_eq!(super::spare("v1.2".as_ref(), true, 2), "v1.2 (2)");
        let long = spare(&"é".repeat(127), 12);
        assert!(long.len() <= 255 && long.to_str().unwrap().ends_with("é (12)"));
    }

    #[test]
    fn a_new_name_never_takes_the_place_of_another_file() {
        let folder = std::env::temp_dir().join(format!("euphony-paths-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let [one, other, third] = ["one", "other", "third"].map(|name| folder.join(name));
        std::fs::write(&one, "1").unwrap();
        std::fs::write(&other, "2").unwrap();
        let refused = rename_new(&one, &other).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&other).unwrap(), b"2");
        rename_new(&one, &third).unwrap();
        assert_eq!(std::fs::read(&third).unwrap(), b"1");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
