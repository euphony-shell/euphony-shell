use cosmic_text::{
    Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache, Weight, fontdb,
};

use crate::{
    canvas::Canvas,
    config::{FALLBACK_FONT, Rgba, USER_FONTS},
};

#[derive(Clone, Copy)]
pub enum Align {
    Start,
    Center,
}

#[derive(Clone, Copy)]
pub struct Style {
    pub size: f32,
    pub weight: Weight,
    pub color: Rgba,
    pub align: Align,
    pub floating: bool,
}

pub struct Text {
    fonts: FontSystem,
    glyphs: SwashCache,
    family: String,
}

impl Text {
    pub fn new() -> Option<Self> {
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
        Some(Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            glyphs: SwashCache::new(),
            family,
        })
    }

    pub fn wrap(&mut self, text: &str, style: Style, width: f32, most: usize) -> Vec<String> {
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(style.size, style.size));
        let attrs = Attrs::new()
            .family(Family::Name(&self.family))
            .weight(style.weight);
        buffer.set_size(Some(width), None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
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
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(style.size, style.size));
        let attrs = Attrs::new()
            .family(Family::Name(&self.family))
            .weight(style.weight);
        buffer.set_size(None, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        buffer
            .layout_runs()
            .flat_map(|run| run.glyphs)
            .map(|glyph| glyph.x + glyph.w)
            .fold(0.0, f32::max)
    }

    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        (x, middle): (f32, f32),
        style: Style,
        opacity: f32,
    ) {
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(style.size, style.size));
        let attrs = Attrs::new()
            .family(Family::Name(&self.family))
            .weight(style.weight);
        buffer.set_size(None, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);

        let width = buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0, f32::max);
        let left = match style.align {
            Align::Start => x,
            Align::Center => x - width / 2.0,
        };
        let top = middle - style.size / 2.0;
        let (left, top) = if style.floating {
            (left, top)
        } else {
            (left.round(), top.round())
        };
        let [r, g, b, a] = style.color;
        let base = Color::rgba(r, g, b, a);
        let mut area = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let placed = glyph.physical((left, top + run.line_y), 1.0);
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
