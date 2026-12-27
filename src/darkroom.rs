use std::{
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use crate::{
    app::Waker,
    config::{PHOTO_LARGEST, PHOTO_ROOM, PHOTO_SAVING},
    facts,
    image::{Image, Picture},
    kinds::Kinds,
    pngs::premultiply,
    thumbs::{CAREFULLY, Thumbs},
    trim::{Step, filters},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Need {
    Show,
    Ahead,
    Fine,
}

struct Order {
    path: PathBuf,
    limit: (u32, u32),
    need: Need,
}

pub struct Print {
    pub path: PathBuf,
    pub picture: Option<Picture>,
    pub size: (u32, u32),
    pub fine: bool,
}

pub struct Darkroom {
    orders: Sender<Order>,
    prints: Receiver<Print>,
}

struct Worker {
    orders: Receiver<Order>,
    prints: Sender<Print>,
    wake: Waker,
    thumbs: Option<Thumbs>,
    kinds: Option<Kinds>,
    ahead: Option<(Order, Print)>,
}

impl Darkroom {
    pub fn new(wake: Waker) -> Self {
        let (orders, ordered) = mpsc::channel();
        let (prints, printed) = mpsc::channel();
        let worker = Worker {
            orders: ordered,
            prints,
            wake,
            thumbs: Thumbs::new(),
            kinds: None,
            ahead: None,
        };
        thread::spawn(move || worker.work());
        Self {
            orders,
            prints: printed,
        }
    }

    fn ask(&self, path: &Path, limit: (u32, u32), need: Need) {
        let path = path.to_owned();
        let _ = self.orders.send(Order { path, limit, need });
    }

    pub fn want(&self, path: &Path, limit: (u32, u32)) {
        self.ask(path, limit, Need::Show);
    }

    pub fn expect(&self, path: Option<&PathBuf>, limit: (u32, u32)) {
        if let Some(path) = path {
            self.ask(path, limit, Need::Ahead);
        }
    }

    pub fn refine(&self, path: &Path, limit: (u32, u32)) {
        self.ask(path, limit, Need::Fine);
    }

    pub fn news(&self) -> Option<Print> {
        self.prints.try_recv().ok()
    }
}

impl Worker {
    fn work(mut self) {
        let mut waiting: Vec<Order> = Vec::new();
        loop {
            if waiting.is_empty() {
                match self.orders.recv() {
                    Ok(order) => waiting.push(order),
                    Err(_) => return,
                }
            }
            waiting.extend(self.orders.try_iter());
            let newest = waiting.iter().rposition(|order| order.need == Need::Show);
            waiting.drain(..newest.unwrap_or(0));
            let order = waiting.remove(0);
            if order.need == Need::Ahead {
                let print = self.develop(&order);
                self.ahead = Some((order, print));
                continue;
            }
            let known = self.ahead.take_if(|(known, _)| {
                order.need == Need::Show && (&known.path, known.limit) == (&order.path, order.limit)
            });
            let print = known.map_or_else(|| self.develop(&order), |(_, print)| print);
            if self.prints.send(print).is_err() {
                return;
            }
            (self.wake)();
        }
    }

    fn develop(&mut self, order: &Order) -> Print {
        let image = contain(&order.path, order.limit).ok();
        let image = image.or_else(|| self.borrow(&order.path));
        let shown = image.as_ref().map(|image| (image.width, image.height));
        let (width, height) = shown.map_or((0, 0), |(width, height)| (width as u32, height as u32));
        let size = match facts::sides(&order.path) {
            Some((across, down)) if (across > down) != (width > height) => (down, across),
            Some(size) => size,
            None => (width, height),
        };
        Print {
            path: order.path.clone(),
            picture: image.map(Picture::new),
            size: (size.0.max(width), size.1.max(height)),
            fine: order.need == Need::Fine,
        }
    }

    fn borrow(&mut self, path: &Path) -> Option<Image> {
        let kinds = self.kinds.get_or_insert_with(Kinds::load);
        let kind = kinds.of(&path.file_name()?.to_string_lossy());
        self.thumbs.as_ref()?.make(path, kind.name, PHOTO_ROOM.0)
    }
}

fn address(picture: &Path) -> OsString {
    let mut address = OsString::from("file:");
    address.push(picture);
    address
}

pub fn keep(picture: &Path, steps: &[Step]) -> io::Result<PathBuf> {
    let ending = picture.extension().unwrap_or_default().to_string_lossy();
    let ending = ending.to_ascii_lowercase();
    let (ending, start, way): (&str, &str, &[&str]) = match ending.as_str() {
        "jpg" | "jpeg" => (
            &ending,
            "format=yuvj444p,",
            &["mjpeg", "-q:v", "2", "-pix_fmt", "yuvj444p"],
        ),
        "webp" => ("webp", "", &["libwebp", "-quality", "92"]),
        _ => ("png", "", &["png"]),
    };
    let made = Command::new(PHOTO_SAVING[0])
        .args(&PHOTO_SAVING[1..])
        .args(["ffmpeg", "-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(["-protocol_whitelist", "file", "-threads", "1", "-i"])
        .arg(address(picture))
        .args(["-frames:v", "1", "-filter_threads", "1", "-vf"])
        .arg(format!("{start}{}", filters(steps)))
        .args(["-threads", "1", "-c:v"])
        .args(way)
        .args(["-f", "image2pipe", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    if !made.status.success() || made.stdout.is_empty() {
        let words = "this picture cannot be written";
        return Err(io::Error::new(ErrorKind::InvalidData, words));
    }
    place(picture, ending, &made.stdout)
}

fn place(picture: &Path, ending: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let stem = picture.file_stem().unwrap_or(OsStr::new("picture"));
    for count in 1.. {
        let mut name = stem.to_owned();
        name.push(" edited");
        if count > 1 {
            name.push(format!(" {count}"));
        }
        name.push(format!(".{ending}"));
        let path = picture.with_file_name(name);
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            file => file?,
        };
        if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
    unreachable!("there is always a free name")
}

fn contain(picture: &Path, (width, height): (u32, u32)) -> io::Result<Image> {
    let fit = format!(
        "scale=w='min({width},iw)':h='min({height},ih)':\
         force_original_aspect_ratio=decrease:flags=area+accurate_rnd+full_chroma_int"
    );
    let made = Command::new(CAREFULLY[0])
        .args(&CAREFULLY[1..])
        .args(["ffmpeg", "-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(["-protocol_whitelist", "file", "-threads", "1", "-i"])
        .arg(address(picture))
        .args(["-frames:v", "1", "-filter_threads", "1", "-vf", &fit])
        .args(["-threads", "1", "-pix_fmt", "rgba", "-c:v", "pam"])
        .args(["-f", "image2pipe", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    let spoiled = || io::Error::new(io::ErrorKind::InvalidData, "this picture cannot be read");
    if !made.status.success() {
        return Err(spoiled());
    }
    unpack(&made.stdout).ok_or_else(spoiled)
}

fn unpack(made: &[u8]) -> Option<Image> {
    const END: &[u8] = b"ENDHDR\n";
    let head = made.windows(END.len()).take(256).position(|it| it == END)?;
    let words = std::str::from_utf8(&made[..head]).ok()?;
    let number = |name: &str| {
        let line = words.lines().find_map(|line| line.strip_prefix(name))?;
        line.trim().parse::<usize>().ok()
    };
    let (width, height) = (number("WIDTH")?, number("HEIGHT")?);
    let most = PHOTO_LARGEST as usize;
    if !(1..=most).contains(&width) || !(1..=most).contains(&height) || number("DEPTH")? != 4 {
        return None;
    }
    let pixels = made[head + END.len()..].as_chunks::<4>().0;
    let turned = |pixel: &[u8; 4]| {
        let [r, g, b, a] = premultiply(pixel);
        [b, g, r, a]
    };
    (pixels.len() == width * height).then(|| Image {
        pixels: pixels.iter().map(turned).collect(),
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::Arc, time::Duration};

    use super::*;

    #[test]
    fn broken_answers_are_refused() {
        let head = |width: usize| {
            format!(
                "P7\nWIDTH {width}\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n"
            )
        };
        let mut good = head(2).into_bytes();
        good.extend([255, 0, 0, 255, 0, 0, 255, 0]);
        let image = unpack(&good).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.pixels, [[0, 0, 255, 255], [0, 0, 0, 0]]);
        assert!(unpack(&good[..good.len() - 1]).is_none());
        assert!(unpack(head(0).as_bytes()).is_none());
        assert!(unpack(head(1 << 40).as_bytes()).is_none());
        assert!(unpack(b"").is_none());
    }

    #[test]
    fn pictures_fit_their_room_and_the_next_one_is_ready() {
        let folder = std::env::temp_dir().join(format!("euphony-darkroom-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        for (name, (width, height)) in [("wide.ppm", (400, 100)), ("small.ppm", (20, 30))] {
            let mut content = format!("P6\n{width} {height}\n255\n").into_bytes();
            content.extend([200, 40, 20].repeat(width * height));
            fs::write(folder.join(name), content).unwrap();
        }
        fs::write(folder.join("broken.png"), "nothing").unwrap();
        let room = Darkroom::new(Arc::new(|| {}));
        let print = || room.prints.recv_timeout(Duration::from_secs(20)).unwrap();
        room.want(&folder.join("wide.ppm"), (200, 200));
        room.expect(Some(&folder.join("small.ppm")), (200, 200));
        let wide = print();
        let size = |print: &Print| {
            let picture = print.picture.as_ref().unwrap();
            (picture.image.width, picture.image.height)
        };
        assert_eq!((size(&wide), wide.fine), ((200, 50), false));
        room.refine(&folder.join("wide.ppm"), (4000, 4000));
        let fine = print();
        assert_eq!((size(&fine), fine.fine), ((400, 100), true));
        room.want(&folder.join("small.ppm"), (200, 200));
        assert_eq!(size(&print()), (20, 30));
        room.want(&folder.join("broken.png"), (200, 200));
        assert!(print().picture.is_none());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_photo_taken_sideways_is_saved_the_way_it_is_shown() {
        let folder = std::env::temp_dir().join(format!("euphony-sideways-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let mut content = b"P6\n64 32\n255\n".to_vec();
        for at in 0..64 * 32 {
            content.extend(if at % 64 < 32 {
                [230, 0, 0]
            } else {
                [0, 0, 230]
            });
        }
        fs::write(folder.join("raw.ppm"), content).unwrap();
        let photo = folder.join("photo.jpg");
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-i"])
            .args([&folder.join("raw.ppm"), &photo])
            .status();
        assert!(made.unwrap().success());
        let mut bytes = fs::read(&photo).unwrap();
        let mut note = b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
        note.extend(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0");
        bytes.splice(2..2, note);
        fs::write(&photo, bytes).unwrap();
        let limit = (500, 500);
        let shown = contain(&photo, limit).unwrap();
        assert_eq!((shown.width, shown.height), (32, 64));
        let steps = [Step::Right, Step::Cut([0.0, 0.0, 0.5, 1.0])];
        let kept = keep(&photo, &steps).unwrap();
        assert_eq!(
            keep(&photo, &steps).unwrap(),
            folder.join("photo edited 2.jpg")
        );
        let kept = contain(&kept, limit).unwrap();
        let wanted = steps.iter().fold(shown, |image, step| step.apply(&image));
        assert_eq!((kept.width, kept.height), (wanted.width, wanted.height));
        for (one, other) in kept.pixels.iter().zip(&wanted.pixels) {
            assert!(
                one.iter()
                    .zip(other)
                    .all(|(one, other)| one.abs_diff(*other) < 24)
            );
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
