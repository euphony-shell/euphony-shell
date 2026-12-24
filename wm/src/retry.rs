use std::time::Duration;

use crate::config::{RESET_AFTER, RETRY_FIRST, RETRY_LIMIT};

#[derive(Debug, Default)]
pub struct Retry {
    failures: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Again { after: Duration, reset: bool },
    GiveUp,
}

impl Retry {
    pub fn succeeded(&mut self) {
        self.failures = 0;
    }

    pub fn failed(&mut self) -> Verdict {
        self.failures += 1;
        if self.failures >= RETRY_LIMIT {
            return Verdict::GiveUp;
        }
        Verdict::Again {
            after: RETRY_FIRST * 2u32.pow(self.failures - 1),
            reset: self.failures >= RESET_AFTER,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_longer_after_every_failure_and_then_gives_up() {
        let mut retry = Retry::default();
        let mut last = Duration::ZERO;
        for _ in 1..RETRY_LIMIT {
            let Verdict::Again { after, .. } = retry.failed() else {
                panic!("gave up too early");
            };
            assert!(after > last);
            last = after;
        }
        assert_eq!(retry.failed(), Verdict::GiveUp);
    }

    #[test]
    fn a_success_forgets_earlier_failures() {
        let mut retry = Retry::default();
        for _ in 1..RETRY_LIMIT {
            retry.failed();
        }
        retry.succeeded();
        assert_eq!(
            retry.failed(),
            Verdict::Again {
                after: RETRY_FIRST,
                reset: false
            }
        );
    }
}
