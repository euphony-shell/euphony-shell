use smithay::reexports::calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};

use crate::config::{LOST_CHECK, LOST_CHECKS};

pub fn make_sure<S: 'static>(
    handle: &LoopHandle<'static, S>,
    is_lost: impl Fn(&mut S) -> bool + 'static,
    act: impl Fn(&mut S) + 'static,
) {
    let mut left = LOST_CHECKS;
    let planned = handle.insert_source(Timer::from_duration(LOST_CHECK), move |_, _, state| {
        if !is_lost(state) {
            return TimeoutAction::Drop;
        }
        left -= 1;
        if left > 0 {
            return TimeoutAction::ToDuration(LOST_CHECK);
        }
        act(state);
        TimeoutAction::Drop
    });
    if let Err(error) = planned {
        eprintln!("cannot set a timer: {error}");
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use smithay::reexports::calloop::{EventLoop, ping::make_ping};

    use super::*;

    #[derive(Default)]
    struct Screen {
        is_shown: bool,
        resets: u32,
    }

    fn run(news_waits: bool) -> Screen {
        let mut events: EventLoop<'static, Screen> = EventLoop::try_new().unwrap();
        let handle = events.handle();
        make_sure(
            &handle,
            |screen| !screen.is_shown,
            |screen| screen.resets += 1,
        );
        let (ping, news) = make_ping().unwrap();
        handle
            .insert_source(news, |(), _, screen| screen.is_shown = true)
            .unwrap();
        if news_waits {
            ping.ping();
        }
        std::thread::sleep(LOST_CHECK * (LOST_CHECKS + 2));
        let mut screen = Screen::default();
        let begun = Instant::now();
        while begun.elapsed() < LOST_CHECK * (LOST_CHECKS + 2) {
            events.dispatch(Some(LOST_CHECK), &mut screen).unwrap();
        }
        screen
    }

    #[test]
    fn a_frame_that_was_only_unread_never_resets_the_card() {
        assert_eq!(run(true).resets, 0);
    }

    #[test]
    fn a_frame_that_is_really_lost_resets_the_card_once() {
        assert_eq!(run(false).resets, 1);
    }
}
