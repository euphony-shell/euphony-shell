use std::{collections::HashMap, f32::consts::TAU};

use cosmic_text::Weight;
use tiny_skia::{
    FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder, Pixmap,
    Point, Shader, SpreadMode, Stroke, Transform,
};

use crate::{
    config::{Rgba, SYMBOL_SIDE, THUMB_BIG, THUMB_SMALL},
    image::{Image, Picture},
    kinds::{Family, ending},
    sheet::Sheet,
    text::Align,
    theme::{Theme, readable, shade},
    tint::Tone,
    widgets::{Icon, circle, icon_paths, lines, outline, style},
};

const WHITE: Rgba = [255; 4];
const BLACK: Rgba = [0, 0, 0, 255];
const GREY: Rgba = [96, 96, 108, 255];
const LEAST_CONTRAST: f32 = 2.6;
const LEAST_SEEN: f32 = 1.8;
const LEAST_CARVED: f32 = 1.9;
const CALM: f32 = 0.085;
const BODY: (f32, f32) = (0.66, 0.78);
const INK: f32 = 0.58;
const DEPTH: f32 = 0.42;
const SHADE: f32 = 0.045;
const SHADOW: [f32; 4] = [1.0, 2.4, 4.0, 5.6];

type Frame = [f32; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scale {
    Row,
    Tile,
    Show,
}

#[derive(Default)]
pub struct Symbols {
    worn: [Rgba; 2],
    made: HashMap<(Family, Scale), Picture>,
}

struct Folder {
    frame: Frame,
    tab: (f32, f32),
    front: f32,
    round: f32,
}

struct Leaf {
    frame: Frame,
    fold: f32,
    round: f32,
}

struct Drawing {
    pixmap: Pixmap,
    whole: Transform,
    place: Transform,
    small: bool,
}

const FOLDERS: [Folder; 2] = [
    Folder {
        frame: [4.0, 10.0, 64.0, 52.0],
        tab: (25.0, 6.0),
        front: 12.0,
        round: 5.5,
    },
    Folder {
        frame: [1.0, 3.0, 20.0, 16.0],
        tab: (8.0, 2.0),
        front: 4.0,
        round: 2.2,
    },
];
const LEAVES: [Leaf; 2] = [
    Leaf {
        frame: [13.0, 4.0, 46.0, 62.0],
        fold: 14.0,
        round: 4.0,
    },
    Leaf {
        frame: [4.0, 1.0, 14.0, 19.0],
        fold: 5.0,
        round: 1.6,
    },
];

impl Symbols {
    pub fn wear(&mut self, theme: &Theme) {
        let colors = [theme.accent, theme.title_active];
        if self.worn != colors {
            self.worn = colors;
            self.made.clear();
        }
    }

    pub fn make(&mut self, family: Family, scales: &[Scale]) {
        for scale in scales {
            if !self.made.contains_key(&(family, *scale))
                && let Some(image) = draw(family, *scale, self.worn)
            {
                self.made.insert((family, *scale), Picture::new(image));
            }
        }
    }

    pub fn get(&self, family: Family, scale: Scale) -> Option<&Picture> {
        self.made.get(&(family, scale))
    }

    pub fn show(
        &self,
        sheet: &mut Sheet,
        (family, name): (Family, &str),
        frame: Frame,
        scale: Scale,
        shown: f32,
    ) {
        let Some(symbol) = self.made.get(&(family, scale)) else {
            return;
        };
        sheet.picture(symbol, frame, 0.0, shown);
        let paper = scale != Scale::Row && !matches!(family, Family::Folder(_));
        if let Some(ending) = ending(name).filter(|_| paper) {
            let [x, y, side, _] = frame;
            let drawn = side / THUMB_BIG;
            let size = 9.5 * scale.side() / THUMB_BIG;
            let color = ink(self.worn[0], family);
            let look = style(size, Weight::SEMIBOLD, color, Align::Center);
            let at = (x + 36.0 * drawn, y + 56.0 * drawn);
            let near = ((side / scale.side() - 0.8) * 5.0).clamp(0.0, 1.0);
            sheet.text(&ending, at, look, shown * near);
        }
    }
}

impl Scale {
    pub fn of(small: bool) -> Self {
        if small { Self::Tile } else { Self::Show }
    }

    fn side(self) -> f32 {
        match self {
            Self::Row => THUMB_SMALL,
            Self::Tile => THUMB_BIG,
            Self::Show => SYMBOL_SIDE,
        }
    }
}

fn calm([r, g, b, _]: Rgba) -> Tone {
    let tone = Tone::of([r, g, b]);
    Tone {
        strength: tone.strength.min(CALM),
        ..tone
    }
}

fn painted(tone: Tone) -> Rgba {
    let [r, g, b] = tone.color();
    [r, g, b, 255]
}

fn sheet(accent: Rgba) -> [Rgba; 2] {
    let accent = painted(calm(accent));
    [shade(WHITE, accent, 0.03), shade(WHITE, accent, 0.12)]
}

fn body(accent: Rgba, base: Rgba) -> Rgba {
    let tone = calm(accent);
    let light = tone.light.clamp(BODY.0, BODY.1);
    clear(painted(Tone { light, ..tone }), base, LEAST_SEEN)
}

fn ink(accent: Rgba, family: Family) -> Rgba {
    let turn = match family {
        Family::Folder(_) | Family::Picture | Family::Plain => 0.0,
        Family::Sound => 0.1,
        Family::Film => -0.12,
        Family::Words | Family::Page => 0.2,
        Family::Code => -0.24,
        Family::Pack => 0.36,
    };
    let tone = calm(accent);
    let ink = Tone {
        light: INK,
        hue: tone.hue + turn * TAU,
        ..tone
    };
    clear(painted(ink), sheet(accent)[1], LEAST_CONTRAST)
}

fn clear([r, g, b, a]: Rgba, [x, y, z, _]: Rgba, least: f32) -> Rgba {
    let [r, g, b] = readable([r, g, b], [x, y, z], least);
    [r, g, b, a]
}

fn deep([r, g, b, _]: Rgba, share: f32) -> Rgba {
    let tone = Tone::of([r, g, b]);
    let light = tone.light * (1.0 - share * DEPTH);
    painted(Tone { light, ..tone })
}

fn draw(family: Family, scale: Scale, [accent, base]: [Rgba; 2]) -> Option<Image> {
    let (side, small) = (scale.side() as u32, scale == Scale::Row);
    let zoom = if small { 1.0 } else { scale.side() / THUMB_BIG };
    let whole = Transform::from_scale(zoom, zoom);
    let mut drawing = Drawing {
        pixmap: Pixmap::new(side, side)?,
        whole,
        place: whole,
        small,
    };
    match family {
        Family::Folder(glyph) => drawing.folder(body(accent, base), glyph),
        family => drawing.leaf(sheet(accent), ink(accent, family), family),
    }
    Some(Image {
        pixels: drawing.pixmap.data().as_chunks::<4>().0.to_vec(),
        width: side as usize,
        height: side as usize,
    })
}

fn back(folder: &Folder) -> Option<Path> {
    let ([x, y, width, height], (tab, drop), round) = (folder.frame, folder.tab, folder.round);
    let (right, bottom, top) = (x + width, y + height, y + drop);
    let (lean, bend) = (drop * 1.2, round * 0.45);
    let mut path = PathBuilder::new();
    path.move_to(x, y + round);
    path.cubic_to(x, y + bend, x + bend, y, x + round, y);
    path.line_to(x + tab - lean, y);
    path.cubic_to(x + tab, y, x + tab, top, x + tab + lean, top);
    path.line_to(right - round, top);
    path.cubic_to(right - bend, top, right, top + bend, right, top + round);
    path.line_to(right, bottom - round);
    path.line_to(x, bottom - round);
    path.close();
    path.finish()
}

fn edge(leaf: &Leaf) -> Option<Path> {
    let ([x, y, width, height], fold, round) = (leaf.frame, leaf.fold, leaf.round);
    let (right, bottom, bend) = (x + width, y + height, round * 0.45);
    let mut path = PathBuilder::new();
    path.move_to(x, y + round);
    path.cubic_to(x, y + bend, x + bend, y, x + round, y);
    path.line_to(right - fold, y);
    path.line_to(right, y + fold);
    path.line_to(right, bottom - round);
    path.cubic_to(
        right,
        bottom - bend,
        right - bend,
        bottom,
        right - round,
        bottom,
    );
    path.line_to(x + round, bottom);
    path.cubic_to(x + bend, bottom, x, bottom - bend, x, bottom - round);
    path.close();
    path.finish()
}

fn fold(leaf: &Leaf) -> Option<Path> {
    let ([x, y, width, _], fold, round) = (leaf.frame, leaf.fold, leaf.round * 0.8);
    let (left, right, bend) = (x + width - fold, x + width, round * 0.45);
    let mut path = PathBuilder::new();
    path.move_to(left, y);
    path.line_to(left, y + fold - round);
    path.cubic_to(
        left,
        y + fold - bend,
        left + bend,
        y + fold,
        left + round,
        y + fold,
    );
    path.line_to(right, y + fold);
    path.close();
    path.finish()
}

fn color([r, g, b, _]: Rgba, opacity: f32) -> tiny_skia::Color {
    let mut color = tiny_skia::Color::from_rgba8(b, g, r, 255);
    color.apply_opacity(opacity);
    color
}

fn solid(shade: Rgba, opacity: f32) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(color(shade, opacity));
    paint
}

