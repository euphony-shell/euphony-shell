use std::{
    collections::HashSet,
    env,
    ffi::OsString,
    io::{self, Read},
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use crate::{
    app::Waker,
    config::{WALL_TILE, WALLS_KEPT},
    image::{Image, Picture},
    lists, rooms,
    wallpaper::{self, QUICK},
};

const ENDINGS: [&str; 8] = ["jpg", "jpeg", "png", "webp", "avif", "jxl", "bmp", "tiff"];
const PAINTERS: usize = 4;

type Job = (PathBuf, Option<PathBuf>, (u32, u32));

pub enum Heard {
    Shelf(Vec<PathBuf>),
    Tile(PathBuf, Picture),
    Hung(io::Result<()>),
    Picked(Option<PathBuf>),
}

pub struct Pictures {
    tell: Sender<Heard>,
    heard: Receiver<Heard>,
    wake: Waker,
    left: Arc<AtomicBool>,
    busy: bool,
    waiting: Vec<Job>,
    picker: Option<Child>,
}

pub fn is_picture(path: &Path) -> bool {
    let ending = path.extension().and_then(|ending| ending.to_str());
    ending.is_some_and(|ending| {
        ENDINGS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(ending))
    })
}

pub fn folder() -> Option<PathBuf> {
    rooms::standard("PICTURES").or_else(|| Some(env::home_dir()?.join("Pictures")))
}

pub fn kept(file: &Path) -> Option<Vec<PathBuf>> {
    let lines = lists::read_from(&file.with_file_name(WALLS_KEPT))?;
    Some(lines.into_iter().map(PathBuf::from).collect())
}

fn rewrite(file: &Path, kept: &[PathBuf]) -> io::Result<()> {
    let line = |path: &PathBuf| {
        let line = path.to_str().filter(|line| !line.contains('\n'));
        line.map(String::from)
            .ok_or_else(|| io::Error::other("its name cannot be written down"))
    };
    let lines: Vec<String> = kept.iter().map(line).collect::<io::Result<_>>()?;
    lists::write_to(&file.with_file_name(WALLS_KEPT), &lines)
}

pub fn keep(file: &Path, picture: &Path) -> io::Result<()> {
    let mut kept = kept(file).unwrap_or_default();
    if kept.iter().any(|path| path == picture) {
        return Ok(());
    }
    kept.insert(0, picture.into());
    rewrite(file, &kept)
}

pub fn let_go(file: &Path, picture: &Path) -> io::Result<()> {
    let mut kept = kept(file).unwrap_or_default();
    kept.retain(|path| path != picture);
    rewrite(file, &kept)
}

fn shelf(kept: Vec<PathBuf>, worn: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut shelf: Vec<PathBuf> = Vec::new();
    for worn in worn {
        if !kept.contains(&worn) && !shelf.contains(&worn) {
            shelf.push(worn);
        }
    }
    shelf.extend(kept);
    shelf.retain(|path| path.is_file());
    shelf
}

fn tile(path: &Path) -> Option<Picture> {
    let pixels = wallpaper::cover(path, WALL_TILE, QUICK).ok()?;
    let solid = |&[b, g, r, _]: &[u8; 4]| [b, g, r, 255];
    Some(Picture::new(Image {
        pixels: pixels.as_chunks::<4>().0.iter().map(solid).collect(),
        width: WALL_TILE.0 as usize,
        height: WALL_TILE.1 as usize,
    }))
}

impl Pictures {
    pub fn new(wake: Waker) -> Self {
        let (tell, heard) = mpsc::channel();
        Self {
            tell,
            heard,
            wake,
            left: Arc::default(),
            busy: false,
            waiting: Vec::new(),
            picker: None,
        }
    }

    pub fn look(&mut self, kept: Vec<PathBuf>, worn: Vec<PathBuf>, known: HashSet<PathBuf>) {
        self.left.store(true, Ordering::Relaxed);
        self.left = Arc::default();
        let (tell, wake, left) = (self.tell.clone(), self.wake.clone(), self.left.clone());
        thread::spawn(move || {
            let mut shelf = shelf(kept, worn);
            if tell.send(Heard::Shelf(shelf.clone())).is_err() {
                return;
            }
            wake();
            shelf.retain(|path| !known.contains(path));
            let next = AtomicUsize::new(0);
            let work = || {
                while !left.load(Ordering::Relaxed) {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = shelf.get(index) else {
                        return;
                    };
                    if let Some(picture) = tile(path) {
                        let _ = tell.send(Heard::Tile(path.clone(), picture));
                        wake();
                    }
                }
            };
            thread::scope(|scope| {
                for _ in 0..PAINTERS {
                    scope.spawn(work);
                }
            });
        });
    }

