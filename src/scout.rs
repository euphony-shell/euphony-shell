use std::{
    collections::VecDeque,
    ffi::{CString, OsStr, OsString, c_char, c_int},
    fs::{self, File, Permissions},
    io::{self, Read},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{ffi::OsStrExt, fs::PermissionsExt, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    app::Waker,
    config::{
        LOOK, LOOK_SIDE, PEEK_BYTES, PEEK_LINES, PEEK_SIDE, SETTLE, SLOW, THUMB_BIG, THUMB_SMALL,
    },
    facts::Facts,
    folder::{self, Entry, Sorting},
    image::{Image, Layout, Picture},
    kinds::{Kind, Kinds},
    thumbs::Thumbs,
};

const PAINTERS: usize = 2;
const LONGEST_WAIT: Duration = Duration::from_secs(1);
const CLOSED_ON_EXEC: c_int = 0o2_000_000;
const NOTICES: u32 = 0x0100_0fcc;
const GONE: u32 = 0x8000;
const NOTICE: usize = 16;
const STUMBLE: Duration = Duration::from_secs(5);

pub enum Told {
    Folder(Reading),
    Thumb { wish: Wish, thumb: Option<Thumb> },
    Peek { path: PathBuf, body: Body },
    Facts { path: PathBuf, facts: Facts },
    Look { path: PathBuf, picture: Picture },
    Slow(PathBuf),
    Refused(PathBuf),
    Locked(PathBuf),
    Stumbled(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wish {
    pub folder: PathBuf,
    pub name: OsString,
    pub changed: i64,
    pub kind: &'static str,
}

pub struct Thumb {
    pub big: Picture,
    pub small: Picture,
}

pub enum Body {
    Picture(Picture),
    Words(Vec<String>),
    Inside(usize),
    Nothing,
}

pub struct Reading {
    pub folder: PathBuf,
    pub sorting: Sorting,
    pub entries: io::Result<Vec<Entry>>,
    pub free: Option<u64>,
    watch: Option<c_int>,
    took: Duration,
}

enum Ask {
    Open(PathBuf, Sorting),
    Changed(c_int),
    Read(Reading),
}

struct Reader {
    kinds: Arc<Kinds>,
    asks: Sender<Ask>,
    eyes: Option<Arc<Eyes>>,
    tell: Teller,
    here: Option<(PathBuf, Option<c_int>)>,
    wanted: Option<PathBuf>,
    sorting: Sorting,
    patient: bool,
    refreshing: bool,
    outdated: bool,
    took: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Job {
    Thumb(Wish),
    Peek(PathBuf, &'static str),
    Look(PathBuf, &'static str),
}

#[derive(Default)]
struct Desk {
    waiting: VecDeque<Job>,
    busy: Vec<Job>,
}

type Jobs = Arc<(Mutex<Desk>, Condvar)>;

pub struct Scout {
    asks: Sender<Ask>,
    told: Receiver<Told>,
    tell: Teller,
    jobs: Jobs,
    painting: bool,
}

#[derive(Clone)]
struct Teller {
    sender: Sender<Told>,
    wake: Waker,
}

pub(crate) struct Eyes(File);

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(eyes: c_int, path: *const c_char, mask: u32) -> c_int;
    fn inotify_rm_watch(eyes: c_int, watch: c_int) -> c_int;
}

impl Teller {
    fn say(&self, told: Told) {
        if self.sender.send(told).is_ok() {
            (self.wake)();
        }
    }
}

impl Eyes {
    pub(crate) fn open() -> io::Result<Self> {
        let eyes = unsafe { inotify_init1(CLOSED_ON_EXEC) };
        if eyes < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(unsafe { File::from_raw_fd(eyes) }))
    }

    pub(crate) fn look_at(&self, place: &Path, notices: u32) -> Option<c_int> {
        let place = CString::new(place.as_os_str().as_bytes()).ok()?;
        let watch = unsafe { inotify_add_watch(self.0.as_raw_fd(), place.as_ptr(), notices) };
        (watch >= 0).then_some(watch)
    }

    fn look_away(&self, watch: c_int) {
        unsafe { inotify_rm_watch(self.0.as_raw_fd(), watch) };
    }

    fn wait(&self) -> io::Result<Vec<c_int>> {
        let mut watches: Vec<c_int> = self.notices()?.iter().map(|(watch, _)| *watch).collect();
        watches.dedup();
        Ok(watches)
    }

    pub(crate) fn notices(&self) -> io::Result<Vec<(c_int, u32)>> {
        let mut buffer = [0; 8192];
        let count = (&self.0).read(&mut buffer)?;
        let mut notices = &buffer[..count];
        let mut seen = Vec::new();
        while let Some((notice, rest)) = notices.split_first_chunk::<NOTICE>() {
            let number = |place: usize| {
                let bytes = [0, 1, 2, 3].map(|index| notice[place + index]);
                u32::from_ne_bytes(bytes)
            };
            let watch = number(0) as c_int;
            if number(4) & GONE == 0 {
                seen.push((watch, number(4)));
            }
            notices = rest.get(number(12) as usize..).unwrap_or_default();
        }
        Ok(seen)
    }
}

impl Scout {
    pub fn new(wake: Waker, kinds: Arc<Kinds>) -> Self {
        let (asks, asked) = mpsc::channel();
        let (sender, told) = mpsc::channel();
        let tell = Teller { sender, wake };
        let eyes = match Eyes::open() {
            Ok(eyes) => Some(Arc::new(eyes)),
            Err(error) => {
                eprintln!("changes in folders are not seen: {error}");
                None
            }
        };
        if let Some(eyes) = eyes.clone() {
            let asks = asks.clone();
            thread::spawn(move || {
                while let Ok(watches) = eyes.wait() {
                    for watch in watches {
                        if asks.send(Ask::Changed(watch)).is_err() {
                            return;
                        }
                    }
                }
            });
        }
        let reader = Reader {
            kinds,
            asks: asks.clone(),
            eyes,
            tell: tell.clone(),
            here: None,
            wanted: None,
            sorting: Sorting::default(),
            patient: false,
            refreshing: false,
            outdated: false,
            took: Duration::ZERO,
        };
        thread::spawn(move || reader.run(&asked));
        Self {
            asks,
            told,
            tell,
            jobs: Jobs::default(),
            painting: false,
        }
    }

    pub fn news(&self) -> Option<Told> {
        self.told.try_recv().ok()
    }

    pub fn open(&self, folder: PathBuf, sorting: Sorting) {
        let _ = self.asks.send(Ask::Open(folder, sorting));
    }

    pub fn wish(&mut self, wishes: Vec<Wish>) {
        let mut desk = self.jobs.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Desk { waiting, busy } = &mut *desk;
        waiting.retain(|job| !matches!(job, Job::Thumb(_)));
        let new = wishes.into_iter().map(Job::Thumb);
        waiting.extend(new.filter(|job| !busy.contains(job)));
        let any = !waiting.is_empty();
        drop(desk);
        if any {
            self.paint();
        }
    }

    pub fn peek(&mut self, path: PathBuf, kind: &'static str) {
        let mut desk = self.jobs.0.lock().unwrap_or_else(PoisonError::into_inner);
        desk.waiting.retain(|job| !matches!(job, Job::Peek(..)));
        desk.waiting.push_front(Job::Peek(path, kind));
        drop(desk);
        self.paint();
    }

    pub fn inspect(&mut self, path: PathBuf, kind: &'static Kind) {
        let (tell, asked) = (self.tell.clone(), path.clone());
        thread::spawn(move || {
            let facts = Facts::read(&asked, kind);
            tell.say(Told::Facts { path: asked, facts });
        });
        let mut desk = self.jobs.0.lock().unwrap_or_else(PoisonError::into_inner);
        desk.waiting.retain(|job| !matches!(job, Job::Look(..)));
        if kind.family.pictured() {
            desk.waiting.push_front(Job::Look(path, kind.name));
            drop(desk);
            self.paint();
        }
    }

    pub fn launch(&self, paths: Vec<PathBuf>) {
        let tell = self.tell.clone();
        thread::spawn(move || {
            for path in paths {
                if !is_program(&path) {
                    let opened = quiet("gio").arg("open").arg(&path).status();
                    if !opened.is_ok_and(|status| status.success()) {
                        tell.say(Told::Refused(path));
                    }
                } else if may_run(&path) {
                    let tell = tell.clone();
                    thread::spawn(move || run(path, &tell));
                } else {
                    tell.say(Told::Locked(path));
                }
            }
        });
    }

    pub fn unlock(&self, path: PathBuf) {
        let tell = self.tell.clone();
        thread::spawn(move || {
            let unlocked = fs::metadata(&path).and_then(|facts| {
                let mode = facts.permissions().mode() | 0o100;
                fs::set_permissions(&path, Permissions::from_mode(mode))
            });
            match unlocked {
                Ok(()) => run(path, &tell),
                Err(_) => tell.say(Told::Stumbled(path)),
            }
        });
    }

    fn paint(&mut self) {
        if !std::mem::replace(&mut self.painting, true) {
            let thumbs = Arc::new(Thumbs::new());
            for _ in 0..PAINTERS {
                let (jobs, thumbs, tell) = (self.jobs.clone(), thumbs.clone(), self.tell.clone());
                thread::spawn(move || {
                    loop {
                        let job = next_job(&jobs);
                        if let Some(told) = work(&job, thumbs.as_ref().as_ref()) {
                            tell.say(told);
                        }
                        let mut desk = jobs.0.lock().unwrap_or_else(PoisonError::into_inner);
                        desk.busy.retain(|busy| *busy != job);
                    }
                });
            }
        }
        self.jobs.1.notify_all();
    }
}

fn is_program(path: &Path) -> bool {
    let ending = path.extension();
    ending.is_some_and(|ending| ending.eq_ignore_ascii_case("appimage"))
}

fn may_run(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|facts| facts.permissions().mode() & 0o111 != 0)
}

fn quiet(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn run(path: PathBuf, tell: &Teller) {
    let begun = Instant::now();
    let folder = path.parent().unwrap_or(Path::new("/"));
    let ended = quiet(&path).current_dir(folder).process_group(0).status();
    if !ended.is_ok_and(|status| status.success()) && begun.elapsed() < STUMBLE {
        tell.say(Told::Stumbled(path));
    }
}

impl Reader {
    fn run(mut self, asked: &Receiver<Ask>) {
        loop {
            let slow = self.wanted.clone().filter(|_| self.patient);
            let ask = match &slow {
                Some(_) => asked.recv_timeout(SLOW),
                None => asked.recv().map_err(RecvTimeoutError::from),
            };
            let ask = match (ask, slow) {
                (Ok(ask), _) => ask,
                (Err(RecvTimeoutError::Timeout), Some(folder)) => {
                    self.patient = false;
                    self.tell.say(Told::Slow(folder));
                    continue;
                }
                _ => return,
            };
            match ask {
                Ask::Open(folder, sorting) => {
                    self.patient = true;
                    self.sorting = sorting;
                    self.wanted = Some(folder.clone());
                    self.read(folder, Duration::ZERO);
                }
                Ask::Changed(watch) => {
                    let here = self.here.as_ref();
                    if let Some((folder, _)) = here.filter(|(_, seen)| *seen == Some(watch)) {
                        if self.refreshing {
                            self.outdated = true;
                        } else {
                            self.refreshing = true;
                            self.read(folder.clone(), SETTLE.max(self.took));
                        }
                    }
                }
                Ask::Read(reading) => self.finish(reading),
            }
        }
    }

    fn read(&self, folder: PathBuf, after: Duration) {
        let (asks, eyes, sorting) = (self.asks.clone(), self.eyes.clone(), self.sorting);
        let kinds = self.kinds.clone();
        thread::spawn(move || {
            thread::sleep(after);
            let begun = Instant::now();
            let watch = eyes.and_then(|eyes| eyes.look_at(&folder, NOTICES));
            let mut entries = folder::read(&folder, &kinds);
            if let Ok(entries) = &mut entries {
                entries.sort_by(|one, other| sorting.compare(one, other));
            }
            let _ = asks.send(Ask::Read(Reading {
                free: folder::free_space(&folder),
                took: begun.elapsed().min(LONGEST_WAIT),
                folder,
                sorting,
                entries,
                watch,
            }));
        });
    }

    fn finish(&mut self, reading: Reading) {
        let folder = &reading.folder;
        let fresh = self.wanted.take_if(|wanted| wanted == folder).is_some();
        let known = self.here.as_ref().is_some_and(|(here, _)| here == folder);
        let mut unused = reading.watch;
        if reading.entries.is_ok() && (fresh || known) {
            let old = self.here.replace((folder.clone(), reading.watch));
            unused = old.and_then(|(_, watch)| watch);
            self.took = reading.took;
        }
        let kept = self.here.as_ref().and_then(|(_, watch)| *watch);
        if let (Some(eyes), Some(unused)) = (&self.eyes, unused)
            && kept != Some(unused)
        {
            eyes.look_away(unused);
        }
        if known {
            self.refreshing = false;
        } else if fresh {
            (self.refreshing, self.outdated) = (false, false);
        }
        if std::mem::take(&mut self.outdated)
            && let Some(watch) = kept
        {
            let _ = self.asks.send(Ask::Changed(watch));
        }
        if fresh || known {
            self.tell.say(Told::Folder(reading));
        }
    }
}

fn next_job(jobs: &Jobs) -> Job {
    let mut desk = jobs.0.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if let Some(job) = desk.waiting.pop_front() {
            desk.busy.push(job.clone());
            return job;
        }
        desk = jobs.1.wait(desk).unwrap_or_else(PoisonError::into_inner);
    }
}

fn work(job: &Job, thumbs: Option<&Thumbs>) -> Option<Told> {
    Some(match job {
        Job::Thumb(wish) => {
            let path = wish.folder.join(&wish.name);
            let found = thumbs.and_then(|thumbs| thumbs.find(&path, wish.changed, wish.kind));
            let thumb = found.and_then(|image| {
                Some(Thumb {
                    big: Picture::new(smaller(&image, (THUMB_BIG, THUMB_BIG))?),
                    small: Picture::new(smaller(&image, (THUMB_SMALL, THUMB_SMALL))?),
                })
            });
            let wish = wish.clone();
            Told::Thumb { wish, thumb }
        }
        Job::Peek(path, kind) => {
            let picture = thumbs.and_then(|thumbs| thumbs.make(path, kind, PEEK_SIDE));
            let body = match picture {
                Some(picture) => Body::Picture(Picture::new(picture)),
                None => glance(path).unwrap_or(Body::Nothing),
            };
            let path = path.clone();
            Told::Peek { path, body }
        }
        Job::Look(path, kind) => {
            let picture = thumbs?.make(path, kind, LOOK_SIDE)?;
            let picture = Picture::new(smaller(&picture, LOOK)?);
            let path = path.clone();
            Told::Look { path, picture }
        }
    })
}

fn smaller(image: &Image, limit: (f32, f32)) -> Option<Image> {
    let layout = Layout {
        swapped: false,
        opaque: false,
    };
    let size = (image.width as u32, image.height as u32);
    Image::shrink(image.pixels.as_flattened(), size, &layout, limit)
}

fn glance(path: &Path) -> io::Result<Body> {
    let facts = fs::metadata(path)?;
    if facts.is_dir() {
        return Ok(Body::Inside(fs::read_dir(path)?.count()));
    }
    if !facts.is_file() {
        return Ok(Body::Nothing);
    }
    let mut start = Vec::new();
    File::open(path)?.take(PEEK_BYTES).read_to_end(&mut start)?;
    Ok(words(&start).map_or(Body::Nothing, Body::Words))
}

fn words(start: &[u8]) -> Option<Vec<String>> {
    let text = match std::str::from_utf8(start) {
        Ok(text) => text,
        Err(error) if error.error_len().is_none() => {
            std::str::from_utf8(&start[..error.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    let strange = |letter: char| letter.is_control() && !letter.is_whitespace();
    if text.trim().is_empty() || text.contains(strange) {
        return None;
    }
    let lines = text.lines().take(PEEK_LINES);
    Some(lines.map(|line| line.replace('\t', "    ")).collect())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    struct Post {
        scout: Scout,
        folder: PathBuf,
        rings: Arc<AtomicUsize>,
    }

    impl Post {
        fn new(name: &str) -> Self {
            let name = format!("euphony-scout-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            fs::create_dir_all(&folder).unwrap();
            let rings = Arc::new(AtomicUsize::new(0));
            let bell = rings.clone();
            let wake = Arc::new(move || {
                bell.fetch_add(1, Ordering::SeqCst);
            });
            Self {
                scout: Scout::new(wake, Arc::default()),
                folder,
                rings,
            }
        }

        fn hear(&self) -> Told {
            self.scout
                .told
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
        }

        fn open(&self, folder: PathBuf) {
            self.scout.open(folder, Sorting::default());
        }

        fn missing(&self) -> bool {
            matches!(self.hear(), Told::Folder(reading) if reading.entries.is_err())
        }

        fn names(&self) -> Vec<String> {
            match self.hear() {
                Told::Folder(reading) => {
                    let mut names: Vec<String> = reading
                        .entries
                        .unwrap()
                        .iter()
                        .map(|entry| entry.words().into_owned())
                        .collect();
                    names.sort();
                    names
                }
                _ => panic!("no folder"),
            }
        }
    }

    impl Post {
        fn sees(&self, names: &[&str]) {
            while self.names() != names {}
        }
    }

    impl Drop for Post {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn changes_are_told_without_asking_and_only_for_the_open_folder() {
        let post = Post::new("changes");
        let (one, other) = (post.folder.join("one"), post.folder.join("other"));
        fs::create_dir(&one).unwrap();
        fs::create_dir(&other).unwrap();
        post.open(one.clone());
        assert!(post.names().is_empty());
        fs::write(one.join("a"), "").unwrap();
        fs::write(one.join("b"), "").unwrap();
        post.sees(&["a", "b"]);
        fs::rename(one.join("a"), one.join("c")).unwrap();
        post.sees(&["b", "c"]);

        post.open(other.clone());
        assert!(post.names().is_empty());
        fs::write(one.join("late"), "").unwrap();
        fs::write(other.join("here"), "").unwrap();
        assert_eq!(post.names(), ["here"]);

        post.open(post.folder.join("missing"));
        assert!(post.missing());
        fs::remove_file(other.join("here")).unwrap();
        assert!(post.names().is_empty());
        fs::remove_dir(&other).unwrap();
        assert!(post.missing());
        assert!(post.rings.load(Ordering::SeqCst) >= 7);
    }

    #[test]
    fn a_slow_folder_is_announced_once() {
        let (asks, asked) = mpsc::channel();
        let (sender, told) = mpsc::channel();
        let reader = Reader {
            kinds: Arc::default(),
            asks: asks.clone(),
            eyes: None,
            tell: Teller {
                sender,
                wake: Arc::new(|| {}),
            },
            here: None,
            wanted: Some("/far/away".into()),
            sorting: Sorting::default(),
            patient: true,
            refreshing: false,
            outdated: false,
            took: Duration::ZERO,
        };
        thread::spawn(move || reader.run(&asked));
        let slow = told.recv_timeout(SLOW * 3).unwrap();
        assert!(matches!(slow, Told::Slow(folder) if folder == Path::new("/far/away")));
        assert!(told.recv_timeout(SLOW * 2).is_err());
        let folder = std::env::temp_dir();
        asks.send(Ask::Open(folder, Sorting::default())).unwrap();
        let read = told.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(read, Told::Folder(reading) if reading.entries.is_ok()));
    }

    #[test]
    fn a_busy_folder_is_not_read_for_every_change() {
        let post = Post::new("busy");
        post.open(post.folder.clone());
        assert!(post.names().is_empty());
        for number in 0..300 {
            fs::write(post.folder.join(format!("{number}")), "x").unwrap();
        }
        let mut readings = 1;
        while post.names().len() < 300 {
            readings += 1;
        }
        assert!(readings <= 3, "{readings}");
    }

    #[test]
    fn peeking_shows_words_folders_and_nothing_else() {
        let mut post = Post::new("peek");
        let mut body = |name: &str| {
            post.scout.peek(post.folder.join(name), "");
            match post
                .scout
                .told
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
            {
                Told::Peek { path, body } if path.ends_with(name) => body,
                _ => panic!("no peek"),
            }
        };
        let folder =
            std::env::temp_dir().join(format!("euphony-scout-peek-{}", std::process::id()));
        fs::write(folder.join("words"), "one\n\ttwo é\n").unwrap();
        fs::write(folder.join("bytes"), [0, 159, 146, 150]).unwrap();
        fs::write(folder.join("empty"), "").unwrap();
        let long = "é".repeat(PEEK_BYTES as usize);
        fs::write(folder.join("long"), format!("a{long}")).unwrap();
        fs::write(folder.join("many"), "line\n".repeat(500)).unwrap();
        assert!(matches!(body("words"), Body::Words(lines) if lines == ["one", "    two é"]));
        assert!(matches!(body("bytes"), Body::Nothing));
        assert!(matches!(body("empty"), Body::Nothing));
        assert!(matches!(body("gone"), Body::Nothing));
        assert!(matches!(body("long"), Body::Words(lines) if lines.len() == 1));
        assert!(matches!(body("many"), Body::Words(lines) if lines.len() == PEEK_LINES));
        assert!(matches!(body(""), Body::Inside(5)));
    }
}
