use std::{io, ops::RangeInclusive, path::Path, sync::RwLock};

use crate::{
    config::{
        BUTTON_ASLEEP, BUTTON_SHADES, CORNERS, FRONT_DARK, FRONT_LIGHT, LEAST_CONTRAST, OPACITIES,
        Rgba, THEME_FILE,
    },
    lists,
    material::{self, Glass, PLAIN, Place},
    settings,
};

pub type Rgb = [u8; 3];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub panel: Rgba,
    pub raised: Rgba,
    pub space: Rgba,
    pub title_active: Rgba,
    pub title_idle: Rgba,
    pub backdrop: Rgba,
    pub plate: Rgba,
    pub card: Rgba,
    pub line: Rgba,
    pub corners: f32,
    pub glass: Glass,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choices {
    pub accent: Rgb,
    pub base: Rgb,
    pub text: Rgb,
    pub opacity: u8,
    pub corners: u8,
}

pub const DEFAULT: Choices = Choices {
    accent: [214, 160, 235],
    base: [12, 12, 16],
    text: [245, 245, 250],
    opacity: 84,
    corners: 12,
};
pub const READY: [(&str, [Rgb; 3]); 9] = [
    ("Euphony", [DEFAULT.accent, DEFAULT.base, DEFAULT.text]),
    ("Nocturne", [[143, 176, 255], [10, 14, 26], [238, 242, 255]]),
    ("Aurora", [[127, 227, 189], [10, 18, 17], [236, 250, 245]]),
    ("Ember", [[255, 171, 115], [21, 16, 12], [255, 244, 236]]),
    ("Serenade", [[255, 159, 189], [21, 13, 18], [255, 241, 245]]),
    ("Lagoon", [[114, 215, 234], [8, 19, 26], [235, 248, 252]]),
    ("Eclipse", [[232, 232, 238], [0, 0, 0], [255, 255, 255]]),
    ("Daybreak", [[122, 79, 208], [244, 241, 248], [34, 26, 46]]),
    ("Paper", [[168, 76, 40], [247, 241, 231], [42, 33, 27]]),
];
const MUTED_ON_GLASS: f32 = 0.45;
const SOLID: u8 = 255;

static CURRENT: RwLock<Option<Theme>> = RwLock::new(None);

pub fn theme() -> Theme {
    let current = CURRENT.read().map_or(None, |current| *current);
    current.unwrap_or_else(|| DEFAULT.theme())
}

pub fn set(theme: Theme) {
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(theme);
    }
}

pub fn load() -> Theme {
    load_for(material::here())
}

pub fn load_for(place: Option<Place>) -> Theme {
    let file = lists::locate(THEME_FILE);
    let choices = file.and_then(|file| Choices::read(&file));
    let theme = choices.unwrap_or(DEFAULT).theme();
    match place {
        Some(place) => theme.behind(Glass::chosen(&settings::load().finish, place)),
        None => theme,
    }
}

pub fn blend(from: Theme, to: Theme, share: f32) -> Theme {
    let share = share.clamp(0.0, 1.0);
    let color = |pick: fn(&Theme) -> Rgba| shade(pick(&from), pick(&to), share);
    Theme {
        accent: color(|theme| theme.accent),
        on_accent: color(|theme| theme.on_accent),
        text: color(|theme| theme.text),
        muted: color(|theme| theme.muted),
        panel: color(|theme| theme.panel),
        raised: color(|theme| theme.raised),
        space: color(|theme| theme.space),
        title_active: color(|theme| theme.title_active),
        title_idle: color(|theme| theme.title_idle),
        backdrop: color(|theme| theme.backdrop),
        plate: color(|theme| theme.plate),
        card: color(|theme| theme.card),
        line: color(|theme| theme.line),
        corners: from.corners + (to.corners - from.corners) * share,
        glass: from.glass.blend(to.glass, share),
    }
}

pub fn shade<const N: usize>(from: [u8; N], to: [u8; N], share: f32) -> [u8; N] {
    std::array::from_fn(|index| {
        let (from, to) = (f32::from(from[index]), f32::from(to[index]));
        (from + (to - from) * share).round().clamp(0.0, 255.0) as u8
    })
}

pub fn ground(awake: f32) -> Rgba {
    let theme = theme();
    shade(theme.title_idle, theme.title_active, awake.clamp(0.0, 1.0))
}

pub fn light([r, g, b, _]: Rgba) -> [f32; 3] {
    [r, g, b].map(|channel| f32::from(channel) / 255.0)
}

pub fn ink_on(color: Rgba) -> Rgba {
    let [r, g, b, _] = color.map(f32::from);
    let bright = 0.299 * r + 0.587 * g + 0.114 * b > 120.0;
    let ink = if bright { [0, 0, 0, SOLID] } else { [SOLID; 4] };
    shade(color, ink, 0.88)
}

