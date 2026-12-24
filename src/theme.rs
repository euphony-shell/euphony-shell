use std::sync::RwLock;

use crate::{
    config::{BUTTON_ASLEEP, BUTTON_SHADES, Rgba, THEME_FILE},
    lists,
};

type Rgb = [u8; 3];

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
    pub line: Rgba,
    pub corners: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Choices {
    accent: Rgb,
    base: Rgb,
    text: Rgb,
    opacity: u8,
    corners: u8,
}

const DEFAULT: Choices = Choices {
    accent: [214, 160, 235],
    base: [12, 12, 16],
    text: [245, 245, 250],
    opacity: 84,
    corners: 12,
};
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
    let lines = lists::read(THEME_FILE).unwrap_or_default();
    let (choices, problems) = Choices::parse(&lines);
    for problem in problems {
        eprintln!("the theme ignores {problem:?}");
    }
    choices.theme()
}

pub fn blend(from: Theme, to: Theme, share: f32) -> Theme {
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
        line: color(|theme| theme.line),
        corners: from.corners + (to.corners - from.corners) * share,
    }
}

pub fn shade<const N: usize>(from: [u8; N], to: [u8; N], share: f32) -> [u8; N] {
    std::array::from_fn(|index| {
        let (from, to) = (f32::from(from[index]), f32::from(to[index]));
        (from + (to - from) * share).round().clamp(0.0, 255.0) as u8
    })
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

impl Theme {
    pub fn buttons(&self, awake: f32) -> [Rgba; 3] {
        let asleep = shade(self.muted, self.title_active, BUTTON_ASLEEP);
        BUTTON_SHADES.map(|depth| {
            let color = shade(self.accent, self.title_active, depth);
            shade(asleep, color, awake.clamp(0.0, 1.0))
        })
    }
}

fn color(value: &str) -> Option<Rgb> {
    let digits = value.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = number.to_be_bytes();
    Some([r, g, b])
}

fn within(value: &str, least: u8, most: u8) -> Option<u8> {
    value
        .parse()
        .ok()
        .filter(|number| (least..=most).contains(number))
}

impl Choices {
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
            "opacity" => self.opacity = within(value, 30, 100)?,
            "corners" => self.corners = within(value, 0, 24)?,
            _ => return None,
        }
        Some(())
    }

    fn theme(self) -> Theme {
        let solid = |[r, g, b]: Rgb| [r, g, b, SOLID];
        let lifted = |share: f32| solid(shade(self.base, self.text, share));
        let glass = (f32::from(self.opacity) * 2.55).round() as u8;
        let faded = |[r, g, b]: Rgb| [r, g, b, glass];
        Theme {
            accent: solid(self.accent),
            on_accent: ink_on(solid(self.accent)),
            text: solid(self.text),
            muted: solid(shade(self.text, self.base, 0.34)),
            panel: faded(self.base),
            raised: {
                let [r, g, b, _] = lifted(0.06);
                [r, g, b, 245]
            },
            space: faded(shade(self.base, [0; 3], 0.25)),
            title_active: lifted(0.05),
            title_idle: lifted(0.025),
            backdrop: lifted(0.01),
            line: solid(shade(self.text, self.accent, 0.3)),
            corners: f32::from(self.corners),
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
}
