use std::{
    collections::VecDeque,
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use crate::{
    app::Waker,
    config::{PHOTO_KEPT, PHOTO_LARGEST, PHOTO_ROOM, PHOTO_SAVING, PHOTO_WORKERS},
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct Order {
    path: PathBuf,
    changed: i64,
    limit: (u32, u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grade {
    Draft,
    Whole,
    Fine,
}

#[derive(Clone)]
pub struct Print {
    pub path: PathBuf,
    pub picture: Option<Picture>,
    pub size: (u32, u32),
    pub grade: Grade,
}

#[derive(Default)]
struct Desk {
    wanted: Option<Order>,
    sketch: Option<Order>,
    waiting: Vec<(Order, Need)>,
    busy: Vec<Order>,
    kept: VecDeque<(Order, Print)>,
    closed: bool,
}

#[derive(Default)]
struct Bench {
    desk: Mutex<Desk>,
    changed: Condvar,
}

pub struct Darkroom {
    bench: Arc<Bench>,
    prints: Receiver<Print>,
    shelf: Sender<Print>,
    wake: Waker,
}

#[derive(Clone)]
struct Worker {
    bench: Arc<Bench>,
    prints: Sender<Print>,
    wake: Waker,
    thumbs: Arc<Option<Thumbs>>,
    kinds: Arc<OnceLock<Kinds>>,
}

impl Order {
    fn new(path: &Path, limit: (u32, u32)) -> Self {
        let changed = fs::metadata(path).map_or(0, |facts| facts.mtime());
        Self {
            path: path.to_owned(),
            changed,
            limit,
        }
    }
}

impl Desk {
    fn next(&mut self) -> Option<(Order, Need)> {
        let first = |need: Need| self.waiting.iter().position(|(_, other)| *other == need);
        let index = [Need::Show, Need::Fine, Need::Ahead]
            .into_iter()
            .find_map(first)?;
        let (order, need) = self.waiting.remove(index);
        self.busy.push(order.clone());
        Some((order, need))
    }

    fn keep(&mut self, order: Order, print: Print) {
        self.kept.retain(|(known, _)| *known != order);
        self.kept.push_back((order, print));
        if self.kept.len() > PHOTO_KEPT {
            self.kept.pop_front();
        }
    }
}

impl Bench {
    fn take<T>(&self, mut pick: impl FnMut(&mut Desk) -> Option<T>) -> Option<T> {
        let mut desk = self.desk.lock().unwrap();
        loop {
            if desk.closed {
                return None;
            }
            if let Some(found) = pick(&mut desk) {
                return Some(found);
            }
            desk = self.changed.wait(desk).unwrap();
        }
    }

    fn change(&self, change: impl FnOnce(&mut Desk)) {
        change(&mut self.desk.lock().unwrap());
        self.changed.notify_all();
    }
}

impl Drop for Darkroom {
    fn drop(&mut self) {
        self.bench.change(|desk| desk.closed = true);
    }
}

impl Darkroom {
    pub fn new(wake: Waker) -> Self {
        let (shelf, prints) = mpsc::channel();
        let worker = Worker {
            bench: Arc::default(),
            prints: shelf.clone(),
            wake: wake.clone(),
            thumbs: Arc::new(Thumbs::new()),
            kinds: Arc::default(),
        };
        for _ in 0..PHOTO_WORKERS {
            let worker = worker.clone();
            thread::spawn(move || worker.develop_all());
        }
        let bench = worker.bench.clone();
        thread::spawn(move || worker.sketch_all());
        Self {
            bench,
            prints,
            shelf,
            wake,
        }
    }

    pub fn want(&self, path: &Path, limit: (u32, u32)) {
        let order = Order::new(path, limit);
        let mut ready = None;
        self.bench.change(|desk| {
            desk.waiting.clear();
            desk.wanted = Some(order.clone());
            if let Some(index) = desk.kept.iter().position(|(known, _)| *known == order)
                && let Some((known, print)) = desk.kept.remove(index)
            {
                ready = Some(print.clone());
                desk.kept.push_back((known, print));
                desk.sketch = None;
                return;
            }
            if !desk.busy.contains(&order) {
                desk.waiting.push((order.clone(), Need::Show));
            }
            desk.sketch = Some(order);
        });
        if let Some(print) = ready {
            let _ = self.shelf.send(print);
            (self.wake)();
        }
    }

    pub fn expect(&self, paths: &[&Path], limit: (u32, u32)) {
        self.bench.change(|desk| {
            for order in paths.iter().map(|path| Order::new(path, limit)) {
                let known = desk.kept.iter().any(|(known, _)| *known == order);
                if !known && !desk.busy.contains(&order) {
                    desk.waiting.push((order, Need::Ahead));
                }
            }
        });
    }

    pub fn refine(&self, path: &Path, limit: (u32, u32)) {
        let order = Order::new(path, limit);
        self.bench
            .change(|desk| desk.waiting.push((order, Need::Fine)));
    }

    pub fn news(&self) -> Option<Print> {
        self.prints.try_recv().ok()
    }
}

impl Worker {
    fn develop_all(&self) {
        while let Some((order, need)) = self.bench.take(Desk::next) {
            let grade = if need == Need::Fine {
                Grade::Fine
            } else {
                Grade::Whole
            };
            let print = self.develop(&order, grade);
            let mut told = need != Need::Ahead;
            self.bench.change(|desk| {
                desk.busy.retain(|other| *other != order);
                told |= desk.wanted.as_ref() == Some(&order);
                if grade == Grade::Whole {
                    desk.keep(order, print.clone());
                }
            });
            if told && !self.tell(print) {
                return;
            }
        }
    }

    fn sketch_all(&self) {
        while let Some(order) = self.bench.take(|desk| desk.sketch.take()) {
            let thumb = self.thumbs.as_ref().as_ref();
            let thumb = thumb.and_then(|thumbs| thumbs.glance(&order.path, order.changed));
            let Some((image, size)) = thumb.zip(facts::sides(&order.path)) else {
                continue;
            };
            let print = Print {
                path: order.path,
                size: upright(size, (image.width, image.height)),
                picture: Some(Picture::new(image)),
                grade: Grade::Draft,
            };
            if !self.tell(print) {
                return;
            }
        }
    }

    fn tell(&self, print: Print) -> bool {
        let told = self.prints.send(print).is_ok();
        (self.wake)();
        told
    }

    fn develop(&self, order: &Order, grade: Grade) -> Print {
        let image = contain(&order.path, order.limit).ok();
        let image = image.or_else(|| self.borrow(&order.path));
        let shown = image.as_ref().map(|image| (image.width, image.height));
        let shown = shown.unwrap_or((0, 0));
        let least = (shown.0 as u32, shown.1 as u32);
        let size = facts::sides(&order.path).map_or(least, |size| upright(size, shown));
        Print {
            path: order.path.clone(),
            picture: image.map(Picture::new),
            size: (size.0.max(least.0), size.1.max(least.1)),
            grade,
        }
    }

    fn borrow(&self, path: &Path) -> Option<Image> {
        let kinds = self.kinds.get_or_init(Kinds::load);
        let kind = kinds.of(&path.file_name()?.to_string_lossy());
        let thumbs = self.thumbs.as_ref().as_ref()?;
        thumbs.make(path, kind.name, PHOTO_ROOM.0)
    }
}

fn upright((across, down): (u32, u32), (width, height): (usize, usize)) -> (u32, u32) {
    if (across > down) == (width > height) {
        (across, down)
    } else {
        (down, across)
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
        room.expect(&[&folder.join("small.ppm")], (200, 200));
        let wide = print();
        let size = |print: &Print| {
            let picture = print.picture.as_ref().unwrap();
            (picture.image.width, picture.image.height)
        };
        assert_eq!((size(&wide), wide.grade), ((200, 50), Grade::Whole));
        room.refine(&folder.join("wide.ppm"), (4000, 4000));
        let fine = print();
        assert_eq!((size(&fine), fine.grade), ((400, 100), Grade::Fine));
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
