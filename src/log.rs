use std::{
    fmt::Arguments,
    io::{self, Write},
    sync::{
        OnceLock,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::Duration,
};

const WAITING_LINES: usize = 1024;

static ASIDE: OnceLock<SyncSender<Line>> = OnceLock::new();

enum Line {
    Words(String),
    Mark(SyncSender<()>),
}

#[macro_export]
macro_rules! log {
    ($($words:tt)*) => {
        $crate::log::write(::std::format_args!($($words)*))
    };
}

pub fn write(words: Arguments) {
    let line = format!("{words}\n");
    match ASIDE.get() {
        Some(aside) => drop(aside.try_send(Line::Words(line))),
        None => drop(io::stderr().write_all(line.as_bytes())),
    }
}

pub fn write_aside() {
    let (aside, lines) = sync_channel(WAITING_LINES);
    let writer = thread::Builder::new().name("log".into());
    if writer.spawn(move || keep(&lines, io::stderr())).is_ok() {
        let _ = ASIDE.set(aside);
    }
}

pub fn finish(patience: Duration) {
    let (reached, mark) = sync_channel(1);
    if let Some(aside) = ASIDE.get()
        && aside.try_send(Line::Mark(reached)).is_ok()
    {
        let _ = mark.recv_timeout(patience);
    }
}

fn keep(lines: &Receiver<Line>, mut log: impl Write) {
    for line in lines {
        match line {
            Line::Words(words) => drop(log.write_all(words.as_bytes())),
            Line::Mark(reached) => drop(reached.try_send(())),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc::channel, time::Instant};

    use super::*;

    struct Slow(Vec<u8>, std::sync::mpsc::Sender<Vec<u8>>);

    impl Write for Slow {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            thread::sleep(Duration::from_millis(20));
            if bytes == b"lost\n" {
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.0.extend(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for Slow {
        fn drop(&mut self) {
            let _ = self.1.send(std::mem::take(&mut self.0));
        }
    }

    #[test]
    fn a_slow_or_full_disk_never_holds_up_who_writes() {
        let (told, written) = channel();
        let (aside, lines) = sync_channel(WAITING_LINES);
        let writer = thread::spawn(move || keep(&lines, Slow(Vec::new(), told)));
        let begun = Instant::now();
        for words in ["one\n", "lost\n", "two\n", "three\n"] {
            aside.try_send(Line::Words(words.into())).unwrap();
        }
        assert!(begun.elapsed() < Duration::from_millis(20));
        let (reached, mark) = sync_channel(1);
        aside.try_send(Line::Mark(reached)).unwrap();
        mark.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(begun.elapsed() >= Duration::from_millis(80));
        drop(aside);
        writer.join().unwrap();
        assert_eq!(written.recv().unwrap(), b"one\ntwo\nthree\n");
    }
}
