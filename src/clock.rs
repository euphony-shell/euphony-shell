use std::{
    ffi::{c_char, c_int, c_long},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

#[repr(C)]
struct Tm {
    sec: c_int,
    min: c_int,
    hour: c_int,
    mday: c_int,
    mon: c_int,
    year: c_int,
    wday: c_int,
    yday: c_int,
    isdst: c_int,
    gmtoff: c_long,
    zone: *const c_char,
}

unsafe extern "C" {
    fn localtime_r(time: *const i64, result: *mut Tm) -> *mut Tm;
}

fn read() -> Option<Tm> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let mut tm = std::mem::MaybeUninit::<Tm>::zeroed();
    unsafe {
        if localtime_r(&seconds, tm.as_mut_ptr()).is_null() {
            return None;
        }
        Some(tm.assume_init())
    }
}

pub fn stamp() -> Option<String> {
    let tm = read()?;
    Some(format!(
        "{}-{:02}-{:02}_{:02}-{:02}-{:02}",
        tm.year + 1900,
        tm.mon + 1,
        tm.mday,
        tm.hour,
        tm.min,
        tm.sec
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
}

impl LocalTime {
    pub fn now() -> Option<Self> {
        let tm = read()?;
        Some(Self {
            year: tm.year + 1900,
            month: tm.mon as u32,
            day: tm.mday as u32,
            weekday: (tm.wday as u32 + 6) % 7,
            hour: tm.hour as u32,
            minute: tm.min as u32,
        })
    }

    pub fn time_label(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    pub fn weekday_name(&self) -> &'static str {
        WEEKDAYS[self.weekday as usize]
    }

    pub fn month_name(&self) -> &'static str {
        MONTHS[self.month as usize]
    }

    pub fn first_weekday(&self) -> u32 {
        (self.weekday + 35 - (self.day - 1)) % 7
    }

    pub fn days_in_month(&self) -> u32 {
        match self.month {
            1 if self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0) => 29,
            1 => 28,
            3 | 5 | 8 | 10 => 30,
            _ => 31,
        }
    }
}

pub fn until_next_minute() -> Duration {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let into_minute = Duration::new(elapsed.as_secs() % 60, elapsed.subsec_nanos());
    Duration::from_secs(60) - into_minute
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32, weekday: u32) -> LocalTime {
        LocalTime {
            year,
            month,
            day,
            weekday,
            hour: 9,
            minute: 5,
        }
    }

    #[test]
    fn december_2026_starts_on_tuesday() {
        let today = date(2026, 11, 23, 2);
        assert_eq!(today.first_weekday(), 1);
        assert_eq!(today.days_in_month(), 31);
        assert_eq!(today.weekday_name(), "Wednesday");
    }

    #[test]
    fn first_weekday_holds_for_the_last_day() {
        assert_eq!(date(2026, 11, 31, 3).first_weekday(), 1);
    }

    #[test]
    fn february_handles_leap_years() {
        assert_eq!(date(2024, 1, 1, 3).days_in_month(), 29);
        assert_eq!(date(2026, 1, 1, 6).days_in_month(), 28);
        assert_eq!(date(2100, 1, 1, 0).days_in_month(), 28);
        assert_eq!(date(2000, 1, 1, 1).days_in_month(), 29);
    }

    #[test]
    fn time_is_zero_padded() {
        assert_eq!(date(2026, 11, 23, 2).time_label(), "09:05");
    }

    #[test]
    fn next_minute_is_within_a_minute() {
        let wait = until_next_minute();
        assert!(wait > Duration::ZERO && wait <= Duration::from_secs(60));
    }
}
