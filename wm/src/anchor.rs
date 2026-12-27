use std::{
    ffi::c_void,
    fs::read_to_string,
    io, ptr,
    time::{Duration, Instant},
};

use smithay::reexports::rustix::mm::{MlockFlags, mlock_with};

use crate::{config::ANCHOR_EVERY, state::Euphony};

#[derive(Default)]
pub struct Anchor {
    dropped: Option<Instant>,
    refusals: u32,
}

impl Anchor {
    fn is_due(&self, every: Duration) -> bool {
        self.dropped.is_none_or(|last| last.elapsed() >= every)
    }
}

impl Euphony {
    pub fn anchor_memory(&mut self) {
        if !self.anchor.is_due(ANCHOR_EVERY) {
            return;
        }
        self.anchor.dropped = Some(Instant::now());
        match keep_in_memory() {
            Ok(()) => self.anchor.refusals = 0,
            Err(error) => {
                self.anchor.refusals += 1;
                if self.anchor.refusals == 2 {
                    eprintln!("some memory may still be swapped out: {error}");
                }
            }
        }
    }
}

fn keep_in_memory() -> io::Result<()> {
    let maps = read_to_string("/proc/self/maps")?;
    let mut result = Ok(());
    for (start, length) in maps.lines().filter_map(own_part) {
        let place = ptr::without_provenance_mut::<c_void>(start);
        if let Err(error) = unsafe { mlock_with(place, length, MlockFlags::ONFAULT) } {
            result = Err(error.into());
        }
    }
    result
}

fn own_part(line: &str) -> Option<(usize, usize)> {
    let mut words = line.split_whitespace();
    let (from, to) = words.next()?.split_once('-')?;
    let rights = words.next()?;
    let own = rights.starts_with('r') && rights.ends_with('p');
    let at = |text| usize::from_str_radix(text, 16).ok();
    let start = at(from)?;
    own.then_some((start, at(to)?.checked_sub(start)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_only_what_belongs_to_the_window_manager() {
        let part =
            |rights: &str, file: &str| own_part(&format!("1000-3000 {rights} 0 0:1 7 {file}"));
        assert_eq!(part("rw-p", "[heap]"), Some((0x1000, 0x2000)));
        assert_eq!(part("r-xp", "/usr/lib/libc.so.6"), Some((0x1000, 0x2000)));
        assert_eq!(part("rw-s", "/memfd:foot-wayland-shm-buffer-pool"), None);
        assert_eq!(part("rw-s", "/dev/nvidiactl"), None);
        assert_eq!(part("---p", ""), None);
        assert_eq!(own_part("nonsense"), None);
    }

    #[test]
    fn is_dropped_again_only_after_a_while() {
        let mut anchor = Anchor::default();
        assert!(anchor.is_due(Duration::from_secs(60)));
        anchor.dropped = Some(Instant::now());
        assert!(!anchor.is_due(Duration::from_secs(60)));
        assert!(anchor.is_due(Duration::ZERO));
    }

    #[test]
    fn the_system_allows_it() {
        let _ = keep_in_memory();
        let status = read_to_string("/proc/self/status").unwrap();
        let held = status.lines().find(|line| line.starts_with("VmLck:"));
        assert!(held.is_some_and(|line| !line.ends_with(" 0 kB")));
    }
}
