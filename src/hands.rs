use std::{
    ffi::{OsString, c_int},
    fs::{self, DirBuilder, File, FileTimes, OpenOptions, Permissions},
    io::{self, ErrorKind, Read},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::Instant,
};

use crate::{
    app::Waker,
    config::{COPY_FLUSH, COPY_NEWS, COPY_PIECE, COPY_QUIET},
    folder::free_space,
    paths::{exists, rename_new, shown, spare},
    trash::Trash,
};

const NEVER_FOLLOW: c_int = 0o400_000 | 0o4000;
const FRESH: &str = "New Folder";
const BLANK: &str = "New File.txt";

unsafe extern "C" {
    fn syncfs(folder: c_int) -> c_int;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Deed {
    Create(PathBuf),
    Write(PathBuf),
    Rename(PathBuf, OsString),
    Copy(Vec<PathBuf>, PathBuf),
    Move(Vec<PathBuf>, PathBuf),
    Discard(Vec<PathBuf>),
    Restore(Vec<PathBuf>),
    Erase(Vec<PathBuf>),
    Undo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Both,
    Replace,
    Skip,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    pub choice: Choice,
    pub always: bool,
}

#[derive(Debug, PartialEq)]
pub enum Word {
    Progress { name: String, share: f32 },
    Clash { name: String, more: bool },
    Done(Outcome),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub words: Option<String>,
    pub landed: Vec<PathBuf>,
    pub renamed: Option<(PathBuf, PathBuf)>,
    pub fresh: bool,
}

type Mark = (u64, u64);
type Copied = (PathBuf, fs::Metadata);

enum Step {
    Made(PathBuf, Mark),
    Moved(PathBuf, PathBuf, Mark),
    Binned(PathBuf, PathBuf, Mark),
    Unbinned(PathBuf, Mark),
}

struct Record {
    name: &'static str,
    rename: bool,
    steps: Vec<Step>,
}

pub struct Hands {
    trash: Trash,
    wake: Waker,
    stop: Arc<AtomicBool>,
    line: Option<Line>,
}

struct Line {
    deeds: Sender<Deed>,
    answers: Sender<Answer>,
    words: Receiver<Word>,
    worker: JoinHandle<()>,
}

struct Meter {
    total: u64,
    done: u64,
    name: String,
    begun: Instant,
    told: Instant,
}

struct Worker {
    trash: Trash,
    words: Sender<Word>,
    wake: Waker,
    answers: Receiver<Answer>,
    stop: Arc<AtomicBool>,
    past: Vec<Record>,
    always: Option<Choice>,
    meter: Meter,
    drafts: usize,
}

struct Placing {
    to: PathBuf,
    replace: bool,
    copy: bool,
}

fn mark(path: &Path) -> io::Result<Mark> {
    let facts = path.symlink_metadata()?;
    Ok((facts.dev(), facts.ino()))
}

fn same(one: &fs::Metadata, other: &fs::Metadata) -> bool {
    let facts = |facts: &fs::Metadata| {
        let changed = (facts.mtime(), facts.mtime_nsec());
        (facts.dev(), facts.ino(), facts.len(), changed)
    };
    facts(one) == facts(other)
}

fn changed(path: &Path) -> io::Error {
    io::Error::other(format!("{} changed in the meantime", called(path)))
}

fn called(path: &Path) -> String {
    shown(path.file_name().unwrap_or(path.as_os_str())).into_owned()
}

fn reason(error: &io::Error) -> String {
    match error.kind() {
        ErrorKind::PermissionDenied => "it is not yours to change".into(),
        ErrorKind::NotFound => "it is gone".into(),
        ErrorKind::AlreadyExists => "that name is taken".into(),
        ErrorKind::StorageFull => "the drive is full".into(),
        ErrorKind::ReadOnlyFilesystem => "the drive can only be read".into(),
        ErrorKind::InvalidFilename => "the name is too long".into(),
        _ => error.to_string(),
    }
}

fn size_of(path: &Path) -> io::Result<u64> {
    let facts = path.symlink_metadata()?;
    if !facts.is_dir() {
        return Ok(if facts.is_file() { facts.len() } else { 0 });
    }
    let inside = fs::read_dir(path)?.map(|entry| size_of(&entry?.path()));
    inside.sum()
}

fn clear(draft: &Path) -> io::Result<()> {
    if !draft.symlink_metadata()?.is_dir() {
        return fs::remove_file(draft);
    }
    fs::set_permissions(draft, Permissions::from_mode(0o700))?;
    for entry in fs::read_dir(draft)? {
        clear(&entry?.path())?;
    }
    fs::remove_dir(draft)
}

fn settle(draft: &Path) -> io::Result<()> {
    let facts = draft.symlink_metadata()?;
    if facts.is_symlink() {
        return Ok(());
    }
    let file = File::open(draft)?;
    if facts.is_file() {
        return file.sync_all();
    }
    match unsafe { syncfs(file.as_raw_fd()) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

impl Hands {
    pub fn new(trash: Trash, wake: Waker) -> Self {
        Self {
            trash,
            wake,
            stop: Arc::default(),
            line: None,
        }
    }

    pub fn trash(&self) -> &Trash {
        &self.trash
    }

    pub fn work(&mut self, deed: Deed) {
        let line = self.line.get_or_insert_with(|| {
            let (deeds, asked) = mpsc::channel();
            let (answers, answered) = mpsc::channel();
            let (sender, words) = mpsc::channel();
            let mut worker = Worker {
                trash: self.trash.clone(),
                words: sender,
                wake: self.wake.clone(),
                answers: answered,
                stop: self.stop.clone(),
                past: Vec::new(),
                always: None,
                meter: Meter::new(),
                drafts: 0,
            };
            let worker = thread::spawn(move || {
                for deed in asked {
                    worker.perform(deed);
                }
            });
            Line {
                deeds,
                answers,
                words,
                worker,
            }
        });
        let _ = line.deeds.send(deed);
    }

    pub fn answer(&self, answer: Answer) {
        if let Some(line) = &self.line {
            let _ = line.answers.send(answer);
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn news(&self) -> Option<Word> {
        self.line.as_ref()?.words.try_recv().ok()
    }
}

impl Drop for Hands {
    fn drop(&mut self) {
        if let Some(line) = self.line.take() {
            drop((line.deeds, line.answers));
            let _ = line.worker.join();
        }
    }
}

impl Meter {
    fn new() -> Self {
        Self {
            total: 0,
            done: 0,
            name: String::new(),
            begun: Instant::now(),
            told: Instant::now(),
        }
    }

    fn due(&mut self) -> bool {
        let due = self.begun.elapsed() >= COPY_QUIET && self.told.elapsed() >= COPY_NEWS;
        if due {
            self.told = Instant::now();
        }
        due
    }
}

impl Worker {
    fn say(&self, word: Word) {
        if self.words.send(word).is_ok() {
            (self.wake)();
        }
    }

    fn perform(&mut self, deed: Deed) {
        self.stop.store(false, Ordering::Relaxed);
        self.always = None;
        self.meter = Meter::new();
        let mut outcome = Outcome::default();
        let mut steps = Vec::new();
        let rename = matches!(deed, Deed::Rename(..));
        let name = match deed {
            Deed::Write(folder) => {
                self.create(&folder, false, &mut steps, &mut outcome);
                "The new file"
            }
            Deed::Create(folder) => {
                self.create(&folder, true, &mut steps, &mut outcome);
                "The new folder"
            }
            Deed::Rename(from, name) => {
                self.rename(&from, &name, &mut steps, &mut outcome);
                "The new name"
            }
            Deed::Copy(items, into) => {
                self.bring(&items, &into, true, &mut steps, &mut outcome);
                "The copy"
            }
            Deed::Move(items, into) => {
                self.bring(&items, &into, false, &mut steps, &mut outcome);
                "The move"
            }
            Deed::Discard(items) => {
                self.discard(&items, &mut steps, &mut outcome);
                "Moving to Trash"
            }
            Deed::Restore(items) => {
                self.each(&items, "put back", &mut outcome, |hands, item, more| {
                    hands.restore(item, more, &mut steps)
                });
                "Putting back"
            }
            Deed::Erase(items) => {
                self.each(&items, "delete", &mut outcome, |hands, item, _| {
                    hands.trash.erase(item).map(|()| None)
                });
                ""
            }
            Deed::Undo => {
                self.undo(&mut outcome);
                ""
            }
        };
        if !steps.is_empty() {
            self.past.push(Record {
                name,
                rename,
                steps,
            });
        }
        self.say(Word::Done(outcome));
    }

    fn each(
        &mut self,
        items: &[PathBuf],
        verb: &str,
        outcome: &mut Outcome,
        mut act: impl FnMut(&mut Self, &Path, bool) -> io::Result<Option<PathBuf>>,
    ) -> usize {
        let mut count = 0;
        let mut refused = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if self.stopped() {
                break;
            }
            match act(self, item, index + 1 < items.len()) {
                Ok(landed) => {
                    count += 1;
                    outcome.landed.extend(landed);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => refused.push((item, error)),
            }
        }
        outcome.words = match refused.as_slice() {
            [] => self.stopped().then(|| "Stopped".into()),
            [(item, error)] => Some(format!("Cannot {verb} {}: {}", called(item), reason(error))),
            [(_, error), ..] => Some(format!(
                "Cannot {verb} {} items: {}",
                refused.len(),
                reason(error)
            )),
        };
        count
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn create(
        &mut self,
        folder: &Path,
        inside: bool,
        steps: &mut Vec<Step>,
        outcome: &mut Outcome,
    ) {
        let (name, what) = if inside {
            (FRESH, "folder")
        } else {
            (BLANK, "file")
        };
        let mut number = 1;
        let made = loop {
            let path = folder.join(match number {
                1 => name.into(),
                _ => spare(name.as_ref(), inside, number),
            });
            number += 1;
            let made = if inside {
                fs::create_dir(&path)
            } else {
                File::create_new(&path).map(drop)
            };
            match made {
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                made => break made.and_then(|()| Ok((mark(&path)?, path))),
            }
        };
        match made {
            Ok((mark, path)) => {
                steps.push(Step::Made(path.clone(), mark));
                outcome.landed.push(path);
                outcome.fresh = true;
            }
            Err(error) => {
                outcome.words = Some(format!("Cannot make a {what} here: {}", reason(&error)));
            }
        }
    }

    fn rename(
        &mut self,
        from: &Path,
        name: &OsString,
        steps: &mut Vec<Step>,
        outcome: &mut Outcome,
    ) {
        let to = from.with_file_name(name);
        let done = mark(from).and_then(|mark| rename_new(from, &to).map(|()| mark));
        match done {
            Ok(mark) => {
                steps.push(Step::Moved(from.into(), to.clone(), mark));
                outcome.landed.push(to.clone());
                outcome.renamed = Some((from.into(), to));
            }
            Err(error) => {
                let words = format!("Cannot rename {}: {}", called(from), reason(&error));
                outcome.words = Some(words);
            }
        }
    }

    fn discard(&mut self, items: &[PathBuf], steps: &mut Vec<Step>, outcome: &mut Outcome) {
        let count = self.each(items, "delete", outcome, |hands, item, _| {
            hands.bin(item, steps).map(|()| None)
        });
        if outcome.words.is_none() {
            outcome.words = Some(match (count, items) {
                (1, [item]) => format!("{} is in Trash", called(item)),
                _ => format!("{count} items are in Trash"),
            });
        }
    }

    fn bin(&self, item: &Path, steps: &mut Vec<Step>) -> io::Result<()> {
        if self.trash.keeps(item) {
            return Err(io::Error::other("it is already in Trash"));
        }
        let mark = mark(item)?;
        let kept = self.trash.discard(item)?;
        steps.push(Step::Binned(item.into(), kept, mark));
        Ok(())
    }

    fn restore(
        &mut self,
        kept: &Path,
        more: bool,
        steps: &mut Vec<Step>,
    ) -> io::Result<Option<PathBuf>> {
        let unknown = || io::Error::other("nobody knows where it was");
        let origin = self.trash.origin(kept).ok_or_else(unknown)?;
        if !origin.parent().is_some_and(Path::is_dir) {
            return Err(io::Error::other("the folder it was in is gone"));
        }
        let Some((to, replace)) = self.choose(&origin, kept, more)? else {
            return Ok(None);
        };
        let placing = Placing {
            to,
            replace,
            copy: false,
        };
        self.place(kept, placing, steps).map(Some)
    }

    fn bring(
        &mut self,
        items: &[PathBuf],
        into: &Path,
        copy: bool,
        steps: &mut Vec<Step>,
        outcome: &mut Outcome,
    ) {
        let drive = into.metadata().map_or(0, |facts| facts.dev());
        let copied = items.iter().filter(|item| {
            let own = item.symlink_metadata().map(|facts| facts.dev());
            copy || own.is_ok_and(|own| own != drive)
        });
        self.meter.total = copied.flat_map(|item| size_of(item)).sum();
        let verb = if copy { "copy" } else { "move" };
        self.each(items, verb, outcome, |hands, item, more| {
            hands.bring_one(item, into, copy, more, steps)
        });
    }

    fn bring_one(
        &mut self,
        item: &Path,
        into: &Path,
        copy: bool,
        more: bool,
        steps: &mut Vec<Step>,
    ) -> io::Result<Option<PathBuf>> {
        let name = item.file_name().ok_or(ErrorKind::PermissionDenied)?;
        let folder = item.symlink_metadata()?.is_dir();
        let home = fs::canonicalize(item.parent().unwrap_or(Path::new("/")))?;
        let into = fs::canonicalize(into)?;
        let (real, target) = (home.join(name), into.join(name));
        if self.trash.keeps(&target) {
            return Err(io::Error::other("Trash only takes what is deleted"));
        }
        if folder && into.starts_with(&real) {
            return Err(io::Error::other("it cannot be put inside itself"));
        }
        let (to, replace) = if home != into {
            match self.choose(&target, &real, more)? {
                Some(chosen) => chosen,
                None => return Ok(None),
            }
        } else if copy {
            (Self::beside(&target, folder), false)
        } else {
            return Ok(None);
        };
        self.place(&real, Placing { to, replace, copy }, steps)
            .map(Some)
    }

    fn beside(target: &Path, folder: bool) -> PathBuf {
        let name = target.file_name().unwrap_or_default();
        let mut names = (2..).map(|number| target.with_file_name(spare(name, folder, number)));
        names
            .find(|path| !exists(path))
            .unwrap_or_else(|| target.into())
    }

    fn choose(
        &mut self,
        target: &Path,
        item: &Path,
        more: bool,
    ) -> io::Result<Option<(PathBuf, bool)>> {
        if !exists(target) {
            return Ok(Some((target.into(), false)));
        }
        let choice = match self.always {
            Some(choice) => choice,
            None => {
                let name = called(target);
                self.say(Word::Clash { name, more });
                let stop = Answer {
                    choice: Choice::Stop,
                    always: false,
                };
                let Answer { choice, always } = self.answers.recv().unwrap_or(stop);
                self.always = always.then_some(choice);
                choice
            }
        };
        match choice {
            Choice::Both => {
                let folder = item.symlink_metadata()?.is_dir();
                Ok(Some((Self::beside(target, folder), false)))
            }
            Choice::Replace if item.starts_with(target) => {
                Err(io::Error::other("it is inside the one it would replace"))
            }
            Choice::Replace => Ok(Some((target.into(), true))),
            Choice::Skip => Ok(None),
            Choice::Stop => {
                self.stop.store(true, Ordering::Relaxed);
                Ok(None)
            }
        }
    }

    fn place(
        &mut self,
        item: &Path,
        Placing { to, replace, copy }: Placing,
        steps: &mut Vec<Step>,
    ) -> io::Result<PathBuf> {
        let into = to.parent().ok_or(ErrorKind::NotFound)?.to_owned();
        let apart = item.symlink_metadata()?.dev() != into.metadata()?.dev();
        let mut copied = Vec::new();
        let mut draft = None;
        if copy || apart {
            let size = size_of(item)?;
            self.meter.total = self.meter.total.max(self.meter.done + size);
            self.meter.name = called(item);
            if free_space(&into).is_some_and(|free| free < size) {
                return Err(ErrorKind::StorageFull.into());
            }
            self.drafts += 1;
            let name = format!(".euphony-{}-{}.part", std::process::id(), self.drafts);
            let path = into.join(name);
            let made = self
                .copy_tree(item, &path, !copy, &mut copied)
                .and_then(|()| settle(&path));
            if let Err(error) = made {
                let _ = clear(&path);
                return Err(error);
            }
            draft = Some(path);
        }
        let ready = draft.as_deref().unwrap_or(item);
        let placed = mark(ready).and_then(|mark| {
            if replace {
                self.bin(&to, steps)?;
            }
            let moved = rename_new(ready, &to);
            if moved.is_err()
                && replace
                && let Some(Step::Binned(from, kept, _)) = steps.pop()
                && rename_new(&kept, &from).is_ok()
            {
                self.trash.forget(&kept);
            }
            moved.map(|()| mark)
        });
        let mark = placed.inspect_err(|_| {
            if let Some(draft) = &draft {
                let _ = clear(draft);
            }
        })?;
        if copy {
            steps.push(Step::Made(to.clone(), mark));
            return Ok(to);
        }
        if apart && let Err(error) = Self::let_go(&into, &copied) {
            steps.push(Step::Made(to, mark));
            let words = format!(
                "the copy is there, but the original stays: {}",
                reason(&error)
            );
            return Err(io::Error::other(words));
        }
        steps.push(if self.trash.origin(item).is_some() {
            self.trash.forget(item);
            Step::Unbinned(to.clone(), mark)
        } else {
            Step::Moved(item.into(), to.clone(), mark)
        });
        Ok(to)
    }

    fn let_go(into: &Path, copied: &[Copied]) -> io::Result<()> {
        File::open(into)?.sync_all()?;
        let check = |path: &Path, facts: &fs::Metadata| {
            let still = same(&path.symlink_metadata()?, facts);
            still.then_some(()).ok_or_else(|| changed(path))
        };
        let mut files = copied.iter().filter(|(_, facts)| !facts.is_dir());
        files.try_for_each(|(path, facts)| check(path, facts))?;
        for (path, facts) in copied {
            if facts.is_dir() {
                fs::remove_dir(path)?;
            } else {
                check(path, facts)?;
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    fn copy_tree(
        &mut self,
        from: &Path,
        to: &Path,
        strict: bool,
        copied: &mut Vec<Copied>,
    ) -> io::Result<()> {
        self.check()?;
        let facts = from.symlink_metadata()?;
        if facts.is_symlink() {
            symlink(fs::read_link(from)?, to)?;
        } else if facts.is_dir() {
            DirBuilder::new().mode(0o700).create(to)?;
            for entry in fs::read_dir(from)? {
                let entry = entry?;
                self.copy_tree(&entry.path(), &to.join(entry.file_name()), strict, copied)?;
            }
            Self::dress(&File::open(to)?, &facts);
        } else {
            self.copy_file(from, to, strict)?;
        }
        copied.push((from.into(), facts));
        Ok(())
    }

    fn copy_file(&mut self, from: &Path, to: &Path, strict: bool) -> io::Result<()> {
        let mut options = OpenOptions::new();
        let source = options.read(true).custom_flags(NEVER_FOLLOW).open(from)?;
        let facts = source.metadata()?;
        if !facts.is_file() {
            return Err(io::Error::other(format!("{} is not a file", called(from))));
        }
        let mut options = OpenOptions::new();
        let mut file = options.write(true).create_new(true).mode(0o600).open(to)?;
        let mut waiting = 0;
        loop {
            self.check()?;
            let count = io::copy(&mut (&source).take(COPY_PIECE), &mut file)?;
            if count == 0 {
                break;
            }
            self.meter.done += count;
            waiting += count;
            if waiting >= COPY_FLUSH {
                file.sync_data()?;
                waiting = 0;
            }
        }
        let now = source.metadata()?;
        if strict && (now.len(), now.modified()?) != (facts.len(), facts.modified()?) {
            return Err(changed(from));
        }
        Self::dress(&file, &facts);
        Ok(())
    }

    fn dress(file: &File, facts: &fs::Metadata) {
        if let (Ok(seen), Ok(changed)) = (facts.accessed(), facts.modified()) {
            let times = FileTimes::new().set_accessed(seen).set_modified(changed);
            let _ = file.set_times(times);
        }
        let _ = file.set_permissions(Permissions::from_mode(facts.mode() & 0o777));
    }

    fn check(&mut self) -> io::Result<()> {
        if self.stopped() {
            return Err(ErrorKind::Interrupted.into());
        }
        if self.meter.due() {
            self.say(Word::Progress {
                name: self.meter.name.clone(),
                share: self.meter.done as f32 / self.meter.total.max(1) as f32,
            });
        }
        Ok(())
    }

    fn undo(&mut self, outcome: &mut Outcome) {
        let Some(Record {
            name,
            rename,
            mut steps,
        }) = self.past.pop()
        else {
            outcome.words = Some("There is nothing to undo".into());
            return;
        };
        let mut refused = None;
        while let Some(step) = steps.pop() {
            match self.take_back(&step) {
                Ok(landed) => {
                    if let Step::Moved(from, to, _) = step
                        && rename
                    {
                        outcome.renamed = Some((to, from));
                    }
                    outcome.landed.extend(landed);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {
                    steps.push(step);
                    self.past.push(Record {
                        name,
                        rename,
                        steps,
                    });
                    outcome.words = Some("Stopped".into());
                    return;
                }
                Err(error) => refused = Some((step, error)),
            }
        }
        outcome.words = Some(match refused {
            None => format!("{name} is undone"),
            Some((step, error)) => {
                let (Step::Made(path, _)
                | Step::Unbinned(path, _)
                | Step::Moved(_, path, _)
                | Step::Binned(path, ..)) = &step;
                format!("Cannot undo {}: {}", called(path), reason(&error))
            }
        });
    }

    fn take_back(&mut self, step: &Step) -> io::Result<Option<PathBuf>> {
        let (Step::Made(now, known)
        | Step::Moved(_, now, known)
        | Step::Binned(_, now, known)
        | Step::Unbinned(now, known)) = step;
        if mark(now)? != *known {
            return Err(io::Error::other("it is another one now"));
        }
        match step {
            Step::Made(path, _) => {
                if fs::remove_dir(path).is_err() {
                    self.trash.discard(path)?;
                }
                Ok(None)
            }
            Step::Unbinned(path, _) => self.trash.discard(path).map(|_| None),
            Step::Moved(from, ..) | Step::Binned(from, ..) => {
                let placing = Placing {
                    to: from.clone(),
                    replace: false,
                    copy: false,
                };
                self.place(now, placing, &mut Vec::new()).map(Some)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    struct Bench {
        hands: Hands,
        home: PathBuf,
        far: PathBuf,
    }

    impl Bench {
        fn new(name: &str) -> Self {
            let own = format!("euphony-hands-{name}-{}", std::process::id());
            let home = std::env::temp_dir().join(&own);
            let far = Path::new("/dev/shm").join(own);
            for folder in ["here/deep", "there"] {
                fs::create_dir_all(home.join(folder)).unwrap();
            }
            fs::create_dir_all(&far).unwrap();
            for name in ["one.txt", "deep/two.txt"] {
                fs::write(home.join("here").join(name), name).unwrap();
            }
            let trash = Trash::new(home.join("Trash"));
            let hands = Hands::new(trash, Arc::new(|| {}));
            Self { hands, home, far }
        }

        fn hear(&self) -> Word {
            let words = &self.hands.line.as_ref().unwrap().words;
            words.recv_timeout(Duration::from_secs(60)).unwrap()
        }

        fn done(&self) -> Outcome {
            loop {
                match self.hear() {
                    Word::Done(outcome) => return outcome,
                    Word::Progress { .. } => {}
                    Word::Clash { name, .. } => panic!("asked about {name}"),
                }
            }
        }

        fn work(&mut self, deed: Deed) -> Outcome {
            self.hands.work(deed);
            self.done()
        }

        fn undone(&mut self) -> String {
            self.work(Deed::Undo).words.unwrap()
        }

        fn clash(&mut self, deed: Deed, choice: Choice) -> Outcome {
            self.hands.work(deed);
            assert!(matches!(self.hear(), Word::Clash { .. }));
            let always = false;
            self.hands.answer(Answer { choice, always });
            self.done()
        }

        fn at(&self, name: &str) -> PathBuf {
            self.home.join(name)
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.at(name)).unwrap_or_else(|_| "-".into())
        }

        fn tree(&self) -> Vec<String> {
            fn walk(folder: &Path, home: &Path, found: &mut Vec<String>) {
                for entry in fs::read_dir(folder).unwrap() {
                    let path = entry.unwrap().path();
                    let name = path.strip_prefix(home).unwrap().display().to_string();
                    let facts = path.symlink_metadata().unwrap();
                    let changed = if facts.is_symlink() { 0 } else { facts.mtime() };
                    found.push(format!("{name} {:o} {changed}", facts.mode()));
                    if facts.is_dir() {
                        found.pop();
                        found.push(name);
                        walk(&path, home, found);
                    }
                }
            }
            let mut found = Vec::new();
            walk(&self.home, &self.home, &mut found);
            walk(&self.far, &self.far, &mut found);
            found.retain(|name| !name.starts_with("Trash"));
            found.sort();
            found
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = clear(&self.home);
            let _ = clear(&self.far);
        }
    }

    #[test]
    fn every_deed_can_be_undone_in_turn() {
        let mut bench = Bench::new("undo");
        let before = bench.tree();
        let (here, there) = (bench.at("here"), bench.at("there"));
        let made = bench.work(Deed::Create(here.clone()));
        assert_eq!(made.landed, [here.join("New Folder")]);
        let again = bench.work(Deed::Create(here.clone()));
        assert_eq!(again.landed, [here.join("New Folder (2)")]);
        let one = here.join("one.txt");
        let renamed = bench.work(Deed::Rename(one.clone(), "uno.txt".into()));
        assert_eq!(renamed.renamed, Some((one.clone(), here.join("uno.txt"))));
        bench.work(Deed::Copy(vec![here.join("deep")], there.clone()));
        assert_eq!(bench.read("there/deep/two.txt"), "deep/two.txt");
        bench.work(Deed::Move(vec![here.join("uno.txt")], there.clone()));
        let binned = bench.work(Deed::Discard(vec![
            there.join("uno.txt"),
            here.join("deep"),
        ]));
        assert_eq!(binned.words.unwrap(), "2 items are in Trash");
        assert_eq!(bench.read("there/uno.txt"), "-");
        for words in [
            "Moving to Trash is undone",
            "The move is undone",
            "The copy is undone",
        ] {
            assert_eq!(bench.undone(), words);
        }
        let back = bench.work(Deed::Undo);
        assert_eq!(back.renamed, Some((here.join("uno.txt"), one)));
        bench.undone();
        assert_eq!(bench.undone(), "The new folder is undone");
        assert_eq!(bench.tree(), before);
        assert_eq!(bench.undone(), "There is nothing to undo");
    }

    #[test]
    fn a_taken_name_is_asked_about_and_nothing_is_lost() {
        let mut bench = Bench::new("clash");
        fs::write(bench.at("there/one.txt"), "old").unwrap();
        let before = bench.tree();
        let deed = |copy: bool| {
            let (items, into) = (
                vec![bench.home.join("here/one.txt")],
                bench.home.join("there"),
            );
            if copy {
                Deed::Copy(items, into)
            } else {
                Deed::Move(items, into)
            }
        };
        let deeds = [deed(true), deed(false)];
        for (deed, stays) in deeds.into_iter().zip(["one.txt", "-"]) {
            bench.clash(deed.clone(), Choice::Skip);
            bench.clash(deed.clone(), Choice::Stop);
            assert_eq!(bench.tree(), before);
            let both = bench.clash(deed.clone(), Choice::Both);
            assert_eq!(both.landed, [bench.at("there/one (2).txt")]);
            assert_eq!(bench.read("there/one.txt"), "old");
            assert_eq!(bench.read("here/one.txt"), stays);
            bench.undone();
            assert_eq!(bench.tree(), before);
            bench.clash(deed, Choice::Replace);
            assert_eq!(bench.read("there/one.txt"), "one.txt");
            assert_eq!(bench.read("Trash/files/one.txt"), "old");
            bench.undone();
            assert_eq!(bench.tree(), before);
        }
        let taken = Deed::Rename(bench.at("here/one.txt"), "deep".into());
        let words = bench.work(taken).words.unwrap();
        assert_eq!(words, "Cannot rename one.txt: that name is taken");
    }

    #[test]
    fn one_answer_can_count_for_the_rest() {
        let mut bench = Bench::new("always");
        fs::write(bench.at("there/one.txt"), "old").unwrap();
        fs::create_dir(bench.at("there/deep")).unwrap();
        let items = vec![bench.at("here/one.txt"), bench.at("here/deep")];
        bench.hands.work(Deed::Copy(items, bench.at("there")));
        let first = Word::Clash {
            name: "one.txt".into(),
            more: true,
        };
        assert_eq!(bench.hear(), first);
        bench.hands.answer(Answer {
            choice: Choice::Both,
            always: true,
        });
        let landed = ["there/one (2).txt", "there/deep (2)"].map(|name| bench.at(name));
        assert_eq!(bench.done().landed, landed);
        assert_eq!(bench.read("there/deep (2)/two.txt"), "deep/two.txt");
        assert_eq!(bench.read("there/one (2).txt"), "one.txt");
    }

    #[test]
    fn moving_to_another_drive_brings_everything_along() {
        let mut bench = Bench::new("far");
        let private = bench.at("here/deep/two.txt");
        fs::set_permissions(&private, Permissions::from_mode(0o600)).unwrap();
        symlink("two.txt", bench.at("here/deep/way")).unwrap();
        let old = FileTimes::new().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(9));
        File::open(&private).unwrap().set_times(old).unwrap();
        let before = bench.tree();
        let far = bench.far.clone();
        assert_ne!(mark(&far).unwrap().0, mark(&bench.home).unwrap().0);
        let moved = bench.work(Deed::Move(vec![bench.at("here/deep")], far.clone()));
        assert_eq!((moved.words, moved.landed), (None, vec![far.join("deep")]));
        assert!(!bench.at("here/deep").exists());
        let facts = far.join("deep/two.txt").metadata().unwrap();
        assert_eq!((facts.mode() & 0o777, facts.mtime()), (0o600, 9));
        assert_eq!(
            fs::read_link(far.join("deep/way")).unwrap(),
            Path::new("two.txt")
        );
        assert_eq!(bench.undone(), "The move is undone");
        assert_eq!(bench.tree(), before);
    }

    #[test]
    fn what_makes_no_sense_is_refused_and_leaves_no_trace() {
        let mut bench = Bench::new("refused");
        fs::create_dir_all(bench.at("here/deep/here/deep")).unwrap();
        fs::set_permissions(bench.at("there"), Permissions::from_mode(0o500)).unwrap();
        let before = bench.tree();
        let (here, deep) = (bench.at("here"), bench.at("here/deep"));
        let itself = "Cannot copy here: it cannot be put inside itself";
        let copy = bench.work(Deed::Copy(vec![here.clone()], deep.clone()));
        assert_eq!(copy.words.unwrap(), itself);
        let private = bench.work(Deed::Copy(vec![deep.clone()], bench.at("there")));
        assert_eq!(
            private.words.unwrap(),
            "Cannot copy deep: it is not yours to change"
        );
        let nested = Deed::Move(vec![bench.at("here/deep/here/deep")], here.clone());
        let nested = bench.clash(nested, Choice::Replace);
        assert_eq!(
            nested.words.unwrap(),
            "Cannot move deep: it is inside the one it would replace"
        );
        let still = bench.work(Deed::Move(vec![deep], here.clone()));
        assert_eq!(still, Outcome::default());
        let erased = bench.work(Deed::Erase(vec![here.join("one.txt")]));
        assert!(erased.words.unwrap().ends_with("it is not in Trash"));
        assert_eq!(bench.tree(), before);
        assert_eq!(bench.undone(), "There is nothing to undo");
    }

    #[test]
    fn trash_gives_back_and_only_then_forgets() {
        let mut bench = Bench::new("trash");
        let before = bench.tree();
        let one = bench.at("here/one.txt");
        let kept = bench.at("Trash/files/one.txt");
        bench.work(Deed::Discard(vec![one.clone()]));
        let into = Deed::Copy(vec![bench.at("here/deep")], bench.at("Trash/files"));
        let words = bench.work(into).words.unwrap();
        assert!(words.ends_with("Trash only takes what is deleted"));
        let back = bench.work(Deed::Restore(vec![kept.clone()]));
        assert_eq!((back.words, back.landed), (None, vec![one]));
        assert_eq!(bench.tree(), before);
        let notes = |bench: &Bench| fs::read_dir(bench.at("Trash/info")).unwrap().count();
        assert_eq!(notes(&bench), 0);
        assert_eq!(bench.undone(), "Putting back is undone");
        assert_eq!((notes(&bench), kept.exists()), (1, true));
        bench.work(Deed::Move(vec![kept.clone()], bench.at("there")));
        assert_eq!(
            (notes(&bench), bench.read("there/one.txt")),
            (0, "one.txt".into())
        );
        bench.undone();
        bench.work(Deed::Erase(vec![kept.clone()]));
        assert_eq!((notes(&bench), kept.exists()), (0, false));
        assert!(bench.undone().ends_with("it is gone"));
    }

    #[test]
    fn undoing_never_touches_a_file_that_came_later() {
        let mut bench = Bench::new("later");
        let one = bench.at("here/one.txt");
        bench.work(Deed::Copy(vec![one.clone()], bench.at("there")));
        fs::write(bench.at("there/new"), "precious").unwrap();
        fs::rename(bench.at("there/new"), bench.at("there/one.txt")).unwrap();
        assert!(bench.undone().ends_with("it is another one now"));
        assert_eq!(bench.read("there/one.txt"), "precious");
        bench.work(Deed::Discard(vec![one.clone()]));
        fs::write(&one, "later").unwrap();
        assert!(bench.undone().ends_with("that name is taken"));
        assert_eq!(bench.read("here/one.txt"), "later");
        assert_eq!(bench.read("Trash/files/one.txt"), "one.txt");
    }

    #[test]
    fn a_stopped_copy_leaves_nothing_behind() {
        let mut bench = Bench::new("stop");
        let big = File::create(bench.at("here/deep/big")).unwrap();
        big.set_len(3 << 30).unwrap();
        fs::create_dir(bench.at("here/deep/locked")).unwrap();
        fs::write(bench.at("here/deep/locked/a"), "a").unwrap();
        let locked = Permissions::from_mode(0o500);
        fs::set_permissions(bench.at("here/deep/locked"), locked).unwrap();
        let before = bench.tree();
        let deed = Deed::Copy(vec![bench.at("here/deep")], bench.at("there"));
        bench.hands.work(deed);
        let Word::Progress { name, share } = bench.hear() else {
            panic!("it was done too soon")
        };
        assert_eq!(name, "deep");
        assert!(share > 0.0 && share < 1.0);
        bench.hands.stop();
        assert_eq!(bench.done().words.unwrap(), "Stopped");
        assert_eq!(bench.tree(), before);
    }

    #[test]
    fn what_changed_after_it_was_copied_is_not_deleted() {
        let bench = Bench::new("late");
        let (one, two) = (bench.at("here/one.txt"), bench.at("here/deep/two.txt"));
        let copied: Vec<Copied> = [&two, &bench.at("here/deep"), &one]
            .map(|path| (path.clone(), path.symlink_metadata().unwrap()))
            .to_vec();
        fs::write(&one, "written meanwhile").unwrap();
        let late = Worker::let_go(&bench.far, &copied).unwrap_err();
        assert_eq!(late.to_string(), "one.txt changed in the meantime");
        assert_eq!(bench.read("here/one.txt"), "written meanwhile");
        assert_eq!(bench.read("here/deep/two.txt"), "deep/two.txt");
        let one = (one.clone(), one.symlink_metadata().unwrap());
        Worker::let_go(&bench.far, &[&copied[..2], &[one]].concat()).unwrap();
        assert_eq!(fs::read_dir(bench.at("here")).unwrap().count(), 0);
    }

    #[test]
    fn closing_waits_for_the_work_to_end() {
        let mut bench = Bench::new("closing");
        let items = vec![bench.at("here/one.txt"), bench.at("here/deep")];
        bench.hands.work(Deed::Move(items, bench.far.clone()));
        let trash = Trash::new(bench.at("Trash"));
        drop(std::mem::replace(
            &mut bench.hands,
            Hands::new(trash, Arc::new(|| {})),
        ));
        assert!(bench.far.join("deep/two.txt").exists());
        assert!(!bench.at("here/one.txt").exists());
        fs::write(bench.at("there/deep"), "in the way").unwrap();
        let clash = Deed::Copy(vec![bench.far.join("deep")], bench.at("there"));
        bench.hands.work(clash);
        let trash = Trash::new(bench.at("Trash"));
        drop(std::mem::replace(
            &mut bench.hands,
            Hands::new(trash, Arc::new(|| {})),
        ));
        assert_eq!(bench.read("there/deep"), "in the way");
    }
}
