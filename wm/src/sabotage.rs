use std::{
    error::Error,
    sync::OnceLock,
    time::{Duration, Instant},
};

use smithay::reexports::calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};

use crate::state::Euphony;

static SABOTAGE: OnceLock<(Instant, Vec<Fault>)> = OnceLock::new();

#[derive(Debug, PartialEq)]
struct Fault {
    screen: String,
    from: Duration,
    until: Option<Duration>,
}

impl Fault {
    fn parse(text: &str) -> Option<Self> {
        let seconds = |text: &str| Duration::try_from_secs_f64(text.parse().ok()?).ok();
        let (screen, time) = text.split_once('@')?;
        let (from, until) = match time.split_once('-') {
            Some((from, until)) => (from, Some(seconds(until)?)),
            None => (time, None),
        };
        Some(Self {
            screen: screen.to_owned(),
            from: seconds(from)?,
            until,
        })
    }

    fn hits(&self, screen: &str, now: Duration) -> bool {
        self.screen == screen && now >= self.from && self.until.is_none_or(|until| now < until)
    }
}

pub fn prepare(handle: &LoopHandle<'static, Euphony>) -> Result<(), Box<dyn Error>> {
    let plan = std::env::var("EUPHONY_BREAK").unwrap_or_default();
    let faults = plan
        .split_whitespace()
        .map(|text| Fault::parse(text).ok_or_else(|| format!("cannot understand {text}")))
        .collect::<Result<Vec<_>, _>>()?;
    for fault in &faults {
        handle.insert_source(Timer::from_duration(fault.from), |_, _, state| {
            state.redraw_all();
            TimeoutAction::Drop
        })?;
    }
    eprintln!("sabotage planned: {faults:?}");
    SABOTAGE.get_or_init(|| (Instant::now(), faults));
    Ok(())
}

pub fn check(screen: &str) -> Result<(), Box<dyn Error>> {
    let broken = SABOTAGE.get().is_some_and(|(start, faults)| {
        faults
            .iter()
            .any(|fault| fault.hits(screen, start.elapsed()))
    });
    if broken {
        return Err("broken on purpose".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_with_an_end_heals() {
        let fault = Fault::parse("HDMI-A-1@15-15.2").unwrap();
        assert!(!fault.hits("HDMI-A-1", Duration::from_secs(14)));
        assert!(fault.hits("HDMI-A-1", Duration::from_millis(15_100)));
        assert!(!fault.hits("HDMI-A-1", Duration::from_secs(16)));
        assert!(!fault.hits("eDP-1", Duration::from_millis(15_100)));
    }

    #[test]
    fn a_fault_without_an_end_stays() {
        let fault = Fault::parse("eDP-1@45").unwrap();
        assert!(!fault.hits("eDP-1", Duration::from_secs(44)));
        assert!(fault.hits("eDP-1", Duration::from_secs(9000)));
        assert_eq!(Fault::parse("eDP-1"), None);
    }
}
