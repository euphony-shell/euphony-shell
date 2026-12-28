use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{
    config::{LOCK_WALLPAPER_FILE, WALLPAPER_FILE, WALLPAPER_LARGEST, WALLPAPER_LEAST},
    lists,
    places::Area,
    thumbs::CAREFULLY,
};

const MARK: &str = "euphony wallpaper 1";
const LONGEST_HEAD: u64 = 64;
const LONGEST_PATH: u64 = 4096;

pub const FINE: &str = "lanczos+accurate_rnd+full_chroma_int";
pub const QUICK: &str = "area";

pub struct Wallpaper {
    pub from: PathBuf,
    pub size: (u32, u32),
    pub pixels: Vec<u8>,
}

pub fn place() -> Option<PathBuf> {
    lists::locate(WALLPAPER_FILE)
}

pub fn lock_own() -> Option<PathBuf> {
    lists::locate(LOCK_WALLPAPER_FILE).filter(|file| file.exists())
}

pub fn lock_place() -> Option<PathBuf> {
    lock_own().or_else(place)
}

pub fn size_for(screens: impl Iterator<Item = Area>) -> (u32, u32) {
    let (least, most) = (WALLPAPER_LEAST, WALLPAPER_LARGEST);
    screens.fold(least, |(width, height), screen| {
        let across = u32::try_from(screen.width).unwrap_or(0);
        let down = u32::try_from(screen.height).unwrap_or(0);
        (width.max(across).min(most.0), height.max(down).min(most.1))
    })
}

