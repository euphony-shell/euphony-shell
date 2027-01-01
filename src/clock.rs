use std::{
    ffi::{c_char, c_int, c_long},
    fs::File,
    io::{self, Read},
    os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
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

const DAY: i64 = 86_400;
const MINUTE: i64 = 60;
const WALL_CLOCK: c_int = 0;
const NEVER_WAITS: c_int = 0o4000;
const CLOSED_ON_EXEC: c_int = 0o2000000;
const AT_A_TIME: c_int = 1;
const TOLD_WHEN_SET: c_int = 2;

static TWELVE_HOUR: AtomicBool = AtomicBool::new(false);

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

#[repr(C)]
#[derive(Default)]
struct Alarm {
    every: [i64; 2],
    at: [i64; 2],
}

unsafe extern "C" {
    fn tzset();
    fn localtime_r(time: *const i64, result: *mut Tm) -> *mut Tm;
    fn timerfd_create(clock: c_int, flags: c_int) -> c_int;
    fn timerfd_settime(timer: c_int, flags: c_int, new: *const Alarm, old: *mut Alarm) -> c_int;
}

pub struct EachMinute(File);

impl EachMinute {
    pub fn begin() -> io::Result<Self> {
        let timer = unsafe { timerfd_create(WALL_CLOCK, NEVER_WAITS | CLOSED_ON_EXEC) };
        if timer < 0 {
            return Err(io::Error::last_os_error());
        }
        let minutes = Self(unsafe { File::from_raw_fd(timer) });
        minutes.wait_for_the_next()?;
        Ok(minutes)
    }

    pub fn passed(&self) -> io::Result<()> {
        let _ = (&self.0).read(&mut [0; 8]);
        self.wait_for_the_next()
    }

    fn wait_for_the_next(&self) -> io::Result<()> {
        let now = now().unwrap_or_default();
        self.wait_until(now - now % MINUTE + MINUTE)
    }

    fn wait_until(&self, seconds: i64) -> io::Result<()> {
        let alarm = Alarm {
            at: [seconds, 0],
            ..Alarm::default()
        };
        let flags = AT_A_TIME | TOLD_WHEN_SET;
        let timer = self.0.as_raw_fd();
        match unsafe { timerfd_settime(timer, flags, &alarm, std::ptr::null_mut()) } {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

impl AsFd for EachMinute {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

pub fn count_to_twelve(twelve: bool) {
    TWELVE_HOUR.store(twelve, Relaxed);
}

fn now() -> Option<i64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_secs() as i64)
}

fn read(seconds: i64) -> Option<Tm> {
    let mut tm = std::mem::MaybeUninit::<Tm>::zeroed();
    unsafe {
        if localtime_r(&seconds, tm.as_mut_ptr()).is_null() {
            return None;
        }
        Some(tm.assume_init())
    }
}

pub fn elapsed_label(time: Duration) -> String {
    let (hours, rest) = (time.as_secs() / 3600, time.as_secs() % 3600);
    let (minutes, seconds) = (rest / 60, rest % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn stamp() -> Option<String> {
    let tm = read(now()?)?;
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
        unsafe { tzset() };
        Self::at(now()?)
    }

    fn at(seconds: i64) -> Option<Self> {
        let tm = read(seconds)?;
        Some(Self {
            year: tm.year + 1900,
            month: tm.mon as u32,
            day: tm.mday as u32,
            weekday: (tm.wday as u32 + 6) % 7,
            hour: tm.hour as u32,
            minute: tm.min as u32,
        })
    }

    fn date(&self) -> (i32, u32, u32) {
        (self.year, self.month, self.day)
    }

    pub fn time_label(&self) -> String {
        let (time, half) = self.time_parts();
        match half {
            "" => time,
            _ => format!("{time} {half}"),
        }
    }

    pub fn time_parts(&self) -> (String, &'static str) {
        self.told(TWELVE_HOUR.load(Relaxed))
    }

    fn told(&self, twelve: bool) -> (String, &'static str) {
        if !twelve {
            return (format!("{:02}:{:02}", self.hour, self.minute), "");
        }
        let half = if self.hour < 12 { "AM" } else { "PM" };
        let hour = (self.hour + 11) % 12 + 1;
        (format!("{hour}:{:02}", self.minute), half)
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

pub fn when(seconds: i64) -> Option<String> {
    let then = LocalTime::at(seconds)?;
    let is_days_ago = |days: i64| {
        let day = now().and_then(|now| LocalTime::at(now - days * DAY));
        day.is_some_and(|day| day.date() == then.date())
    };
    let day = if is_days_ago(0) {
        "Today".into()
    } else if is_days_ago(1) {
        "Yesterday".into()
    } else {
        format!("{} {} {}", then.day, &then.month_name()[..3], then.year)
    };
    Some(format!("{day}, {}", then.time_label()))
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
    fn twelve_hours_know_noon_and_midnight() {
        let told = |hour| {
            let time = LocalTime {
                hour,
                ..date(2026, 11, 27, 6)
            };
            let (time, half) = time.told(true);
            format!("{} {half}", time.split(':').next().unwrap())
        };
        assert_eq!([0, 1, 11].map(told), ["12 AM", "1 AM", "11 AM"]);
        assert_eq!([12, 13, 23].map(told), ["12 PM", "1 PM", "11 PM"]);
        let time = date(2026, 11, 27, 6);
        assert_eq!(time.told(false).1, "");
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
    fn close_days_have_names() {
        let now = now().unwrap();
        let day = |seconds| when(seconds).unwrap().split(',').next().unwrap().to_owned();
        assert_eq!([day(now), day(now - DAY)], ["Today", "Yesterday"]);
        assert!(when(1_000_036_800).unwrap().contains(" Sep 2001, "));
    }

    #[test]
    fn time_is_zero_padded() {
        assert_eq!(date(2026, 11, 23, 2).time_label(), "09:05");
    }

    #[test]
    fn a_minute_that_passed_during_sleep_is_told_at_once() {
        let minutes = EachMinute::begin().unwrap();
        let told = || (&minutes.0).read(&mut [0; 8]).is_ok();
        assert!(!told());
        minutes.wait_until(now().unwrap() - 5).unwrap();
        assert!(told());
        minutes.wait_until(now().unwrap() - 5).unwrap();
        minutes.passed().unwrap();
        assert!(!told());
    }
}
