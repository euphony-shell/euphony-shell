use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs::{self, File, read_to_string},
    io,
    os::fd::AsFd,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use euphony_ui::clock::stamp;
use smithay::{
    backend::drm::{DrmEventMetadata, DrmEventTime},
    output::Output,
    utils::{Clock, Monotonic},
};

use crate::{config::LONGEST_LOG, state::Euphony};

const REPORT_EVERY: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(100);
const REST: Duration = Duration::from_secs(2);
const WEIGH_EVERY: Duration = Duration::from_secs(300);

thread_local! {
    static METERS: RefCell<HashMap<String, Meter>> = RefCell::default();
    static WEIGHED: Cell<Option<Instant>> = const { Cell::new(None) };
}

#[derive(Default)]
struct Meter {
    since: Option<Duration>,
    last: Option<Duration>,
    gaps: Vec<Duration>,
    pauses: Vec<Duration>,
    work: Vec<Duration>,
}

impl Meter {
    fn shown(&mut self, now: Duration, refresh: Duration) -> Option<String> {
        if let Some(last) = self.last.replace(now) {
            let gap = now.saturating_sub(last);
            if gap < PAUSE {
                self.gaps.push(gap);
            } else if gap < REST {
                self.pauses.push(gap);
            }
        }
        let since = *self.since.get_or_insert(now);
        if now.saturating_sub(since) < REPORT_EVERY || self.gaps.is_empty() {
            return None;
        }
        let report = self.report(refresh);
        self.since = Some(now);
        self.gaps.clear();
        self.pauses.clear();
        self.work.clear();
        Some(report)
    }

    fn report(&mut self, refresh: Duration) -> String {
        let late = self
            .gaps
            .iter()
            .filter(|gap| **gap > refresh.mul_f64(1.5))
            .count();
        let frames = self.gaps.len();
        let longest = self.pauses.iter().max().copied().unwrap_or_default();
        format!(
            "{frames} frames, {late} late ({:.1}%), {} pauses up to {} ms, gap {}, work {}",
            100.0 * late as f64 / frames as f64,
            self.pauses.len(),
            longest.as_millis(),
            spread(&mut self.gaps),
            spread(&mut self.work),
        )
    }
}

fn spread(times: &mut [Duration]) -> String {
    times.sort_unstable();
    let at = |share: usize| {
        times
            .get(times.len().saturating_sub(1) * share / 100)
            .map_or(0.0, |time| time.as_secs_f64() * 1000.0)
    };
    format!(
        "median {:.2} ms p99 {:.2} ms worst {:.2} ms",
        at(50),
        at(99),
        at(100)
    )
}

pub fn prepared(output: &Output, work: Duration) {
    METERS.with_borrow_mut(|meters| {
        meters.entry(output.name()).or_default().work.push(work);
    });
}

pub fn shown(state: &Euphony, output: &Output, event: Option<DrmEventMetadata>) {
    let now = match event.map(|event| event.time) {
        Some(DrmEventTime::Monotonic(time)) => time,
        _ => Clock::<Monotonic>::new().now().into(),
    };
    let Some(mode) = output.current_mode() else {
        return;
    };
    let refresh = Duration::from_secs_f64(1000.0 / f64::from(mode.refresh));
    let report = METERS
        .with_borrow_mut(|meters| meters.entry(output.name()).or_default().shown(now, refresh));
    if let Some(report) = report {
        log!(
            "{} measure {} {:?}: {report}",
            stamp().unwrap_or_default(),
            output.name(),
            apps(state, output)
        );
    }
}

