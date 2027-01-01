use std::{io, ops::RangeInclusive, path::Path, str::FromStr};

use crate::{
    clock,
    config::{
        FARTHEST_SCREEN, IDLE_MINUTES, POINTER_SPEEDS, REPEAT_DELAYS, REPEAT_RATES, SETTINGS_FILE,
        SHARES, WHEEL_SPEEDS,
    },
    lists,
    material::{Finish, Material, PLACES, Place},
    modes::Mode,
};

const NEVER: &str = "never";

pub type Layout = Vec<(String, (i32, i32))>;

#[derive(Debug, Clone, PartialEq)]
pub struct Choices {
    pub screens: Vec<Layout>,
    pub main_screen: Option<String>,
    pub without_horizon: Vec<String>,
    pub mode: Mode,
    pub battery_mode: Mode,
    pub screens_off: Option<u32>,
    pub lock_when_off: bool,
    pub sleep: Option<u32>,
    pub battery_sleep: Option<u32>,
    pub pointer_speed: f64,
    pub wheel_speed: f64,
    pub mouse_natural: bool,
    pub touchpad_natural: bool,
    pub tap_to_click: bool,
    pub repeat_delay: u32,
    pub repeat_rate: u32,
    pub twelve_hour: bool,
    pub finish: Finish,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            screens: Vec::new(),
            main_screen: None,
            without_horizon: Vec::new(),
            mode: Mode::Balanced,
            battery_mode: Mode::Balanced,
            screens_off: Some(10),
            lock_when_off: false,
            sleep: None,
            battery_sleep: Some(30),
            pointer_speed: -0.1,
            wheel_speed: 1.0,
            mouse_natural: false,
            touchpad_natural: false,
            tap_to_click: true,
            repeat_delay: 600,
            repeat_rate: 25,
            twelve_hour: false,
            finish: Finish::default(),
        }
    }
}

pub fn load() -> Choices {
    lists::locate(SETTINGS_FILE).map_or_else(Choices::default, |file| read(&file))
}

pub fn read(file: &Path) -> Choices {
    let lines = lists::read_from(file).unwrap_or_default();
    let (choices, problems) = Choices::parse(&lines);
    for problem in problems {
        eprintln!("the settings ignore {problem:?}");
    }
    choices
}

pub fn follow_clock() {
    clock::count_to_twelve(load().twelve_hour);
}

fn hours(value: &str) -> Option<bool> {
    match value {
        "12" => Some(true),
        "24" => Some(false),
        _ => None,
    }
}

