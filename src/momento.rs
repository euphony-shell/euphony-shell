use std::{
    env,
    error::Error,
    fs::{self, File},
    io::{self, BufWriter},
    path::{Path, PathBuf},
};

use cosmic_text::Weight;

use crate::{
    canvas::Canvas,
    clock,
    config::{FRAME_LINE, SMALLEST_CUT, SMALLEST_FILM},
    rooms,
    text::{Align, Style, Text},
    theme::theme,
};

const HINT_EDGE: f32 = 26.0;
const HINT_HEIGHT: f32 = 44.0;
const LABEL_SIZE: (f32, f32) = (116.0, 30.0);
const LABEL_GAP: f32 = 10.0;
const DIGITS: usize = 3;

pub type Point = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Picture,
    Film { sound: bool },
}

impl Purpose {
    fn hint(self) -> &'static str {
        match self {
            Self::Picture => {
                "Drag to select    ·    Enter for the whole screen    ·    Esc to cancel"
            }
            Self::Film { sound: true } => {
                "Drag to record    ·    Enter for the whole screen    ·    With sound (S)    ·    Esc to cancel"
            }
            Self::Film { sound: false } => {
                "Drag to record    ·    Enter for the whole screen    ·    Without sound (S)    ·    Esc to cancel"
            }
        }
    }

    pub fn accepts(self, [_, _, width, height]: [u32; 4]) -> bool {
        self == Self::Picture || (width >= SMALLEST_FILM.0 && height >= SMALLEST_FILM.1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    from: Point,
    to: Point,
}

impl Selection {
    pub fn start(at: Point) -> Self {
        Self { from: at, to: at }
    }

    pub fn stretch(&mut self, to: Point) {
        self.to = to;
    }

    pub fn area(&self, (width, height): (u32, u32)) -> [u32; 4] {
        let edges = |a: f32, b: f32, most: u32| {
            let within = |edge: f32| edge.clamp(0.0, most as f32) as u32;
            (within(a.min(b).floor()), within(a.max(b).ceil()))
        };
        let (left, right) = edges(self.from.0, self.to.0, width);
        let (top, bottom) = edges(self.from.1, self.to.1, height);
        [left, top, right - left, bottom - top]
    }

    pub fn is_cut(&self) -> bool {
        let across = (self.from.0 - self.to.0).abs();
        let down = (self.from.1 - self.to.1).abs();
        across >= SMALLEST_CUT && down >= SMALLEST_CUT
    }
}

pub fn shades(size: (u32, u32), selection: Option<Selection>) -> [[u32; 4]; 4] {
    let (width, height) = size;
    let [x, y, across, down] = selection.map_or([0; 4], |selection| selection.area(size));
    let (right, bottom) = (x + across, y + down);
    [
        [0, 0, width, y],
        [0, bottom, width, height - bottom],
        [0, y, x, down],
        [right, y, width - right, down],
    ]
}

pub fn draw(
    canvas: &mut Canvas,
    text: &mut Text,
    size: (u32, u32),
    selection: Option<Selection>,
    purpose: Purpose,
    [shown, hint]: [f32; 2],
) {
    let (width, height) = (size.0 as f32, size.1 as f32);
    let style = Style {
        size: 13.0,
        weight: Weight::SEMIBOLD,
        color: theme().text,
        align: Align::Center,
        floating: false,
    };
    let label = |canvas: &mut Canvas, text: &mut Text, words: &str, frame: [f32; 4], opacity| {
        let [x, y, across, down] = frame;
        canvas.panel(frame, down / 2.0, theme().space, opacity);
        let middle = (x + across / 2.0, y + down / 2.0);
        text.draw(canvas, words, middle, style, opacity);
    };
    if let Some(selection) = selection {
        let area = selection.area(size);
        let [x, y, across, down] = area.map(|edge| edge as f32);
        for line in [
            [
                x - FRAME_LINE,
                y - FRAME_LINE,
                across + FRAME_LINE * 2.0,
                FRAME_LINE,
            ],
            [
                x - FRAME_LINE,
                y + down,
                across + FRAME_LINE * 2.0,
                FRAME_LINE,
            ],
            [x - FRAME_LINE, y, FRAME_LINE, down],
            [x + across, y, FRAME_LINE, down],
        ] {
            canvas.panel(line, 0.0, theme().accent, shown);
        }
        let (long, tall) = LABEL_SIZE;
        let left = (x + across / 2.0 - long / 2.0).clamp(0.0, (width - long).max(0.0));
        let below = y + down + LABEL_GAP;
        let top = if below + tall <= height {
            below
        } else {
            (y - LABEL_GAP - tall).max(LABEL_GAP)
        };
        let words = format!("{} × {}", area[2], area[3]);
        label(canvas, text, &words, [left, top, long, tall], shown);
    }
    if hint > 0.0 {
        let words = purpose.hint();
        let (long, tall) = (text.width(words, style) + HINT_EDGE * 2.0, HINT_HEIGHT);
        let frame = [(width - long) / 2.0, (height - tall) / 2.0, long, tall];
        label(canvas, text, words, frame, shown * hint);
    }
}

pub fn cut(pixels: &[u8], width: u32, [x, y, across, down]: [u32; 4]) -> Vec<u8> {
    let (x, across) = (x as usize, across as usize);
    let mut colors = Vec::with_capacity(across * down as usize * DIGITS);
    for row in pixels
        .chunks_exact(width as usize * 4)
        .skip(y as usize)
        .take(down as usize)
    {
        let row = &row[x * 4..(x + across) * 4];
        colors.extend(
            row.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|[b, g, r, _]| [*r, *g, *b]),
        );
    }
    colors
}

