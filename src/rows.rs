use crate::{
    config::{POINTER_SPEEDS, REPEAT_DELAYS, REPEAT_RATES, WHEEL_SPEEDS},
    form::Kind,
    modes::{MODES, Mode},
    settings::Choices,
};

pub const MODE_NAMES: [&str; 3] = ["Saver", "Balanced", "Maximum"];

const SCREEN_WAITS: [u32; 5] = [2, 5, 10, 20, 30];
const SCREEN_NAMES: [&str; 6] = ["2 min", "5 min", "10 min", "20 min", "30 min", "Never"];
const SLEEP_WAITS: [u32; 4] = [15, 30, 60, 120];
const SLEEP_NAMES: [&str; 5] = ["15 min", "30 min", "1 hour", "2 hours", "Never"];

const CLOCK_NAMES: [&str; 2] = ["24-hour", "12-hour"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Mode,
    BatteryMode,
    ScreensOff,
    LockWhenOff,
    Sleep,
    BatterySleep,
    PointerSpeed,
    WheelSpeed,
    MouseNatural,
    TouchpadNatural,
    TapToClick,
    RepeatDelay,
    RepeatRate,
    Clock,
}

pub const ROWS: [Row; 14] = [
    Row::Mode,
    Row::BatteryMode,
    Row::ScreensOff,
    Row::LockWhenOff,
    Row::Sleep,
    Row::BatterySleep,
    Row::PointerSpeed,
    Row::WheelSpeed,
    Row::MouseNatural,
    Row::TouchpadNatural,
    Row::TapToClick,
    Row::RepeatDelay,
    Row::RepeatRate,
    Row::Clock,
];

struct Scale {
    least: f64,
    most: f64,
    step: f64,
}

impl Scale {
    fn share(&self, value: f64) -> f32 {
        ((value - self.least) / (self.most - self.least)) as f32
    }

    fn value(&self, share: f32) -> f64 {
        let length = self.most - self.least;
        let steps = (f64::from(share.clamp(0.0, 1.0)) * length / self.step).round();
        ((self.least + steps * self.step) * 100.0).round() / 100.0
    }
}

fn place(waits: &[u32], minutes: Option<u32>) -> f32 {
    let Some(minutes) = minutes else {
        return waits.len() as f32;
    };
    let index = waits.iter().position(|wait| *wait == minutes);
    index.map_or(-1.0, |index| index as f32)
}

fn wait(minutes: Option<u32>) -> String {
    let (count, unit) = match minutes {
        None => return "Never".into(),
        Some(minutes) if minutes % 60 == 0 => (minutes / 60, "hour"),
        Some(minutes) => (minutes, "minute"),
    };
    let more = if count == 1 { "" } else { "s" };
    format!("After {count} {unit}{more}")
}