pub fn linear(channel: u8) -> f32 {
    let share = f32::from(channel) / 255.0;
    if share <= 0.040_45 {
        share / 12.92
    } else {
        ((share + 0.055) / 1.055).powf(2.4)
    }
}

fn brightness(color: Rgb) -> f32 {
    let [r, g, b] = color.map(linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn contrast(one: Rgb, other: Rgb) -> f32 {
    let (one, other) = (brightness(one), brightness(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

pub fn readable(text: Rgb, base: Rgb, least: f32) -> Rgb {
    let (dark, bright) = ([0; 3], [SOLID; 3]);
    let end = if contrast(bright, base) > contrast(dark, base) {
        bright
    } else {
        dark
    };
    (0_u8..=20)
        .map(|step| shade(text, end, f32::from(step) / 20.0))
        .find(|color| contrast(*color, base) >= least)
        .unwrap_or(end)
}

pub fn code([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl Theme {
    pub fn behind(self, glass: Glass) -> Self {
        if glass.is_plain() {
            return Self { glass, ..self };
        }
        let [r, g, b, _] = self.panel;
        let panel = [r, g, b, (glass.veil * 255.0).round() as u8];
        Self {
            panel,
            muted: shade(self.muted, self.text, MUTED_ON_GLASS),
            glass,
            ..self
        }
    }

    pub fn buttons(&self, awake: f32) -> [Rgba; 3] {
        let asleep = shade(self.muted, self.title_active, BUTTON_ASLEEP);
        BUTTON_SHADES.map(|depth| {
            let color = shade(self.accent, self.title_active, depth);
            shade(asleep, color, awake.clamp(0.0, 1.0))
        })
    }
}

pub fn color(value: &str) -> Option<Rgb> {
    let digits = value.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = number.to_be_bytes();
    Some([r, g, b])
}

fn within(value: &str, limits: &RangeInclusive<u8>) -> Option<u8> {
    value.parse().ok().filter(|number| limits.contains(number))
}

impl Choices {
    pub fn colors(self) -> [Rgb; 3] {
        [self.accent, self.base, self.text]
    }

    pub fn painted(self, [accent, base, text]: [Rgb; 3]) -> Self {
        Self {
            accent,
            base,
            text,
            ..self
        }
    }

    pub fn read(file: &Path) -> Option<Self> {
        let lines = lists::read_from(file)?;
        let (choices, problems) = Self::parse(&lines);
        for problem in problems {
            eprintln!("{} ignores {problem:?}", file.display());
        }
        Some(choices)
    }

    pub fn save(self, file: &Path) -> io::Result<()> {
        lists::renew(
            file,
            &[
                format!("accent = {}", code(self.accent)),
                format!("base = {}", code(self.base)),
                format!("text = {}", code(self.text)),
                format!("opacity = {}", self.opacity),
                format!("corners = {}", self.corners),
            ],
            |_| true,
        )
    }

    fn parse(lines: &[String]) -> (Self, Vec<&str>) {
        let mut choices = DEFAULT;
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
            "accent" => self.accent = color(value)?,
            "base" => self.base = color(value)?,
            "text" => self.text = color(value)?,
            "opacity" => self.opacity = within(value, &OPACITIES)?,
            "corners" => self.corners = within(value, &CORNERS)?,
            _ => return None,
        }
        Some(())
    }

    pub fn theme(self) -> Theme {
        let text = readable(self.text, self.base, LEAST_CONTRAST);
        let solid = |[r, g, b]: Rgb| [r, g, b, SOLID];
        let lifted = |share: f32| solid(shade(self.base, text, share));
        let ground = lifted(0.05);
        let light = |[r, g, b]: Rgb| [r, g, b].map(u32::from).iter().sum::<u32>();
        let (toward, front) = if light(text) > light(self.base) {
            (solid(text), FRONT_DARK)
        } else {
            ([SOLID; 4], FRONT_LIGHT)
        };
        let [plate, card] = front.map(|share| shade(ground, toward, share));
        let glass = (f32::from(self.opacity) * 2.55).round() as u8;
        let faded = |[r, g, b]: Rgb| [r, g, b, glass];
        Theme {
            accent: solid(self.accent),
            on_accent: ink_on(solid(self.accent)),
            text: solid(text),
            muted: solid(shade(text, self.base, 0.34)),
            panel: faded(self.base),
            raised: {
                let [r, g, b, _] = lifted(0.06);
                [r, g, b, 245]
            },
            space: faded(shade(self.base, [0; 3], 0.25)),
            title_active: ground,
            title_idle: lifted(0.025),
            backdrop: lifted(0.01),
            plate,
            card,
            line: solid(shade(text, self.accent, 0.3)),
            corners: f32::from(self.corners),
            glass: PLAIN,
        }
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

    #[test]
    fn a_theme_changes_only_what_it_names() {
        let (choices, problems) = parse("# mine\naccent = #ff8800\ncorners=4");
        assert_eq!((choices.accent, choices.corners), ([255, 136, 0], 4));
        assert_eq!((choices.base, problems), (DEFAULT.base, 0));
    }

    #[test]
    fn mistakes_are_reported_and_ignored() {
        let (choices, problems) = parse("accent = red\nopacity = 5\ncorners = 900\nfont = x\nhm");
        assert_eq!((choices, problems), (DEFAULT, 5));
    }

    #[test]
    fn text_on_the_accent_stays_readable() {
        let on = |accent: Rgb| Choices { accent, ..DEFAULT }.theme().on_accent;
        assert!(on([250, 220, 120])[0] < 60);
        assert!(on([40, 30, 120])[0] > 200);
    }

    #[test]
    fn contrast_follows_the_eye() {
        assert!((contrast([0; 3], [255; 3]) - 21.0).abs() < 0.01);
        assert_eq!(contrast([90, 20, 200], [90, 20, 200]), 1.0);
        assert!((contrast([119; 3], [255; 3]) - 4.48).abs() < 0.01);
    }

    #[test]
    fn no_choice_makes_the_desktop_unreadable() {
        for step in 0..=255 {
            let same = [step, 255 - step, step / 2];
            let choices = Choices {
                base: same,
                text: same,
                ..DEFAULT
            };
            let [r, g, b, _] = choices.theme().text;
            assert!(contrast([r, g, b], same) >= LEAST_CONTRAST, "{same:?}");
            assert!(contrast(readable(same, same, 4.5), same) >= 4.5, "{same:?}");
        }
        let [r, g, b, _] = DEFAULT.theme().text;
        assert_eq!([r, g, b], DEFAULT.text);
    }

    #[test]
    fn a_saved_look_comes_back_the_same() {
        let folder = std::env::temp_dir().join(format!("euphony-look-{}", std::process::id()));
        let file = folder.join("look");
        assert_eq!(Choices::read(&file), None);
        let look = Choices {
            accent: [1, 2, 3],
            base: [250, 0, 16],
            text: [9, 99, 199],
            opacity: 30,
            corners: 24,
        };
        look.save(&file).unwrap();
        assert_eq!(Choices::read(&file), Some(look));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn buttons_go_from_dark_to_light() {
        let light = |color: Rgba| color[..3].iter().map(|&part| u32::from(part)).sum::<u32>();
        let theme = DEFAULT.theme();
        let [minimize, resize, close] = theme.buttons(1.0);
        assert!(light(minimize) + 60 < light(resize) && light(resize) + 60 < light(close));
        assert!(light(theme.title_active) + 60 < light(minimize));
        assert_eq!(close, theme.accent);
        let [first, second, third] = theme.buttons(0.0);
        assert!(first == second && second == third);
    }

    #[test]
    fn what_stands_in_front_is_always_lighter() {
        let light = |color: Rgba| color[..3].iter().map(|&part| u32::from(part)).sum::<u32>();
        for (name, ready) in READY {
            let theme = DEFAULT.painted(ready).theme();
            let steps = [theme.title_active, theme.plate, theme.card].map(light);
            assert!(
                steps[0] + 6 < steps[1] && steps[1] + 6 < steps[2],
                "{name} {steps:?}"
            );
            let [text, muted, card] =
                [theme.text, theme.muted, theme.card].map(|[r, g, b, _]| [r, g, b]);
            assert!(contrast(text, card) >= 7.0, "{name}");
            assert!(contrast(muted, card) >= 4.5, "{name}");
        }
    }

    #[test]
    fn blending_goes_all_the_way() {
        let from = DEFAULT.theme();
        let to = Choices {
            accent: [0, 200, 100],
            opacity: 40,
            corners: 0,
            ..DEFAULT
        }
        .theme();
        assert_eq!(blend(from, to, 0.0), from);
        assert_eq!(blend(from, to, 1.0), to);
        assert!(blend(from, to, 0.5).corners == 6.0);
    }

    #[test]
    fn the_ready_made_themes_are_all_easy_to_read() {
        assert_eq!(READY[0].1, DEFAULT.colors());
        for (index, (name, ready)) in READY.iter().enumerate() {
            let [accent, base, text] = *ready;
            assert!(contrast(text, base) >= 7.0, "{name}");
            assert!(contrast(accent, base) >= 4.5, "{name}");
            let [r, g, b, _] = DEFAULT.painted(*ready).theme().on_accent;
            assert!(contrast([r, g, b], accent) >= 4.5, "{name}");
            for (other, colors) in &READY[..index] {
                assert!(other != name && colors != ready, "{name} {other}");
            }
        }
    }
}