fn switch(value: &str) -> Option<bool> {
    match value {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

fn wait(value: &str) -> Option<Option<u32>> {
    if value == NEVER {
        return Some(None);
    }
    within(value, &IDLE_MINUTES).map(Some)
}

fn within<T: FromStr + PartialOrd>(value: &str, limits: &RangeInclusive<T>) -> Option<T> {
    value.parse().ok().filter(|number| limits.contains(number))
}

fn layout(value: &str) -> Option<Layout> {
    let mut words = value.split_whitespace();
    let mut layout = Layout::new();
    while let Some(name) = words.next() {
        let (x, y) = words.next()?.split_once(',')?;
        let place = |at: &str| within(at, &(-FARTHEST_SCREEN..=FARTHEST_SCREEN));
        if layout.iter().any(|(other, _)| other == name) {
            return None;
        }
        layout.push((name.to_owned(), (place(x)?, place(y)?)));
    }
    (!layout.is_empty()).then_some(layout)
}

fn word(value: &str) -> Option<String> {
    let mut words = value.split_whitespace();
    let first = words.next()?;
    words.next().is_none().then(|| first.to_owned())
}

fn words(value: &str) -> Option<Vec<String>> {
    let words: Vec<String> = value.split_whitespace().map(String::from).collect();
    (!words.is_empty()).then_some(words)
}

fn is_for(layout: &Layout, screens: &[&str]) -> bool {
    layout.len() == screens.len() && layout.iter().all(|(name, _)| screens.contains(&&**name))
}

impl Choices {
    pub fn save(&self) -> io::Result<()> {
        let file = lists::locate(SETTINGS_FILE);
        self.save_to(&file.ok_or_else(|| io::Error::other("no config directory"))?)
    }

    pub fn save_to(&self, file: &Path) -> io::Result<()> {
        let strange = |line: &str| Self::default().apply(line).is_none();
        lists::renew(file, &self.lines(), strange)
    }

    pub fn mode_when(&self, plugged: bool) -> Mode {
        if plugged {
            self.mode
        } else {
            self.battery_mode
        }
    }

    pub fn sleep_when(&self, plugged: bool) -> Option<u32> {
        if plugged {
            self.sleep
        } else {
            self.battery_sleep
        }
    }

    pub fn remember_screens(&mut self, layout: Layout) {
        let names: Vec<&str> = layout.iter().map(|(name, _)| &**name).collect();
        self.screens.retain(|other| !is_for(other, &names));
        self.screens.push(layout);
    }

    pub fn forget_screens(&mut self, screens: &[&str]) {
        self.screens.retain(|layout| !is_for(layout, screens));
    }

    fn parse(lines: &[String]) -> (Self, Vec<&str>) {
        let mut choices = Self::default();
        let mut problems = Vec::new();
        for line in lines.iter().filter(|line| !line.starts_with('#')) {
            if choices.apply(line).is_none() {
                problems.push(line.as_str());
            }
        }
        (choices, problems)
    }

    fn apply(&mut self, line: &str) -> Option<()> {
        let (name, value) = line.split_once('=')?;
        let value = value.trim();
        match name.trim() {
            "screens" => self.remember_screens(layout(value)?),
            "main-screen" => self.main_screen = Some(word(value)?),
            "without-horizon" => self.without_horizon = words(value)?,
            "mode" => self.mode = Mode::named(value)?,
            "battery-mode" => self.battery_mode = Mode::named(value)?,
            "screens-off" => self.screens_off = wait(value)?,
            "lock-when-off" => self.lock_when_off = switch(value)?,
            "sleep" => self.sleep = wait(value)?,
            "battery-sleep" => self.battery_sleep = wait(value)?,
            "pointer-speed" => self.pointer_speed = within(value, &POINTER_SPEEDS)?,
            "wheel-speed" => self.wheel_speed = within(value, &WHEEL_SPEEDS)?,
            "mouse-natural" => self.mouse_natural = switch(value)?,
            "touchpad-natural" => self.touchpad_natural = switch(value)?,
            "tap-to-click" => self.tap_to_click = switch(value)?,
            "repeat-delay" => self.repeat_delay = within(value, &REPEAT_DELAYS)?,
            "repeat-rate" => self.repeat_rate = within(value, &REPEAT_RATES)?,
            "clock" => self.twelve_hour = hours(value)?,
            "material" => self.finish.material = Material::named(value)?,
            "glass-blur" => self.finish.blur = within(value, &SHARES)?,
            "glass-tint" => self.finish.tint = within(value, &SHARES)?,
            "see-through" => self.finish.see_through = switch(value)?,
            name => {
                let place = Place::named(name)?;
                self.finish.places[place as usize] = switch(value)?;
            }
        }
        Some(())
    }

    fn lines(&self) -> Vec<String> {
        let switch = |on: bool| if on { "yes" } else { "no" };
        let wait = |minutes: Option<u32>| {
            minutes.map_or_else(|| NEVER.to_owned(), |minutes| minutes.to_string())
        };
        let mut lines: Vec<String> = self
            .screens
            .iter()
            .map(|layout| {
                let places = layout
                    .iter()
                    .map(|(name, (x, y))| format!(" {name} {x},{y}"));
                format!("screens ={}", places.collect::<String>())
            })
            .collect();
        let main = self.main_screen.iter();
        lines.extend(main.map(|name| format!("main-screen = {name}")));
        if !self.without_horizon.is_empty() {
            let names = self.without_horizon.join(" ");
            lines.push(format!("without-horizon = {names}"));
        }
        lines.extend([
            format!("mode = {}", self.mode.name()),
            format!("battery-mode = {}", self.battery_mode.name()),
            format!("screens-off = {}", wait(self.screens_off)),
            format!("lock-when-off = {}", switch(self.lock_when_off)),
            format!("sleep = {}", wait(self.sleep)),
            format!("battery-sleep = {}", wait(self.battery_sleep)),
            format!("pointer-speed = {:?}", self.pointer_speed),
            format!("wheel-speed = {:?}", self.wheel_speed),
            format!("mouse-natural = {}", switch(self.mouse_natural)),
            format!("touchpad-natural = {}", switch(self.touchpad_natural)),
            format!("tap-to-click = {}", switch(self.tap_to_click)),
            format!("repeat-delay = {}", self.repeat_delay),
            format!("repeat-rate = {}", self.repeat_rate),
            format!("clock = {}", if self.twelve_hour { "12" } else { "24" }),
            format!("material = {}", self.finish.material.name()),
            format!("glass-blur = {}", self.finish.blur),
            format!("glass-tint = {}", self.finish.tint),
            format!("see-through = {}", switch(self.finish.see_through)),
        ]);
        lines.extend(PLACES.map(|place| {
            let on = self.finish.places[place as usize];
            format!("{} = {}", place.setting(), switch(on))
        }));
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> (Choices, usize) {
        let lines: Vec<String> = text.lines().map(String::from).collect();
        let (choices, problems) = Choices::parse(&lines);
        (choices, problems.len())
    }

    fn unusual() -> Choices {
        Choices {
            screens: vec![
                vec![("eDP-1".into(), (0, 0))],
                vec![("HDMI-A-1".into(), (0, 0)), ("eDP-1".into(), (-300, 1080))],
            ],
            main_screen: Some("HDMI-A-1".into()),
            without_horizon: vec!["eDP-1".into(), "DP-2".into()],
            mode: Mode::Maximum,
            battery_mode: Mode::Saver,
            screens_off: None,
            lock_when_off: true,
            sleep: Some(120),
            battery_sleep: None,
            pointer_speed: 0.35,
            wheel_speed: 2.25,
            mouse_natural: true,
            touchpad_natural: true,
            tap_to_click: false,
            repeat_delay: 250,
            repeat_rate: 40,
            twelve_hour: true,
            finish: Finish {
                material: Material::Liquid,
                blur: 5,
                tint: 85,
                see_through: false,
                places: [true, false, false],
            },
        }
    }

    #[test]
    fn everything_survives_a_round_trip() {
        for choices in [Choices::default(), unusual()] {
            let lines = choices.lines();
            assert_eq!(Choices::parse(&lines), (choices, Vec::new()));
        }
    }

    #[test]
    fn saving_keeps_the_settings_of_another_version() {
        let name = format!("euphony-settings-{}", std::process::id());
        let file = std::env::temp_dir().join(name);
        let old = "# mine\nmain-screen = DP-9\nsleep = soon\nfrom-later = 7\n";
        std::fs::write(&file, old).unwrap();
        unusual().save_to(&file).unwrap();
        let lines = lists::read_from(&file).unwrap();
        let expected = [
            unusual().lines(),
            vec!["# mine".into(), "from-later = 7".into()],
        ];
        assert_eq!(lines, expected.concat());
        assert_eq!(read(&file), unusual());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_line_changes_only_what_it_names() {
        let (choices, problems) = parse("# mine\nscreens-off=30\n tap-to-click = no");
        let expected = Choices {
            screens_off: Some(30),
            tap_to_click: false,
            ..Choices::default()
        };
        assert_eq!((choices, problems), (expected, 0));
    }

    #[test]
    fn mistakes_keep_the_usual_value() {
        let mistakes = [
            "mode = fast",
            "battery-mode =",
            "screens-off = 0",
            "screens-off = soon",
            "sleep = 9999",
            "battery-sleep = Never",
            "lock-when-off = maybe",
            "pointer-speed = 7",
            "pointer-speed = NaN",
            "wheel-speed = -1",
            "wheel-speed = inf",
            "mouse-natural",
            "touchpad-natural =",
            "tap-to-click = 1",
            "repeat-delay = 99999999999",
            "repeat-rate = 0",
            "clock = 13",
            "material = glass",
            "glass-blur = 101",
            "glass-tint = -1",
            "see-through =",
            "glass-lock = maybe",
            "without-horizon =",
            "screens =",
            "main-screen =",
            "main-screen = HDMI-A-1 eDP-1",
            "screens = HDMI-A-1",
            "screens = HDMI-A-1 0",
            "screens = HDMI-A-1 0,0 HDMI-A-1 1920,0",
            "screens = HDMI-A-1 0,2147483647",
            "colour = blue",
            "\u{0}\u{1}",
        ];
        let (choices, problems) = parse(&mistakes.join("\n"));
        assert_eq!((choices, problems), (Choices::default(), mistakes.len()));
        let (choices, problems) = parse("repeat-rate = 0\nrepeat-delay = 300");
        assert_eq!((choices.repeat_delay, problems), (300, 1));
    }

    #[test]
    fn the_charger_decides_which_choice_counts() {
        let choices = unusual();
        assert_eq!(choices.mode_when(true), Mode::Maximum);
        assert_eq!(choices.mode_when(false), Mode::Saver);
        assert_eq!(choices.sleep_when(true), Some(120));
        assert_eq!(choices.sleep_when(false), None);
    }

    #[test]
    fn each_set_of_screens_keeps_one_layout() {
        let mut choices = unusual();
        let turned = vec![("eDP-1".into(), (0, 0)), ("HDMI-A-1".into(), (1920, 0))];
        choices.remember_screens(turned.clone());
        assert_eq!(choices.screens.len(), 2);
        assert!(choices.screens.contains(&turned));
        choices.forget_screens(&["HDMI-A-1", "eDP-1"]);
        assert_eq!(choices.screens, [[("eDP-1".to_owned(), (0, 0))]]);
    }
}