fn washed(path: &Path, [top, bottom]: [Rgba; 2]) -> Paint<'static> {
    let bounds = path.bounds();
    let shader = LinearGradient::new(
        Point::from_xy(0.0, bounds.top()),
        Point::from_xy(0.0, bounds.bottom()),
        vec![
            GradientStop::new(0.0, color(top, 1.0)),
            GradientStop::new(1.0, color(bottom, 1.0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    );
    Paint {
        shader: shader.unwrap_or(Shader::SolidColor(color(top, 1.0))),
        ..Paint::default()
    }
}

fn shape(points: &[(f32, f32)]) -> Option<Path> {
    lines((0.0, 0.0), &[points]).pop().flatten()
}

impl Drawing {
    fn fill(&mut self, path: Option<Path>, tones: [Rgba; 2]) {
        if let Some(path) = path {
            let paint = washed(&path, tones);
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, self.place, None);
        }
    }

    fn stroke(&mut self, path: Option<Path>, width: f32, paint: &Paint) {
        if let Some(path) = path {
            let stroke = Stroke {
                width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, paint, &stroke, self.place, None);
        }
    }

    fn cast(&mut self, path: Option<Path>, opacity: f32, (x, y): (f32, f32)) {
        if let Some(path) = path {
            let place = self.place.pre_translate(x, y);
            let paint = solid(BLACK, opacity);
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, place, None);
        }
    }

    fn shadow(&mut self, path: Option<Path>) {
        let widths = if self.small { &SHADOW[..1] } else { &SHADOW };
        let at = self.place;
        self.place = at.pre_translate(0.0, if self.small { 0.3 } else { 1.0 });
        for width in widths {
            self.stroke(path.clone(), *width, &solid(BLACK, SHADE));
        }
        self.place = at;
    }

    fn folder(&mut self, body: Rgba, glyph: Option<Icon>) {
        let folder = &FOLDERS[usize::from(self.small)];
        let [x, y, width, height] = folder.frame;
        let (top, height) = (y + folder.front, height - folder.front);
        let front = outline([x, top, width, height], folder.round);
        let inner = outline([x, top + 1.0, width, height - 2.0], folder.round);
        let (light, dark) = (shade(body, WHITE, 0.2), deep(body, 0.08));
        self.shadow(back(folder));
        self.shadow(front.clone());
        self.fill(back(folder), [deep(body, 0.3), deep(body, 0.42)]);
        self.cast(front.clone(), 0.1, (0.0, -1.0));
        self.fill(front, [shade(body, WHITE, 0.6), deep(body, 0.26)]);
        self.fill(inner, [light, dark]);
        if let Some(glyph) = glyph {
            let carved = clear(deep(body, 0.5), shade(light, dark, 0.5), LEAST_CARVED);
            let (scale, thick) = if self.small { (0.5, 2.2) } else { (1.35, 1.6) };
            let (x, y) = (x + width / 2.0, top + height / 2.0);
            for (paint, drop) in [(solid(WHITE, 0.38), 0.9), (solid(carved, 1.0), 0.0)] {
                let place = Transform::from_scale(scale, scale).post_translate(x, y + drop);
                self.place = place.post_concat(self.whole);
                for path in icon_paths(glyph, (0.0, 0.0)) {
                    self.stroke(path, thick, &paint);
                }
            }
        }
    }

    fn leaf(&mut self, [top, bottom]: [Rgba; 2], ink: Rgba, family: Family) {
        let leaf = &LEAVES[usize::from(self.small)];
        self.shadow(edge(leaf));
        self.fill(edge(leaf), [top, bottom]);
        self.stroke(edge(leaf), 0.5, &solid(BLACK, 0.12));
        self.cast(fold(leaf), 0.1, (-0.8, 0.9));
        self.fill(
            fold(leaf),
            [0.06, 0.16].map(|share| shade(bottom, BLACK, share)),
        );
        let place = if self.small {
            Transform::from_scale(0.38, 0.38).post_translate(11.0, 12.5)
        } else {
            Transform::from_translate(36.0, 33.0)
        };
        self.place = place.post_concat(self.whole);
        self.content(family, ink, shade(top, bottom, 0.4));
    }

    fn content(&mut self, family: Family, ink: Rgba, paper: Rgba) {
        let tones = [shade(ink, WHITE, 0.18), ink];
        let soft = [shade(paper, shade(ink, GREY, 0.6), 0.55); 2];
        match family {
            Family::Words | Family::Page => {
                for (row, width) in [28.0, 25.0, 28.0, 17.0].into_iter().enumerate() {
                    let up = row as f32 * 6.0 - 10.0;
                    if family == Family::Page && row == 0 {
                        self.fill(outline([-14.0, up - 2.0, 17.0, 4.4], 1.6), tones);
                    } else {
                        self.fill(outline([-14.0, up, width, 2.0], 1.0), soft);
                    }
                }
            }
            Family::Code => {
                for points in [
                    &[(-7.0, -7.5), (-14.0, 0.0), (-7.0, 7.5)][..],
                    &[(7.0, -7.5), (14.0, 0.0), (7.0, 7.5)],
                    &[(2.6, -10.0), (-2.6, 10.0)],
                ] {
                    self.stroke(shape(points), 3.0, &solid(ink, 1.0));
                }
            }
            Family::Picture => {
                let hills = [
                    (-12.0, 9.0),
                    (-5.0, -1.0),
                    (0.5, 5.5),
                    (4.0, 2.0),
                    (12.0, 9.0),
                ];
                self.fill(outline([-15.0, -11.0, 30.0, 23.0], 3.5), tones);
                self.fill(circle((7.0, -4.5), 2.8), [paper; 2]);
                self.fill(shape(&hills), [paper; 2]);
            }
            Family::Sound => {
                let stems = [
                    (-4.0, 9.0),
                    (-4.0, -10.0),
                    (11.0, -13.0),
                    (11.0, 6.0),
                    (8.6, 6.0),
                    (8.6, -7.0),
                    (-1.6, -5.0),
                    (-1.6, 9.0),
                ];
                self.fill(shape(&stems), tones);
                self.fill(circle((-6.0, 9.0), 4.4), [ink; 2]);
                self.fill(circle((6.6, 6.0), 4.4), [ink; 2]);
            }
            Family::Film => {
                let play = [(-4.0, -6.0), (6.5, 0.0), (-4.0, 6.0)];
                self.fill(outline([-15.0, -11.0, 30.0, 22.0], 4.0), tones);
                self.fill(shape(&play), [paper; 2]);
            }
            Family::Pack => {
                for tooth in 0..8 {
                    let (side, up) = ((tooth % 2) as f32 * 4.0 - 4.0, tooth as f32 * 3.0 - 29.0);
                    self.fill(outline([side, up, 4.0, 3.0], 0.6), soft);
                }
                self.fill(outline([-4.5, -5.0, 9.0, 8.0], 2.0), tones);
                self.fill(outline([-2.8, 3.0, 5.6, 11.0], 2.4), tones);
                self.fill(outline([-1.2, 8.4, 2.4, 3.4], 1.2), [paper; 2]);
            }
            Family::Folder(_) | Family::Plain => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DEFAULT, READY, contrast};

    #[test]
    fn symbols_are_made_once_until_the_theme_changes() {
        let mut symbols = Symbols::default();
        let theme = DEFAULT.theme();
        symbols.wear(&theme);
        symbols.make(Family::Sound, &[Scale::Tile]);
        let id = |symbols: &Symbols| {
            let made = symbols.made.get(&(Family::Sound, Scale::Tile));
            made.map(|made| made.id)
        };
        let first = id(&symbols);
        assert!(first.is_some());
        symbols.wear(&theme);
        symbols.make(Family::Sound, &[Scale::Tile]);
        assert_eq!(id(&symbols), first);
        symbols.wear(&Theme {
            accent: [1, 2, 3, 255],
            ..theme
        });
        assert_eq!(id(&symbols), None);
    }

    #[test]
    fn every_symbol_is_drawn_in_every_size_with_its_own_color() {
        let mut symbols = Symbols::default();
        symbols.wear(&DEFAULT.theme());
        let families = [
            Family::Folder(None),
            Family::Folder(Some(Icon::Arrival)),
            Family::Picture,
            Family::Sound,
            Family::Film,
            Family::Words,
            Family::Code,
            Family::Page,
            Family::Pack,
            Family::Plain,
        ];
        for family in families {
            symbols.make(family, &[Scale::Row, Scale::Tile, Scale::Show]);
            for (scale, side) in [(Scale::Row, 22), (Scale::Tile, 72), (Scale::Show, 112)] {
                let image = &symbols.made[&(family, scale)].image;
                assert_eq!((image.width, image.height), (side, side));
                assert_eq!(image.pixels[0][3], 0);
                assert_eq!(image.pixels[side * side / 2 + side / 2][3], 255);
            }
        }
        let ink = |family| ink(symbols.worn[0], family);
        assert_ne!(ink(Family::Sound), ink(Family::Film));
    }

    #[test]
    fn no_accent_makes_an_icon_glow() {
        let loud = [[0, 255, 0], [255, 0, 255], [0, 255, 255], [40, 60, 255]];
        let ready = READY.iter().map(|(_, [accent, ..])| *accent);
        for [r, g, b] in ready.chain(loud) {
            let worn = [[r, g, b, 255], DEFAULT.theme().title_active];
            for family in [Family::Folder(None), Family::Code, Family::Pack] {
                for scale in [Scale::Row, Scale::Tile] {
                    let image = draw(family, scale, worn).unwrap();
                    let whole = image.pixels.iter().filter(|pixel| pixel[3] == 255);
                    let strongest = whole
                        .map(|[b, g, r, _]| Tone::of([*r, *g, *b]).strength)
                        .fold(0.0, f32::max);
                    assert!(strongest < CALM + 0.02, "{r} {g} {b}: {strongest}");
                }
            }
        }
    }

    #[test]
    fn nothing_is_lost_on_what_lies_under_it() {
        let least = |one: Rgba, other: Rgba| {
            let [one, other] = [one, other].map(|[r, g, b, _]| [r, g, b]);
            contrast(one, other)
        };
        let grey = |level: u8| [level, level, level, 255];
        for level in (0..=255).step_by(15) {
            for accent in [grey(level), [level, 255 - level, level / 2, 255]] {
                for family in [Family::Sound, Family::Film, Family::Code, Family::Pack] {
                    for paper in sheet(accent) {
                        let distance = least(ink(accent, family), paper);
                        assert!(distance >= LEAST_CONTRAST, "{accent:?} {distance}");
                    }
                }
                for base in [grey(0), grey(18), grey(128), grey(246), accent] {
                    let image = draw(Family::Folder(None), Scale::Tile, [accent, base]).unwrap();
                    let [b, g, r, a] = image.pixels[42 * image.width + 36];
                    let distance = least([r, g, b, a], base);
                    assert!(distance >= 1.3, "{accent:?} on {base:?} {distance}");
                }
            }
        }
    }
}
