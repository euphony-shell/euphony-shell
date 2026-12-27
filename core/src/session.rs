use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc},
    thread,
};

use std::os::unix::process::CommandExt;

use euphony_ui::app::Waker;

use crate::{
    config::READ_ROOM,
    pty::{Pty, Size, fit, folder_of, front, name_of},
};

#[derive(Default)]
struct Inbox {
    bytes: Vec<u8>,
    ended: bool,
}

#[derive(Default)]
struct Shared {
    inbox: Mutex<Inbox>,
    room: Condvar,
}

pub struct Session {
    file: File,
    child: u32,
    alone: bool,
    shared: Arc<Shared>,
    outbox: mpsc::Sender<Vec<u8>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end(&self, wake: &Waker) {
        self.lock().ended = true;
        wake();
    }
}

fn listen(mut file: File, shared: &Shared, wake: &Waker) {
    let mut piece = [0; 4096];
    loop {
        let count = match file.read(&mut piece) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let inbox = shared.lock();
        let full = |inbox: &mut Inbox| inbox.bytes.len() >= READ_ROOM;
        let mut inbox = shared
            .room
            .wait_while(inbox, full)
            .unwrap_or_else(PoisonError::into_inner);
        let first = inbox.bytes.is_empty();
        inbox.bytes.extend_from_slice(&piece[..count]);
        drop(inbox);
        if first {
            wake();
        }
    }
}

impl Session {
    pub fn open(
        words: &[OsString],
        folder: Option<&Path>,
        size: Size,
        wake: &Waker,
    ) -> io::Result<Self> {
        let Pty { file, mut child } = Pty::open(words, folder, size)?;
        let shared = Arc::new(Shared::default());
        let (reading, mut writing) = (file.try_clone()?, file.try_clone()?);
        let (outbox, letters) = mpsc::channel::<Vec<u8>>();
        let process = child.id();
        let (own, waker) = (shared.clone(), wake.clone());
        thread::spawn(move || listen(reading, &own, &waker));
        thread::spawn(move || {
            for bytes in letters {
                if writing.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        let (own, waker) = (shared.clone(), wake.clone());
        thread::spawn(move || {
            let _ = child.wait();
            own.end(&waker);
        });
        Ok(Self {
            file,
            child: process,
            alone: !words.is_empty(),
            shared,
            outbox,
        })
    }

    pub fn take(&self, bytes: &mut Vec<u8>) -> bool {
        bytes.clear();
        let mut inbox = self.shared.lock();
        std::mem::swap(&mut inbox.bytes, bytes);
        let ended = inbox.ended;
        drop(inbox);
        self.shared.room.notify_one();
        ended
    }

    pub fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.outbox.send(bytes);
        }
    }

    pub fn fit(&self, size: Size) {
        if let Err(error) = fit(&self.file, size) {
            eprintln!("cannot tell the program its size: {error}");
        }
    }

    pub fn running(&self) -> Option<String> {
        let front = front(&self.file).filter(|front| self.alone || *front != self.child)?;
        name_of(front)
    }

    pub fn folder(&self) -> Option<PathBuf> {
        let front = front(&self.file).and_then(folder_of);
        front.or_else(|| folder_of(self.child))
    }
}

pub fn launch(program: impl Into<OsString>, words: &[OsString]) {
    let program = program.into();
    let child = Command::new(&program)
        .args(words)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .process_group(0)
        .spawn();
    match child {
        Ok(mut child) => {
            thread::spawn(move || child.wait());
        }
        Err(error) => eprintln!("cannot start {}: {error}", program.display()),
    }
}