    pub fn hang(&mut self, picture: Option<PathBuf>, size: (u32, u32), file: &Path) {
        if self.busy {
            self.waiting.retain(|(waiting, ..)| waiting != file);
            self.waiting.push((file.to_owned(), picture, size));
            return;
        }
        self.busy = true;
        let (tell, wake, file) = (self.tell.clone(), self.wake.clone(), file.to_owned());
        thread::spawn(move || {
            let done = match picture {
                Some(picture) => wallpaper::hang(&picture, size, &file),
                None => wallpaper::take_down(&file),
            };
            let _ = tell.send(Heard::Hung(done));
            wake();
        });
    }

    pub fn pick(&mut self, start: Option<&Path>) -> io::Result<()> {
        let mut child = Command::new(env::current_exe()?)
            .arg("pick")
            .args(start)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        if self.picker.is_some() {
            thread::spawn(move || child.wait());
            return Ok(());
        }
        let answer = child.stdout.take();
        self.picker = Some(child);
        let (tell, wake) = (self.tell.clone(), self.wake.clone());
        thread::spawn(move || {
            let mut path = Vec::new();
            let read = answer.map(|mut answer| answer.read_to_end(&mut path));
            let picked = matches!(read, Some(Ok(1..)));
            let picked = picked.then(|| OsString::from_vec(path).into());
            let _ = tell.send(Heard::Picked(picked));
            wake();
        });
        Ok(())
    }

    fn end_picking(&mut self) {
        if let Some(mut picker) = self.picker.take() {
            let _ = picker.kill();
            let _ = picker.wait();
        }
    }

    pub fn news(&mut self) -> Option<Heard> {
        loop {
            let heard = self.heard.try_recv().ok()?;
            if matches!(heard, Heard::Picked(_)) {
                self.end_picking();
            }
            if matches!(heard, Heard::Hung(_)) {
                self.busy = false;
                if !self.waiting.is_empty() {
                    let (file, picture, size) = self.waiting.remove(0);
                    self.hang(picture, size, &file);
                    continue;
                }
            }
            return Some(heard);
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.left.store(true, Ordering::Relaxed);
        self.end_picking();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_picture_is_kept_once_and_let_go() {
        let folder = env::temp_dir().join(format!("euphony-kept-{}", std::process::id()));
        let file = folder.join("wallpaper");
        let [one, two] = ["/a b/one.png", "/two.png"].map(PathBuf::from);
        assert_eq!(kept(&file), None);
        for picture in [&one, &two, &one] {
            keep(&file, picture).unwrap();
        }
        assert_eq!(kept(&file).unwrap(), [two.clone(), one.clone()]);
        assert!(keep(&file, Path::new("/new\nline.png")).is_err());
        let_go(&file, &two).unwrap();
        assert_eq!(kept(&file).unwrap(), std::slice::from_ref(&one));
        let_go(&file, &one).unwrap();
        assert_eq!(kept(&file).unwrap(), [""; 0].map(PathBuf::from));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_worn_picture_is_always_there_and_lost_ones_are_not() {
        let folder = env::temp_dir().join(format!("euphony-shelf-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let [one, two, lost] = ["one.png", "two.JPG", "lost.png"].map(|name| folder.join(name));
        fs::write(&one, "").unwrap();
        fs::write(&two, "").unwrap();
        let kept = vec![one.clone(), lost.clone()];
        let both = [two.clone(), one.clone()];
        assert_eq!(shelf(kept.clone(), vec![two.clone(), two]), both);
        assert_eq!(
            shelf(kept.clone(), vec![one.clone()]),
            std::slice::from_ref(&one)
        );
        assert_eq!(shelf(kept, vec![lost]), [one]);
        fs::remove_dir_all(folder).unwrap();
    }
}