fn spoiled(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn read_head(source: &mut impl BufRead) -> io::Result<(PathBuf, (u32, u32))> {
    let mut head = String::new();
    source.by_ref().take(LONGEST_HEAD).read_line(&mut head)?;
    let numbers = head
        .strip_prefix(MARK)
        .and_then(|rest| rest.strip_suffix('\n'));
    let numbers = numbers.ok_or_else(|| spoiled("it is not a wallpaper"))?;
    let numbers: Vec<u32> = numbers
        .split(' ')
        .filter_map(|it| it.parse().ok())
        .collect();
    let &[width, height, length] = numbers.as_slice() else {
        return Err(spoiled("its size is missing"));
    };
    let fits = (1..=WALLPAPER_LARGEST.0).contains(&width)
        && (1..=WALLPAPER_LARGEST.1).contains(&height)
        && u64::from(length) <= LONGEST_PATH;
    if !fits {
        return Err(spoiled("its size is out of range"));
    }
    let mut from = vec![0; length as usize];
    source.read_exact(&mut from)?;
    Ok((OsString::from_vec(from).into(), (width, height)))
}

pub fn source_of(file: &Path) -> Option<PathBuf> {
    let (from, _) = read_head(&mut BufReader::new(File::open(file).ok()?)).ok()?;
    Some(from)
}

pub fn read(file: &Path) -> io::Result<Wallpaper> {
    let mut source = BufReader::new(File::open(file)?);
    let (from, size) = read_head(&mut source)?;
    let bytes = size.0 as usize * size.1 as usize * 4;
    let mut pixels = Vec::with_capacity(bytes);
    source.take(bytes as u64).read_to_end(&mut pixels)?;
    if pixels.len() != bytes {
        return Err(spoiled("it is cut short"));
    }
    Ok(Wallpaper { from, size, pixels })
}

pub fn hang(picture: &Path, size: (u32, u32), file: &Path) -> io::Result<()> {
    let pixels = cover(picture, size, FINE)?;
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let draft = file.with_extension(format!("new-{}", std::process::id()));
    let name = picture.as_os_str().as_bytes();
    let written = File::create(&draft).and_then(|mut file| {
        writeln!(file, "{MARK} {} {} {}", size.0, size.1, name.len())?;
        file.write_all(name)?;
        file.write_all(&pixels)
    });
    written
        .and_then(|()| fs::rename(&draft, file))
        .inspect_err(|_| {
            let _ = fs::remove_file(&draft);
        })
}

pub fn take_down(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub fn cover(picture: &Path, (width, height): (u32, u32), way: &str) -> io::Result<Vec<u8>> {
    let mut address = OsString::from("file:");
    address.push(picture);
    let fit = format!(
        "scale={width}:{height}:force_original_aspect_ratio=increase:\
         flags={way},crop={width}:{height}"
    );
    let made = Command::new(CAREFULLY[0])
        .args(&CAREFULLY[1..])
        .args(["ffmpeg", "-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(["-protocol_whitelist", "file", "-threads", "1", "-i"])
        .arg(address)
        .args(["-frames:v", "1", "-filter_threads", "1", "-vf", &fit])
        .args(["-threads", "1", "-pix_fmt", "bgr0", "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    let whole = made.stdout.len() == width as usize * height as usize * 4;
    if made.status.success() && whole {
        Ok(made.stdout)
    } else {
        Err(spoiled("this picture cannot be read"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{image::Image, pngs};

    fn folder(name: &str) -> PathBuf {
        let name = format!("euphony-wall-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_picture_covers_the_screen_and_keeps_its_middle() {
        let folder = folder("cover");
        let picture = folder.join("-a: b.png");
        let (width, height) = (400, 100);
        let paint = |index: usize| match index % width {
            0..100 => [0, 0, 255, 255],
            300.. => [255, 0, 0, 255],
            _ => [0, 255, 0, 255],
        };
        let image = Image {
            pixels: (0..width * height).map(paint).collect(),
            width,
            height,
        };
        pngs::write(File::create(&picture).unwrap(), &image, &[]).unwrap();
        let file = folder.join("deep/wallpaper");
        hang(&picture, (80, 50), &file).unwrap();
        assert_eq!(source_of(&file), Some(picture.clone()));
        let made = read(&file).unwrap();
        assert_eq!((made.size, &made.from), ((80, 50), &picture));
        for pixel in made.pixels.as_chunks::<4>().0 {
            assert!(pixel[1] > 250 && pixel[0] < 5 && pixel[2] < 5, "{pixel:?}");
        }
        fs::write(&picture, "no picture").unwrap();
        assert!(hang(&picture, (80, 50), &file).is_err());
        assert!(hang(&folder.join("missing"), (80, 50), &file).is_err());
        assert!(read(&file).is_ok());
        assert_eq!(fs::read_dir(folder.join("deep")).unwrap().count(), 1);
        take_down(&file).unwrap();
        take_down(&file).unwrap();
        assert!(read(&file).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_spoiled_file_is_refused() {
        let folder = folder("spoiled");
        let file = folder.join("wallpaper");
        for words in [
            "",
            "picture = here",
            "euphony wallpaper 1\n",
            "euphony wallpaper 1 0 5 0\n",
            "euphony wallpaper 1 90000 90000 0\n",
            "euphony wallpaper 1 2 2 9999999\n",
            "euphony wallpaper 1 2 2 5\nab",
            "euphony wallpaper 1 2 2 1\na123456789012345",
        ] {
            fs::write(&file, words).unwrap();
            assert!(read(&file).is_err(), "{words:?}");
        }
        fs::write(&file, "euphony wallpaper 1 2 2 1\na1234567890123456").unwrap();
        assert_eq!(read(&file).unwrap().pixels.len(), 16);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_largest_screen_decides_the_size() {
        let screens = |sizes: &[(i32, i32)]| {
            let areas: Vec<Area> = sizes.iter().map(|size| Area::new((0, 0), *size)).collect();
            size_for(areas.into_iter())
        };
        assert_eq!(screens(&[]), WALLPAPER_LEAST);
        assert_eq!(screens(&[(1280, 720), (2560, 1440)]), (2560, 1440));
        assert_eq!(screens(&[(-5, 90_000)]), (1920, 2160));
    }
}