pub fn save(colors: &[u8], (width, height): (u32, u32)) -> Result<PathBuf, Box<dyn Error>> {
    let folder = rooms::standard("PICTURES")
        .or_else(|| Some(env::home_dir()?.join("Pictures")))
        .ok_or("there is no home folder")?
        .join("Screenshots");
    fs::create_dir_all(&folder)?;
    let now = clock::stamp().ok_or("the time is unknown")?;
    let (file, path) = fresh(&folder, &format!("Screenshot_{now}"), "png")?;
    let written = write(file, colors, width, height);
    if written.is_err() {
        let _ = fs::remove_file(&path);
    }
    written.map(|()| path)
}

fn write(file: File, colors: &[u8], width: u32, height: u32) -> Result<(), Box<dyn Error>> {
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(colors)?;
    writer.finish()?;
    Ok(())
}

pub fn fresh(folder: &Path, name: &str, kind: &str) -> io::Result<(File, PathBuf)> {
    let mut copy = 1;
    loop {
        let more = if copy > 1 {
            format!("_{copy}")
        } else {
            String::new()
        };
        let path = folder.join(format!("{name}{more}.{kind}"));
        match File::create_new(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => copy += 1,
            Err(error) => return Err(error),
            Ok(file) => return Ok((file, path)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_works_in_every_direction_and_stays_on_the_screen() {
        let mut selection = Selection::start((90.0, 80.0));
        assert!(!selection.is_cut());
        selection.stretch((-20.0, 30.5));
        assert!(selection.is_cut());
        assert_eq!(selection.area((100, 100)), [0, 30, 90, 50]);
        selection.stretch((500.0, 500.0));
        assert_eq!(selection.area((100, 100)), [90, 80, 10, 20]);
    }

    #[test]
    fn the_shades_cover_everything_but_the_selection() {
        let size = (100, 80);
        let covered = |selection| -> u32 {
            let shades = shades(size, selection);
            shades
                .iter()
                .map(|[_, _, width, height]| width * height)
                .sum()
        };
        assert_eq!(covered(None), 100 * 80);
        let mut selection = Selection::start((10.0, 20.0));
        assert_eq!(covered(Some(selection)), 100 * 80);
        selection.stretch((40.0, 30.0));
        assert_eq!(covered(Some(selection)), 100 * 80 - 30 * 10);
    }

    #[test]
    fn a_cut_keeps_the_right_pixels_in_the_right_order() {
        let pixels: Vec<u8> = (0..6).flat_map(|i| [i, i + 10, i + 20, 255]).collect();
        assert_eq!(cut(&pixels, 3, [1, 1, 2, 1]), [24, 14, 4, 25, 15, 5]);
    }

    #[test]
    fn two_pictures_in_one_second_are_both_kept() {
        let folder = env::temp_dir().join(format!("momento-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let first = fresh(&folder, "now", "png").unwrap().1;
        let second = fresh(&folder, "now", "png").unwrap().1;
        fs::remove_dir_all(&folder).unwrap();
        assert_ne!(first, second);
    }
}
