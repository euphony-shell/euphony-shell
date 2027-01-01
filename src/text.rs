use std::borrow::Cow;

pub use cosmic_text::Weight;
use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, fontdb};

use crate::{
    canvas::Canvas,
    config::{FALLBACK_FONT, Rgba, SPARE_FONTS, SpareFont, USER_FONTS},
    mono,
};

const PLAIN: &str = "x";
const TURNS: [char; 2] = ['\u{202d}', '\u{202e}'];

#[derive(Clone, Copy)]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy)]
pub struct Style {
    pub size: f32,
    pub weight: Weight,
    pub color: Rgba,
    pub align: Align,
    pub floating: bool,
}

pub struct Line {
    buffer: Buffer,
    pub width: f32,
    lift: f32,
}

pub struct Text {
    fonts: FontSystem,
    glyphs: SwashCache,
    family: String,
    spares: Vec<&'static SpareFont>,
}

impl Line {
    pub fn left(&self, x: f32, align: Align) -> f32 {
        match align {
            Align::Start => x,
            Align::Center => x - self.width / 2.0,
            Align::End => x - self.width,
        }
    }
}

pub fn capitalized(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn usual() -> Option<(fontdb::Database, String)> {
    let mut db = fontdb::Database::new();
    if let Some(home) = std::env::home_dir() {
        for font in USER_FONTS {
            let _ = db.load_font_file(home.join(font));
        }
    }
    if db.is_empty() {
        let _ = db.load_font_file(FALLBACK_FONT);
    }
    if db.is_empty() {
        db.load_system_fonts();
    }
    let family = db.faces().next()?.families.first()?.0.clone();
    Some((db, family))
}

impl Text {
    pub fn new() -> Option<Self> {
        Self::open(None)
    }

    pub fn open(wanted: Option<&mono::Family>) -> Option<Self> {
        let (db, family) = wanted.and_then(mono::open).or_else(usual)?;
        Some(Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            glyphs: SwashCache::new(),
            family,
            spares: SPARE_FONTS.iter().collect(),
        })
    }

    pub fn family(&self) -> &str {
        &self.family
    }

    fn shape(&mut self, text: &str, style: Style, width: Option<f32>) -> Buffer {
        let text = &*in_order(text);
        loop {
            let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(style.size, style.size));
            let attrs = Attrs::new()
                .family(Family::Name(&self.family))
                .weight(style.weight);
            buffer.set_size(width, None);
            buffer.set_text(text, &attrs, Shaping::Advanced, None);
            buffer.shape_until_scroll(&mut self.fonts, false);
            if !self.find_missing(&buffer) {
                return buffer;
            }
        }
    }

    fn find_missing(&mut self, buffer: &Buffer) -> bool {
        let mut found = false;
        for run in buffer.layout_runs() {
            for glyph in run.glyphs.iter().filter(|glyph| glyph.glyph_id == 0) {
                let letters = run.text.get(glyph.start..glyph.end).unwrap_or_default();
                let fits = |spare: &&SpareFont| letters.chars().any(|letter| holds(spare, letter));
                if let Some(spare) = self.spares.iter().position(fits) {
                    let (file, _) = self.spares.remove(spare);
                    found |= self.fonts.db_mut().load_font_file(file).is_ok();
                }
            }
        }
        found
    }

    pub fn wrap(&mut self, text: &str, style: Style, width: f32, most: usize) -> Vec<String> {
        let buffer = self.shape(text, style, Some(width));
        let mut lines: Vec<String> = buffer
            .layout_runs()
            .filter_map(|run| {
                let start = run.glyphs.iter().map(|glyph| glyph.start).min()?;
                let end = run.glyphs.iter().map(|glyph| glyph.end).max()?;
                Some(run.text.get(start..end)?.trim().to_owned())
            })
            .collect();
        if lines.len() > most {
            lines.truncate(most);
            if let Some(last) = lines.last_mut() {
                last.pop();
                last.push('…');
            }
        }
        lines
    }

    pub fn width(&mut self, text: &str, style: Style) -> f32 {
        self.shape(text, style, None)
            .layout_runs()
            .flat_map(|run| run.glyphs)
            .map(|glyph| glyph.x + glyph.w)
            .fold(0.0, f32::max)
    }

    pub fn line(&mut self, text: &str, style: Style) -> Line {
        let buffer = self.shape(text, style, None);
        let width = buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0, f32::max);
        let level = |buffer: &Buffer| buffer.layout_runs().next().map_or(0.0, |run| run.line_y);
        let lift = if self.spares.len() < SPARE_FONTS.len() {
            level(&self.shape(PLAIN, style, None)) - level(&buffer)
        } else {
            0.0
        };
        Line {
            buffer,
            width,
            lift,
        }
    }

    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        place: (f32, f32),
        style: Style,
        opacity: f32,
    ) {
        let line = self.line(text, style);
        self.paint(canvas, &line, place, style, opacity);
    }

    pub fn paint(
        &mut self,
        canvas: &mut Canvas,
        line: &Line,
        (x, middle): (f32, f32),
        style: Style,
        opacity: f32,
    ) {
        let left = line.left(x, style.align);
        let top = middle - style.size / 2.0;
        let (left, top) = if style.floating {
            (left, top)
        } else {
            (left.round(), top.round())
        };
        let [r, g, b, a] = style.color;
        let base = Color::rgba(r, g, b, a);
        let mut area = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for run in line.buffer.layout_runs().take(1) {
            for glyph in run.glyphs {
                let placed = glyph.physical((left, top + run.line_y + line.lift), 1.0);
                self.glyphs.with_pixels(
                    &mut self.fonts,
                    placed.cache_key,
                    base,
                    |dx, dy, color| {
                        let (x, y) = (placed.x + dx, placed.y + dy);
                        area = [
                            area[0].min(x),
                            area[1].min(y),
                            area[2].max(x + 1),
                            area[3].max(y + 1),
                        ];
                        let alpha = f32::from(color.a()) / 255.0 * opacity;
                        canvas.blend(x, y, [color.r(), color.g(), color.b()], alpha);
                    },
                );
            }
        }
        canvas.touch(area);
    }
}

