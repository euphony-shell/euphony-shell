use std::{
    env,
    error::Error,
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

use crate::{
    clock,
    config::{FILM_CHUNK, FILM_PATIENCE, FILM_PULSE, FILM_RATE, FILM_ROOM},
    encoder::{self, Encoder},
    folder::free_space,
    momento::fresh,
    remote::Remote,
    rooms,
};

const USAGE: &str = "usage: euphony-ui film screens | SCREEN X Y WIDTH HEIGHT [quiet]";
const CLOSING: Duration = Duration::from_millis(10);

#[derive(Debug, PartialEq, Eq)]
enum Cue {
    Rolling((u32, u32), PathBuf),
    Shot,
    Kept,
    Broken,
    Cut,
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Ask,
    Write,
    Wait(Duration),
    GiveUp,
}

struct Reel {
    asked: Option<Instant>,
    waiting: bool,
    fresh: bool,
    writing: Option<Instant>,
    written: Option<Instant>,
}

impl Cue {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split('\t');
        match fields.next()? {
            "rolling" => {
                let size = (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
                Some(Self::Rolling(size, fields.next()?.into()))
            }
            "shot" => Some(Self::Shot),
            "cut" => Some(Self::Cut),
            _ => None,
        }
    }
}

impl Reel {
    fn new() -> Self {
        Self {
            asked: None,
            waiting: false,
            fresh: false,
            writing: None,
            written: None,
        }
    }

    fn step(&self, now: Instant) -> Step {
        let until = |then: Instant, step: Step| match then.checked_duration_since(now) {
            Some(left) if !left.is_zero() => Step::Wait(left),
            _ => step,
        };
        if let Some(since) = self.writing {
            return until(since + FILM_PATIENCE, Step::GiveUp);
        }
        if self.fresh {
            return Step::Write;
        }
        if !self.waiting {
            let pace = Duration::from_secs(1) / FILM_RATE;
            return self
                .asked
                .map_or(Step::Ask, |asked| until(asked + pace, Step::Ask));
        }
        match self.written {
            Some(written) => until(written + FILM_PULSE, Step::Write),
            None => Step::Wait(FILM_PULSE),
        }
    }
}

fn listen(answers: impl Iterator<Item = String> + Send + 'static, cues: Sender<Cue>) {
    thread::spawn(move || {
        for cue in answers.filter_map(|line| Cue::parse(&line)) {
            if cues.send(cue).is_err() {
                return;
            }
        }
        let _ = cues.send(Cue::Cut);
    });
}

fn copy(film: &File, length: u64, to: &mut ChildStdin, chunk: &mut [u8]) -> io::Result<()> {
    let mut done = 0;
    while done < length {
        let part = chunk.len().min((length - done) as usize);
        film.read_exact_at(&mut chunk[..part], done)?;
        to.write_all(&chunk[..part])?;
        done += part as u64;
    }
    Ok(())
}

fn write_along(film: File, mut to: ChildStdin, orders: Receiver<()>, cues: Sender<Cue>) {
    thread::spawn(move || {
        let length = film.metadata().map_or(0, |film| film.len());
        let mut chunk = vec![0; FILM_CHUNK];
        for () in orders {
            let kept = copy(&film, length, &mut to, &mut chunk).is_ok();
            if cues
                .send(if kept { Cue::Kept } else { Cue::Broken })
                .is_err()
                || !kept
            {
                return;
            }
        }
    });
}

fn record(
    reel: &mut Reel,
    remote: &mut Remote,
    cues: &Receiver<Cue>,
    pen: Sender<()>,
    folder: &Path,
) -> Result<(), Box<dyn Error>> {
    let mut looked = Instant::now();
    let mut last = false;
    loop {
        let now = Instant::now();
        let rest = match reel.step(now) {
            Step::Ask | Step::Wait(_) if last && reel.writing.is_none() => return Ok(()),
            Step::Ask => {
                remote.ask("next")?;
                reel.asked = Some(now);
                reel.waiting = true;
                continue;
            }
            Step::Write => {
                reel.fresh = false;
                reel.writing = Some(now);
                pen.send(())?;
                continue;
            }
            Step::GiveUp => return Err("the encoder does not go on".into()),
            Step::Wait(rest) => rest,
        };
        match cues.recv_timeout(rest) {
            Ok(Cue::Shot) => {
                reel.waiting = false;
                reel.fresh = true;
            }
            Ok(Cue::Kept) => {
                reel.writing = None;
                reel.written = Some(Instant::now());
                if looked.elapsed() > FILM_PULSE {
                    looked = Instant::now();
                    if free_space(folder).is_some_and(|room| room < FILM_ROOM) {
                        eprintln!("the disk is nearly full, the recording ends here");
                        remote.ask("cut")?;
                    }
                }
            }
            Ok(Cue::Broken) => return Err("the encoder stopped".into()),
            Ok(Cue::Cut) | Err(RecvTimeoutError::Disconnected) if !last => {
                last = true;
                reel.fresh = reel.written.is_some() || reel.fresh;
            }
            Ok(_) | Err(_) => {}
        }
    }
}

fn close(encoder: &mut Child) -> io::Result<()> {
    let begun = Instant::now();
    while encoder.try_wait()?.is_none() {
        if begun.elapsed() > FILM_PATIENCE {
            encoder.kill()?;
            encoder.wait()?;
            break;
        }
        thread::sleep(CLOSING);
    }
    Ok(())
}

fn settle(draft: &Path, folder: &Path, stamp: &str) -> Result<PathBuf, Box<dyn Error>> {
    let size = fs::metadata(draft)?.len();
    if free_space(folder).is_some_and(|room| room < size + FILM_ROOM) {
        return Ok(draft.to_owned());
    }
    let (_, film) = fresh(folder, &format!("Recording_{stamp}"), "mp4")?;
    let packed = encoder::repack(draft, &film)?.success()
        && File::open(&film).and_then(|film| film.sync_all()).is_ok();
    let _ = fs::remove_file(if packed { draft } else { &film });
    Ok(if packed { film } else { draft.to_owned() })
}

fn film(wish: &str, sound: bool) -> Result<PathBuf, Box<dyn Error>> {
    let encoder = Encoder::choose().ok_or("no video encoder works, is ffmpeg installed?")?;
    let sound = sound && encoder::hears();
    let folder = rooms::standard("VIDEOS")
        .or_else(|| Some(env::home_dir()?.join("Videos")))
        .ok_or("there is no home folder")?
        .join("Recordings");
    fs::create_dir_all(&folder)?;
    let mut remote = Remote::connect()?;
    let (sender, cues) = mpsc::channel();
    listen(remote.answers()?, sender.clone());
    remote.ask(&format!("film {wish}"))?;
    let Ok(Cue::Rolling(size, path)) = cues.recv_timeout(FILM_PATIENCE) else {
        return Err("the screen cannot be recorded now".into());
    };
    let pictures = File::open(path)?;
    let stamp = clock::stamp().ok_or("the time is unknown")?;
    let (_, draft) = fresh(&folder, &format!("Recording_{stamp}"), "mkv")?;
    let mut running = encoder.start(size, sound, &draft)?;
    let input = running.stdin.take().ok_or("the encoder does not listen")?;
    let (pen, orders) = mpsc::channel();
    write_along(pictures, input, orders, sender);
    let mut reel = Reel::new();
    let ended = record(&mut reel, &mut remote, &cues, pen, &folder);
    let _ = remote.ask("cut");
    close(&mut running)?;
    if reel.written.is_none() {
        let _ = fs::remove_file(&draft);
        return Err(ended.err().unwrap_or("nothing was recorded".into()));
    }
    if let Err(error) = ended {
        eprintln!("the recording ended early: {error}");
    }
    settle(&draft, &folder, &stamp)
}

pub fn run(words: &[String]) -> Result<(), Box<dyn Error>> {
    let (wish, sound) = match words {
        [wish @ .., last] if last == "quiet" => (wish, false),
        wish => (wish, true),
    };
    if wish.len() != 5 && wish != ["screens"] {
        return Err(USAGE.into());
    }
    let news = match film(&wish.join(" "), sound) {
        Ok(path) => format!("filmed {}", path.display()),
        Err(error) => {
            eprintln!("failed to record: {error}");
            format!("unfilmed {error}")
        }
    };
    Remote::connect()?.tell(&[&news])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_from_the_shell_are_understood() {
        assert_eq!(
            Cue::parse("rolling\t640\t480\t/run/user/1/film"),
            Some(Cue::Rolling((640, 480), "/run/user/1/film".into()))
        );
        assert_eq!(Cue::parse("shot"), Some(Cue::Shot));
        assert_eq!(Cue::parse("cut"), Some(Cue::Cut));
        assert_eq!(Cue::parse("rolling\t640"), None);
        assert_eq!(Cue::parse("nonsense"), None);
    }

    #[test]
    fn a_new_picture_is_asked_for_at_a_steady_pace() {
        let start = Instant::now();
        let mut reel = Reel::new();
        assert_eq!(reel.step(start), Step::Ask);
        reel.asked = Some(start);
        reel.waiting = true;
        assert_eq!(reel.step(start), Step::Wait(FILM_PULSE));
        reel.waiting = false;
        reel.fresh = true;
        assert_eq!(reel.step(start), Step::Write);
        reel.fresh = false;
        reel.writing = Some(start);
        assert_eq!(reel.step(start), Step::Wait(FILM_PATIENCE));
        assert_eq!(reel.step(start + FILM_PATIENCE), Step::GiveUp);
        reel.writing = None;
        reel.written = Some(start);
        let pace = Duration::from_secs(1) / FILM_RATE;
        assert_eq!(reel.step(start), Step::Wait(pace));
        assert_eq!(reel.step(start + pace), Step::Ask);
    }

    #[test]
    fn a_still_screen_repeats_its_picture_once_in_a_while() {
        let start = Instant::now();
        let reel = Reel {
            asked: Some(start),
            waiting: true,
            fresh: false,
            writing: None,
            written: Some(start),
        };
        assert_eq!(reel.step(start), Step::Wait(FILM_PULSE));
        assert_eq!(reel.step(start + FILM_PULSE), Step::Write);
    }
}
