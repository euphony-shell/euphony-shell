use std::{cell::RefCell, collections::HashMap, time::Duration};

use euphony_ui::clock::stamp;
use smithay::{
    backend::drm::{DrmEventMetadata, DrmEventTime},
    output::Output,
    utils::{Clock, Monotonic},
};

use crate::state::Euphony;

const REPORT_EVERY: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(100);
const REST: Duration = Duration::from_secs(2);

thread_local! {
    static METERS: RefCell<HashMap<String, Meter>> = RefCell::default();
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
        eprintln!(
            "{} measure {} {:?}: {report}",
            stamp().unwrap_or_default(),
            output.name(),
            apps(state, output)
        );
    }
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
    use super::*;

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
