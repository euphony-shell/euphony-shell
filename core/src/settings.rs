use std::{io, ops::RangeInclusive, str::FromStr};

use euphony_ui::{lists, mono::Family};

use crate::{
    config::{
        FONT_SIZE, FONT_SIZES, LARGEST_WINDOW, LEAST_WINDOW, SETTINGS_FILE, USUAL_LIVELY, WINDOW,
    },
    term::Shape,
};

pub const SHAPES: [(&str, Shape); 3] = [
    ("block", Shape::Block),
    ("line", Shape::Bar),
    ("underline", Shape::Underline),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Choices {
    pub font: Option<Family>,
    pub size: f32,
    pub shape: Shape,
    pub lively: u8,
    pub window: (u32, u32),
    pub tells: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            font: None,
            size: FONT_SIZE,
            shape: Shape::default(),
            lively: USUAL_LIVELY,
            window: WINDOW,
            tells: true,
        }
    }
}

pub fn load() -> Choices {
    let lines = lists::read(SETTINGS_FILE).unwrap_or_default();
    let (choices, problems) = Choices::parse(&lines);
    for problem in problems {
        eprintln!("the settings ignore {problem:?}");
    }
    choices
}

fn within<T: FromStr + PartialOrd>(value: &str, limits: RangeInclusive<T>) -> Option<T> {
    value.parse().ok().filter(|number| limits.contains(number))
}

pub fn window((width, height): (f32, f32)) -> (u32, u32) {
    let side = |side: f32, least: u32, most: u32| (side.round() as u32).clamp(least, most);
    (
        side(width, LEAST_WINDOW.0, LARGEST_WINDOW.0),
        side(height, LEAST_WINDOW.1, LARGEST_WINDOW.1),
    )
}

impl Choices {
    pub fn save(&self) -> io::Result<()> {
        lists::write(SETTINGS_FILE, &self.lines())
    }

    fn parse(lines: &[String]) -> (Self, Vec<&str>) {
        let mut choices = Self::default();
        let mut problems = Vec::new();
        for line in lines.iter().filter(|line| !line.starts_with('#')) {
            if choices.apply(line).is_none() {
                problems.push(line.as_str());
            }
        }
        choices.font = choices.font.filter(|font| !font.files.is_empty());
        (choices, problems)
    }

    fn apply(&mut self, line: &str) -> Option<()> {
        let (name, value) = line.split_once('=')?;
        let value = value.trim();
        match name.trim() {
            "font" if !value.is_empty() => {
                self.font = Some(Family {
                    name: value.to_owned(),
                    files: Vec::new(),
                });
            }
            "font-file" => {
                let files = &mut self.font.as_mut()?.files;
                (files.len() < 4).then(|| files.push(value.into()))?;
            }
            "font-size" => self.size = within(value, FONT_SIZES.0..=FONT_SIZES.1)?,
            "cursor" => {
                let mut shapes = SHAPES.into_iter();
                self.shape = shapes.find(|(name, _)| *name == value)?.1;
            }
            "colors" => self.lively = within(value, 0..=100)?,
            "window" => {
                let (width, height) = value.split_once('x')?;
                self.window = (
                    within(width, LEAST_WINDOW.0..=LARGEST_WINDOW.0)?,
                    within(height, LEAST_WINDOW.1..=LARGEST_WINDOW.1)?,
                );
            }
            "tell-when-done" => {
                self.tells = match value {
                    "yes" => true,
                    "no" => false,
                    _ => return None,
                }
            }
            _ => return None,
        }
        Some(())
    }

    fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(font) = &self.font {
            lines.push(format!("font = {}", font.name));
            let files = font.files.iter();
            lines.extend(files.map(|file| format!("font-file = {}", file.display())));
        }
        let mut shapes = SHAPES.into_iter();
        let shape = shapes.find(|(_, shape)| *shape == self.shape);
        lines.push(format!("font-size = {}", self.size));
        lines.extend(shape.map(|(name, _)| format!("cursor = {name}")));
        lines.push(format!("colors = {}", self.lively));
        lines.push(format!("window = {}x{}", self.window.0, self.window.1));
        let tells = if self.tells { "yes" } else { "no" };
        lines.push(format!("tell-when-done = {tells}"));
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_comes_back() {
        let chosen = Choices {
            font: Some(Family {
                name: "Some Mono".into(),
                files: vec!["/a/One = Two.ttf".into(), "/a/Bold.ttf".into()],
            }),
            size: 16.0,
            shape: Shape::Bar,
            lively: 80,
            window: (1200, 700),
            tells: false,
        };
        for choices in [Choices::default(), chosen] {
            assert_eq!(Choices::parse(&choices.lines()), (choices.clone(), vec![]));
        }
    }

    #[test]
    fn a_broken_file_only_loses_the_broken_lines() {
        let lines = [
            "font-file = /a/b.ttf",
            "font = Lonely",
            "font-size = 900",
            "font-size = NaN",
            "cursor = heart",
            "colors = 101",
            "window = 10x10",
            "window = 1000",
            "tell-when-done = maybe",
            "what",
            "# a note",
            "cursor = underline",
        ]
        .map(String::from);
        let (choices, problems) = Choices::parse(&lines);
        let wanted = Choices {
            shape: Shape::Underline,
            ..Choices::default()
        };
        assert_eq!((choices, problems.len()), (wanted, 9));
    }

    #[test]
    fn a_window_is_never_too_small_or_too_large() {
        assert_eq!(window((3.0, 9000.0)), (LEAST_WINDOW.0, LARGEST_WINDOW.1));
        assert_eq!(window((980.4, 620.0)), (980, 620));
    }
}