impl Row {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mode => "Mode",
            Self::BatteryMode => "Mode on battery",
            Self::ScreensOff => "Turn the screens off",
            Self::LockWhenOff => "Lock when the screens turn off",
            Self::Sleep => "Sleep",
            Self::BatterySleep => "Sleep on battery",
            Self::PointerSpeed => "Pointer speed",
            Self::WheelSpeed => "Wheel speed",
            Self::MouseNatural | Self::TouchpadNatural => "Natural scrolling",
            Self::TapToClick => "Tap to click",
            Self::RepeatDelay => "Repeat delay",
            Self::RepeatRate => "Repeat speed",
            Self::Clock => "Clock",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Mode => "Saver is slower and cooler. Maximum saves no power and is always ready.",
            Self::ScreensOff => "Any key or the mouse brings them back. A playing video waits.",
            Self::LockWhenOff => "Coming back then needs your password.",
            Self::Sleep => "Sound that is playing keeps the computer awake.",
            Self::MouseNatural => "The page moves the same way as the wheel.",
            Self::TouchpadNatural => "The page moves the same way as your fingers.",
            Self::RepeatDelay => "How long to hold a key first.",
            Self::Clock => "How the time is told everywhere in Euphony.",
            _ => "",
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Self::Mode | Self::BatteryMode => Kind::Choice(&MODE_NAMES),
            Self::ScreensOff => Kind::Choice(&SCREEN_NAMES),
            Self::Clock => Kind::Choice(&CLOCK_NAMES),
            Self::Sleep | Self::BatterySleep => Kind::Choice(&SLEEP_NAMES),
            Self::LockWhenOff | Self::MouseNatural | Self::TouchpadNatural | Self::TapToClick => {
                Kind::Switch
            }
            _ => Kind::Slider { step: self.step() },
        }
    }

    fn scale(self) -> Scale {
        let scale = |least: f64, most: f64, step| Scale { least, most, step };
        match self {
            Self::PointerSpeed => scale(*POINTER_SPEEDS.start(), *POINTER_SPEEDS.end(), 0.05),
            Self::WheelSpeed => scale(*WHEEL_SPEEDS.start(), *WHEEL_SPEEDS.end(), 0.25),
            Self::RepeatDelay => scale(
                (*REPEAT_DELAYS.start()).into(),
                (*REPEAT_DELAYS.end()).into(),
                50.0,
            ),
            _ => scale(
                (*REPEAT_RATES.start()).into(),
                (*REPEAT_RATES.end()).into(),
                1.0,
            ),
        }
    }

    fn step(self) -> f32 {
        let scale = self.scale();
        (scale.step / (scale.most - scale.least)) as f32
    }

    pub fn read(self, choices: &Choices) -> f32 {
        let share = |value: f64| self.scale().share(value);
        match self {
            Self::Mode => f32::from(choices.mode as u8),
            Self::BatteryMode => f32::from(choices.battery_mode as u8),
            Self::ScreensOff => place(&SCREEN_WAITS, choices.screens_off),
            Self::LockWhenOff => f32::from(choices.lock_when_off),
            Self::Sleep => place(&SLEEP_WAITS, choices.sleep),
            Self::BatterySleep => place(&SLEEP_WAITS, choices.battery_sleep),
            Self::MouseNatural => f32::from(choices.mouse_natural),
            Self::TouchpadNatural => f32::from(choices.touchpad_natural),
            Self::TapToClick => f32::from(choices.tap_to_click),
            Self::Clock => f32::from(choices.twelve_hour),
            Self::PointerSpeed => share(choices.pointer_speed),
            Self::WheelSpeed => share(choices.wheel_speed),
            Self::RepeatDelay => share(choices.repeat_delay.into()),
            Self::RepeatRate => share(choices.repeat_rate.into()),
        }
    }

    pub fn write(self, choices: &mut Choices, value: f32) {
        let on = value > 0.5;
        let index = value as usize;
        let number = self.scale().value(value);
        match self {
            Self::Mode => choices.mode = MODES[index],
            Self::BatteryMode => choices.battery_mode = MODES[index],
            Self::ScreensOff => choices.screens_off = SCREEN_WAITS.get(index).copied(),
            Self::LockWhenOff => choices.lock_when_off = on,
            Self::Sleep => choices.sleep = SLEEP_WAITS.get(index).copied(),
            Self::BatterySleep => choices.battery_sleep = SLEEP_WAITS.get(index).copied(),
            Self::MouseNatural => choices.mouse_natural = on,
            Self::TouchpadNatural => choices.touchpad_natural = on,
            Self::TapToClick => choices.tap_to_click = on,
            Self::Clock => choices.twelve_hour = on,
            Self::PointerSpeed => choices.pointer_speed = number,
            Self::WheelSpeed => choices.wheel_speed = number,
            Self::RepeatDelay => choices.repeat_delay = number as u32,
            Self::RepeatRate => choices.repeat_rate = number as u32,
        }
    }

    pub fn words(self, choices: &Choices) -> String {
        let mode = |mode: Mode| match mode {
            Mode::Saver => "Slow and cool".into(),
            Mode::Balanced => "Fast when needed".into(),
            Mode::Maximum => "Always ready".into(),
        };
        match self {
            Self::Mode => mode(choices.mode),
            Self::BatteryMode => mode(choices.battery_mode),
            Self::ScreensOff => wait(choices.screens_off),
            Self::Sleep => wait(choices.sleep),
            Self::BatterySleep => wait(choices.battery_sleep),
            Self::PointerSpeed => format!("{:+.2}", choices.pointer_speed),
            Self::WheelSpeed => format!("{}x", choices.wheel_speed),
            Self::RepeatDelay => format!("{} ms", choices.repeat_delay),
            Self::RepeatRate => format!("{} per second", choices.repeat_rate),
            Self::Clock if choices.twelve_hour => "6:30 PM".into(),
            Self::Clock => "18:30".into(),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_shows_what_it_wrote() {
        for row in ROWS {
            let places: Vec<f32> = match row.kind() {
                Kind::Switch => vec![0.0, 1.0],
                Kind::Choice(options) => (0..options.len()).map(|index| index as f32).collect(),
                _ => (0..=40).map(|place| place as f32 / 40.0).collect(),
            };
            let mut choices = Choices::default();
            for place in places {
                row.write(&mut choices, place);
                let shown = row.read(&choices);
                assert!(
                    (shown - place).abs() <= row.step(),
                    "{row:?} {place} {shown}"
                );
                let before = choices.clone();
                row.write(&mut choices, shown);
                assert_eq!(choices, before);
            }
        }
    }

    #[test]
    fn a_row_only_changes_its_own_setting() {
        for row in ROWS {
            let mut choices = Choices::default();
            row.write(&mut choices, 0.0);
            let others = ROWS.into_iter().filter(|other| *other != row);
            for other in others {
                assert_eq!(other.read(&choices), other.read(&Choices::default()));
            }
        }
    }

    #[test]
    fn a_time_from_the_file_is_still_told() {
        let choices = Choices {
            screens_off: Some(7),
            ..Choices::default()
        };
        assert_eq!(Row::ScreensOff.read(&choices), -1.0);
        assert_eq!(Row::ScreensOff.words(&choices), "After 7 minutes");
        assert_eq!(wait(Some(1)), "After 1 minute");
        assert_eq!(wait(Some(60)), "After 1 hour");
        assert_eq!(wait(Some(120)), "After 2 hours");
        assert_eq!(wait(None), "Never");
    }

    #[test]
    fn names_stand_in_the_order_of_what_they_mean() {
        for (index, mode) in MODES.into_iter().enumerate() {
            assert_eq!(mode as usize, index);
            assert_eq!(MODE_NAMES[index].to_lowercase(), mode.name());
        }
    }
}