fn in_order(text: &str) -> Cow<'_, str> {
    if text.contains(TURNS) {
        text.replace(TURNS, char::REPLACEMENT_CHARACTER.encode_utf8(&mut [0; 4]))
            .into()
    } else {
        text.into()
    }
}

pub fn holds((_, ranges): &SpareFont, letter: char) -> bool {
    let mut ranges = ranges.iter();
    ranges.any(|(first, last)| (*first..=*last).contains(&letter))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Style = Style {
        size: 13.0,
        weight: Weight::MEDIUM,
        color: [255; 4],
        align: Align::Start,
        floating: false,
    };

    fn missing(text: &mut Text, words: &str) -> usize {
        let line = text.line(words, LOOK);
        let glyphs = line.buffer.layout_runs().flat_map(|run| run.glyphs);
        glyphs.filter(|glyph| glyph.glyph_id == 0).count()
    }

    #[test]
    fn other_scripts_bring_their_font_only_when_they_are_seen() {
        let mut text = Text::new().unwrap();
        let begun = text.fonts.db().len();
        assert_eq!(missing(&mut text, "plain words, 12 × 3 … “é”"), 0);
        assert_eq!(text.fonts.db().len(), begun);
        for words in [
            "日本語の歌",
            "한국어",
            "party 🎉🎂",
            "بسم الله",
            "שלום",
            "ไทย",
            "हिन्दी",
            "ꦗꦮ",
            "Привет",
            "★ ✓ ∑",
        ] {
            let letter = words.chars().find(|letter| !letter.is_ascii()).unwrap();
            let spare = SPARE_FONTS.iter().find(|spare| holds(spare, letter));
            let (file, _) = spare.unwrap_or_else(|| panic!("no font for {words}"));
            if std::path::Path::new(file).exists() {
                assert_eq!(missing(&mut text, words), 0, "{words}");
                assert!(text.width(words, LOOK) > 5.0);
            }
        }
    }

    #[test]
    fn words_cannot_turn_the_letters_around() {
        assert_eq!(in_order("report\u{202e}fdp.sh"), "report\u{fffd}fdp.sh");
        for words in ["שלום 12", "a\u{2068}b\u{2069}", "👩\u{200d}🚀"] {
            assert_eq!(in_order(words), words);
        }
    }

    #[test]
    fn every_script_stands_on_the_same_line() {
        let mut text = Text::new().unwrap();
        let level = |line: &Line| line.buffer.layout_runs().next().unwrap().line_y + line.lift;
        let plain = level(&text.line("plain", LOOK));
        for words in ["日本語", "ไทย", "ꦗꦮ plain", "plain"] {
            let line = text.line(words, LOOK);
            assert!((level(&line) - plain).abs() < 0.001, "{words}");
        }
    }

    #[test]
    fn a_letter_nobody_knows_is_looked_for_only_once() {
        let mut text = Text::new().unwrap();
        for _ in 0..2 {
            assert!(missing(&mut text, "\u{e000}\u{1fff0}") > 0);
        }
        let begun = std::time::Instant::now();
        for _ in 0..50 {
            missing(&mut text, "\u{e000}");
        }
        assert!(begun.elapsed().as_secs_f32() < 1.0);
    }
}
