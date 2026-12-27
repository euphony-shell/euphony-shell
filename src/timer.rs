use std::{
    env, fs, io,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::config::{TIMER_FILE, TIMER_LONGEST, TIMER_SOUND};

const MINUTE: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Running(SystemTime),
    Paused(Duration),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Countdown {
    total: Duration,
    state: State,
}

impl Countdown {
    pub fn new(minutes: u32, now: SystemTime) -> Self {
        let total = MINUTE * minutes.clamp(1, TIMER_LONGEST);
        Self {
            total,
            state: State::Running(now + total),
        }
    }

    pub fn left(&self, now: SystemTime) -> Duration {
        match self.state {
            State::Running(end) => end.duration_since(now).unwrap_or_default().min(self.total),
            State::Paused(left) => left,
        }
    }

    pub fn share(&self, now: SystemTime) -> f32 {
        self.left(now).as_secs_f32() / self.total.as_secs_f32()
    }

    pub fn minutes(&self) -> u32 {
        (self.total.as_secs() / 60) as u32
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Running(_))
    }

    pub fn is_over(&self, now: SystemTime) -> bool {
        self.is_running() && self.left(now).is_zero()
    }

    pub fn toggle(&mut self, now: SystemTime) {
        self.state = match self.state {
            State::Running(_) => State::Paused(self.left(now)),
            State::Paused(left) => State::Running(now + left),
        };
    }

    pub fn extend(&mut self, now: SystemTime) {
        if self.minutes() >= TIMER_LONGEST {
            return;
        }
        let left = self.left(now) + MINUTE;
        self.total += MINUTE;
        self.state = match self.state {
            State::Running(_) => State::Running(now + left),
            State::Paused(_) => State::Paused(left),
        };
    }

    fn written(&self) -> String {
        let (word, time) = match self.state {
            State::Running(end) => ("until", end.duration_since(UNIX_EPOCH).unwrap_or_default()),
            State::Paused(left) => ("paused", left),
        };
        format!("{word} {} {}\n", time.as_millis(), self.total.as_secs())
    }

    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split_whitespace();
        let word = fields.next()?;
        let time = Duration::from_millis(fields.next()?.parse().ok()?);
        let total = Duration::from_secs(fields.next()?.parse().ok()?);
        let longest = MINUTE * TIMER_LONGEST;
        if total.is_zero() || total > longest {
            return None;
        }
        let state = match word {
            "until" => State::Running(UNIX_EPOCH.checked_add(time)?),
            "paused" if time <= total => State::Paused(time),
            _ => return None,
        };
        Some(Self { total, state })
    }
}

fn place() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?).join(TIMER_FILE))
}

pub fn recall() -> Option<Countdown> {
    Countdown::parse(&fs::read_to_string(place()?).ok()?)
}

pub fn remember(countdown: Option<&Countdown>) {
    let Some(place) = place() else {
        return;
    };
    let kept = match countdown {
        Some(countdown) => fs::write(&place, countdown.written()),
        None => match fs::remove_file(&place) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        },
    };
    if let Err(error) = kept {
        eprintln!("cannot remember the timer: {error}");
    }
}

pub fn ring() {
    thread::spawn(|| {
        let played = Command::new("pw-play")
            .arg(TIMER_SOUND)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if let Err(error) = played {
            eprintln!("the timer cannot be heard: {error}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    #[test]
    fn a_timer_counts_down_stops_for_a_pause_and_ends_once() {
        let start = UNIX_EPOCH + seconds(1000);
        let mut timer = Countdown::new(5, start);
        assert_eq!(timer.left(start + seconds(60)), seconds(240));
        assert_eq!(timer.share(start + seconds(150)), 0.5);
        timer.toggle(start + seconds(60));
        assert_eq!(timer.left(start + seconds(900)), seconds(240));
        assert!(!timer.is_over(start + seconds(900)));
        timer.toggle(start + seconds(900));
        assert!(!timer.is_over(start + seconds(1139)));
        assert!(timer.is_over(start + seconds(1140)));
        assert_eq!(timer.left(start + seconds(9000)), Duration::ZERO);
    }

    #[test]
    fn a_minute_can_be_added_up_to_the_longest_timer() {
        let start = UNIX_EPOCH + seconds(1000);
        let mut timer = Countdown::new(1, start);
        timer.extend(start + seconds(30));
        assert_eq!(timer.left(start + seconds(30)), seconds(90));
        assert_eq!(timer.minutes(), 2);
        let mut timer = Countdown::new(TIMER_LONGEST + 5, start);
        timer.extend(start);
        assert_eq!(timer.minutes(), TIMER_LONGEST);
    }

    #[test]
    fn a_timer_survives_being_written_down() {
        let start = UNIX_EPOCH + seconds(1000);
        let mut timer = Countdown::new(25, start);
        assert_eq!(Countdown::parse(&timer.written()), Some(timer));
        timer.toggle(start + seconds(100));
        assert_eq!(Countdown::parse(&timer.written()), Some(timer));
        for broken in [
            "",
            "until",
            "until x 5",
            "until 5 0",
            "paused 9000 1",
            "gone 1 1",
        ] {
            assert_eq!(Countdown::parse(broken), None, "{broken}");
        }
        assert_eq!(Countdown::parse("until 5 999999999"), None);
    }
}
