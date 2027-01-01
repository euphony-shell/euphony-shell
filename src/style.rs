use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

use crate::{
    config::{NOTCH_EDGE, PACES, STYLE_FILE, USUAL_PACE},
    lists,
    mono::Family,
};

const SWAYS: [&str; 2] = ["wallpaper-moves", "lock-moves"];
pub const SIDES: [&str; 3] = ["Left", "Middle", "Right"];

static PACE: AtomicU32 = AtomicU32::new(USUAL_PACE as u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Style {
    pub side: usize,
    pub pace: u8,
    pub font: Option<Family>,
    pub sway: [bool; 2],
}

impl Default for Style {
    fn default() -> Self {
        Self {
            side: 1,
            pace: USUAL_PACE,
            font: None,
            sway: [false, true],
        }
    }
}

pub fn pace() -> f32 {
    PACE.load(Ordering::Relaxed) as f32 / f32::from(USUAL_PACE)
}

pub fn seat(lean: f32, width: f32, across: f32) -> f32 {
    let room = (width / 2.0 - NOTCH_EDGE - across / 2.0).max(0.0);
    width / 2.0 + lean * room
}

pub fn load() -> Style {
    let file = lists::locate(STYLE_FILE);
    file.map_or_else(Style::default, |file| Style::read(&file))
}

pub fn wear() -> Style {
    let style = load();
    PACE.store(u32::from(style.pace), Ordering::Relaxed);
    style
}

impl Style {
    pub fn lean(&self) -> f32 {
        self.side as f32 - 1.0
    }

    pub fn read(file: &Path) -> Self {
        let lines = lists::read_from(file).unwrap_or_default();
        let (style, problems) = Self::parse(&lines);
        for problem in problems {
            eprintln!("{} ignores {problem:?}", file.display());
        }
        style
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        let mut lines = vec![
            format!("notch = {}", SIDES[self.side].to_lowercase()),
            format!("pace = {}", self.pace),
        ];
        for (name, sways) in SWAYS.iter().zip(self.sway) {
            lines.push(format!("{name} = {}", if sways { "yes" } else { "no" }));
        }
        if let Some(font) = &self.font {
            lines.push(format!("font = {}", font.name));
            let files = font.files.iter();
            lines.extend(files.map(|file| format!("font-file = {}", file.display())));
        }
        let strange = |line: &str| !Self::parse(&[line.to_owned()]).1.is_empty();
        lists::renew(file, &lines, strange)
    }

    fn parse(lines: &[String]) -> (Self, Vec<&str>) {
        let (mut style, mut problems) = (Self::default(), Vec::new());
        let (mut name, mut files) = (None, Vec::new());
        for line in lines.iter().filter(|line| !line.starts_with('#')) {
            let known = line.split_once('=').and_then(|(key, value)| {
                let value = value.trim();
                match key.trim() {
                    "notch" => {
                        let same = |side: &str| side.eq_ignore_ascii_case(value);
                        style.side = SIDES.iter().position(|side| same(side))?;
                    }
                    "pace" => {
                        let pace = value.parse().ok();
                        style.pace = pace.filter(|pace| PACES.contains(pace))?;
                    }
                    name if SWAYS.contains(&name) => {
                        let place = SWAYS.iter().position(|known| *known == name)?;
                        style.sway[place] = match value {
                            "yes" => true,
                            "no" => false,
                            _ => return None,
                        };
                    }
                    "font" if !value.is_empty() => name = Some(value.to_owned()),
                    "font-file" if value.starts_with('/') => files.push(PathBuf::from(value)),
                    _ => return None,
                }
                Some(())
            });
            if known.is_none() {
                problems.push(line.as_str());
            }
        }
        if let Some(name) = name.filter(|_| !files.is_empty()) {
            style.font = Some(Family { name, files });
        }
        (style, problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_style_survives_the_file() {
        let folder = std::env::temp_dir().join(format!("euphony-style-{}", std::process::id()));
        let file = folder.join("style");
        assert_eq!(Style::read(&file), Style::default());
        let style = Style {
            side: 2,
            pace: 150,
            font: Some(Family {
                name: "Some = Font".into(),
                files: vec!["/a b/one.ttf".into(), "/two.ttf".into()],
            }),
            sway: [true, false],
        };
        style.save(&file).unwrap();
        assert_eq!(Style::read(&file), style);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn mistakes_keep_the_usual_style() {
        let lines = [
            "# mine",
            "notch = top",
            "pace = 5",
            "pace = fast",
            "font =",
            "font-file = here.ttf",
            "colour = red",
            "lock-moves = maybe",
        ]
        .map(String::from);
        let (style, problems) = Style::parse(&lines);
        assert_eq!((style, problems.len()), (Style::default(), 7));
        let lines = ["font = Alone".to_owned()];
        assert_eq!(Style::parse(&lines).0.font, None);
    }

    #[test]
    fn the_notch_keeps_its_edge_whatever_its_size() {
        for across in [148.0, 304.0, 560.0] {
            assert_eq!(seat(0.0, 1920.0, across), 960.0);
            assert_eq!(seat(-1.0, 1920.0, across) - across / 2.0, NOTCH_EDGE);
            let right = seat(1.0, 1920.0, across) + across / 2.0;
            assert_eq!(right, 1920.0 - NOTCH_EDGE);
        }
        assert_eq!(seat(-1.0, 300.0, 560.0), 150.0);
    }
}