pub fn weigh() {
    if WEIGHED
        .get()
        .is_some_and(|last| last.elapsed() < WEIGH_EVERY)
    {
        return;
    }
    WEIGHED.set(Some(Instant::now()));
    thread::spawn(|| {
        let read = |file: &str| read_to_string(format!("/proc/self/{file}")).unwrap_or_default();
        let (sums, maps) = (read("smaps_rollup"), read("maps"));
        log!(
            "{} memory {} MB, held {} MB, swapped {} MB, NVIDIA driver {} MB",
            stamp().unwrap_or_default(),
            sum_of(&sums, "Pss:"),
            sum_of(&sums, "Locked:"),
            sum_of(&sums, "SwapPss:"),
            held_by(&maps, "/dev/nvidiactl")
        );
        let log = io::stderr().as_fd().try_clone_to_owned();
        let place = fs::read_link("/proc/self/fd/2");
        let trimmed = log.and_then(|log| trim(&log.into(), &place?, LONGEST_LOG));
        if let Err(error) = trimmed {
            log!("the log keeps growing: {error}");
        }
    });
}

fn trim(log: &File, place: &Path, longest: u64) -> io::Result<()> {
    let facts = log.metadata()?;
    if !facts.is_file() || facts.len() <= longest {
        return Ok(());
    }
    let kept = fs::copy(place, place.with_added_extension("old"));
    log.set_len(0)?;
    kept.map(drop)
}

fn sum_of(sums: &str, name: &str) -> u64 {
    sums.lines()
        .find_map(|line| {
            line.strip_prefix(name)?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .map_or(0, |held: u64| held / 1024)
}

fn held_by(maps: &str, file: &str) -> u64 {
    let ours = maps.lines().filter(|line| line.ends_with(file));
    let sizes = ours.filter_map(|line| {
        let (from, to) = line.split_whitespace().next()?.split_once('-')?;
        let at = |text| u64::from_str_radix(text, 16).ok();
        at(to)?.checked_sub(at(from)?)
    });
    sizes.sum::<u64>() / 1024 / 1024
}

fn apps(state: &Euphony, output: &Output) -> Vec<String> {
    state
        .space
        .elements_for_output(output)
        .map(|window| state.app_id_of(window))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn a_long_log_is_kept_once_and_begun_again() {
        let folder = std::env::temp_dir().join(format!("euphony-log-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let place = folder.join("shell.log");
        let open = || File::options().append(true).create(true).open(&place);
        let (mut log, mut other) = (open().unwrap(), open().unwrap());
        log.write_all(b"first\n").unwrap();
        trim(&log, &place, 6).unwrap();
        assert_eq!(fs::read(&place).unwrap(), b"first\n");
        other.write_all(b"second\n").unwrap();
        trim(&log, &place, 6).unwrap();
        other.write_all(b"third\n").unwrap();
        assert_eq!(fs::read(&place).unwrap(), b"third\n");
        let old = fs::read(folder.join("shell.log.old")).unwrap();
        assert_eq!(old, b"first\nsecond\n");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn weighs_what_the_system_reports() {
        let sums = "00400000-7ffd [rollup]\nRss: 9000 kB\nPss:   122880 kB\nPss_Dirty: 7 kB\nSwapPss:  46080 kB\n";
        assert_eq!(sum_of(sums, "Pss:"), 120);
        assert_eq!(sum_of(sums, "SwapPss:"), 45);
        assert_eq!(sum_of(sums, "Locked:"), 0);
        let maps = "70000000-70400000 rw-s 00000000 00:06 700 /dev/nvidiactl\n\
                    80000000-80200000 rw-s 00000000 00:06 700 /dev/nvidiactl\n\
                    90000000-90900000 rw-p 00000000 00:00 0 [heap]\n";
        assert_eq!(held_by(maps, "/dev/nvidiactl"), 6);
    }

    #[test]
    fn counts_pauses_apart_from_late_frames() {
        let refresh = Duration::from_millis(7);
        let mut meter = Meter::default();
        let mut now = Duration::from_secs(100);
        let mut report = None;
        for frame in 0..900 {
            now += match frame {
                100 => Duration::from_millis(14),
                200 => Duration::from_millis(400),
                _ => refresh,
            };
            report = report.or(meter.shown(now, refresh));
        }
        let report = report.expect("five seconds have passed");
        assert!(report.contains(" 1 late"), "{report}");
        assert!(report.contains(" 1 pauses up to 400 ms"), "{report}");
        assert!(report.contains("worst 14.00 ms"), "{report}");
    }
}
