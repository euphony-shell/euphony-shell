use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use euphony_ui::{
    canvas::Canvas,
    mono::{Face, Family, Ink, Mono, Stamp},
    theme::{Rgb, ink_on, shade},
};

use crate::{
    boxes,
    cell::{BOLD, Cell, FAINT, HIDDEN, ITALIC, OVERLINE, REVERSE, SPACER, STRUCK, UNDERLINE, WIDE},
    choice::Spot,
    config::{CHOSEN_SHARE, FAINT_SHARE, FOUND_SHARE},
    history::Pools,
    term::{Colors, Shape},
};

const MOST: usize = 4096;
const CURLY: u16 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Caret {
    pub at: usize,
    pub shape: Shape,
}

#[derive(Default)]
pub struct Line {
    pub cells: Vec<Cell>,
    pub start: Spot,
    pub ends: bool,
    pub caret: Option<Caret>,
    pub chosen: Option<(usize, usize)>,
    pub found: Vec<(usize, usize, bool)>,
    pub link: Option<(usize, usize)>,
    pub look: u64,
}

pub struct Tone<'a> {
    pub colors: &'a Colors,
    pub pools: &'a Pools,
    pub awake: f32,
}

pub struct Brush {
    pub mono: Mono,
    known: HashMap<(u32, Face), Rc<[Stamp]>>,
    wave: Stamp,
}

#[derive(Clone, Copy)]
struct Paint {
    ink: Rgb,
    ground: Rgb,
}

fn wave(width: i32, thick: f32) -> Stamp {
    let height = (thick * 3.0).ceil() as i32 + 1;
    let middle = height as f32 / 2.0;
    let swing = middle - thick / 2.0 - 0.3;
    let mut mask = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let turn = (x as f32 + 0.5) / width as f32 * std::f32::consts::TAU;
            let far = (y as f32 + 0.5 - middle - turn.sin() * swing).abs();
            let slope = (turn.cos() * swing * std::f32::consts::TAU / width as f32).hypot(1.0);
            let covered = (thick / 2.0 + 0.5 - far / slope).clamp(0.0, 1.0);
            mask.push((covered * 255.0) as u8);
        }
    }
    Stamp {
        left: 0,
        top: 0,
        width,
        height,
        ink: Ink::Mask(mask),
    }
}

impl Line {
    pub fn seal(&mut self, tone: &Tone, page: u64) {
        let mut hasher = DefaultHasher::new();
        page.hash(&mut hasher);
        self.cells.hash(&mut hasher);
        for cell in self.cells.iter().filter(|cell| cell.pen.extra != 0) {
            tone.pools
                .extras
                .get(u32::from(cell.pen.extra))
                .line
                .hash(&mut hasher);
        }
        for index in self.cells.iter().filter_map(|cell| cell.cluster()) {
            tone.pools.clusters.get(index).hash(&mut hasher);
        }
        (self.chosen, &self.found, self.link, self.caret).hash(&mut hasher);
        if self.caret.is_some() {
            tone.awake.to_bits().hash(&mut hasher);
        }
        self.look = hasher.finish();
    }

    fn paint(&self, at: usize, cell: Cell, tone: &Tone) -> Paint {
        let colors = tone.colors;
        let mut ink = colors.paint(cell.pen.ink, colors.ink);
        let mut ground = colors.paint(cell.pen.ground, colors.ground);
        if cell.has(REVERSE) {
            (ink, ground) = (ground, ink);
        }
        if cell.has(FAINT) {
            ink = shade(ink, ground, FAINT_SHARE);
        }
        let within = |(from, to): (usize, usize)| (from..to).contains(&at);
        let hit = self.found.iter().find(|(from, to, _)| within((*from, *to)));
        if self.chosen.is_some_and(within) {
            ground = shade(ground, colors.cursor, CHOSEN_SHARE);
        } else if let Some((_, _, current)) = hit {
            if *current {
                ground = colors.cursor;
                ink = on(ground);
            } else {
                ground = shade(ground, colors.cursor, FOUND_SHARE);
            }
        }
        Paint { ink, ground }
    }
}

fn on([r, g, b]: Rgb) -> Rgb {
    let [r, g, b, _] = ink_on([r, g, b, 255]);
    [r, g, b]
}

impl Brush {
    pub fn new(size: f32) -> Option<Self> {
        Self::open(None, size)
    }

    pub fn open(family: Option<&Family>, size: f32) -> Option<Self> {
        let mut brush = Self {
            mono: Mono::open(family, size)?,
            known: HashMap::new(),
            wave: wave(1, 1.0),
        };
        brush.resize(size);
        Some(brush)
    }

    pub fn resize(&mut self, size: f32) {
        self.mono.resize(size);
        self.known.clear();
        self.wave = wave(self.mono.cell.0, self.thick());
    }

    pub fn name(&self) -> &str {
        self.mono.name()
    }

    pub fn cell(&self) -> (i32, i32) {
        self.mono.cell
    }

    fn thick(&self) -> f32 {
        (self.mono.size() / 14.0).round().max(1.0)
    }

    fn stamps(&mut self, cell: Cell, face: Face, pools: &Pools) -> Rc<[Stamp]> {
        if let Some(index) = cell.cluster() {
            return self.mono.stamps(pools.clusters.get(index), face);
        }
        let key = (cell.glyph, face);
        if let Some(known) = self.known.get(&key) {
            return known.clone();
        }
        let letter = char::from_u32(cell.glyph).unwrap_or(' ');
        let made: Rc<[Stamp]> = if boxes::draws(letter) {
            let (width, height) = self.mono.cell;
            let ink = Ink::Mask(boxes::mask(letter, (width, height)));
            Rc::new([Stamp {
                left: 0,
                top: 0,
                width,
                height,
                ink,
            }])
        } else {
            self.mono.stamps(letter.encode_utf8(&mut [0; 4]), face)
        };
        if self.known.len() >= MOST {
            self.known.clear();
        }
        self.known.insert(key, made.clone());
        made
    }

    pub fn row(
        &mut self,
        canvas: &mut Canvas,
        (left, top): (i32, i32),
        line: &Line,
        tone: &Tone,
        opacity: f32,
    ) {
        let (width, height) = self.mono.cell;
        let page = tone.colors.ground;
        let block = line.caret.filter(|caret| caret.shape == Shape::Block);
        let mut paints: Vec<Paint> = Vec::with_capacity(line.cells.len());
        for (at, cell) in line.cells.iter().enumerate() {
            let mut paint = line.paint(at, *cell, tone);
            let wide = at > 0 && cell.has(SPACER) && line.cells[at - 1].has(WIDE);
            if block.is_some_and(|caret| caret.at == at || wide && caret.at + 1 == at) {
                let color = tone.colors.cursor;
                paint.ink = shade(paint.ink, on(color), tone.awake);
                paint.ground = shade(paint.ground, color, tone.awake);
            }
            paints.push(paint);
        }
        let spot = |at: usize| left + at as i32 * width;
        let bar = |canvas: &mut Canvas, [x, y, w, h]: [f32; 4], [r, g, b]: Rgb| {
            canvas.panel([x, y, w, h], 0.0, [r, g, b, 255], opacity);
        };
        let mut from = 0;
        for run in paints.chunk_by(|one, other| one.ground == other.ground) {
            if run[0].ground != page {
                let area = [
                    spot(from) as f32,
                    top as f32,
                    (run.len() as i32 * width) as f32,
                    height as f32,
                ];
                bar(canvas, area, run[0].ground);
            }
            from += run.len();
        }
        if let Some((from, to)) = line.chosen.filter(|(_, to)| *to > line.cells.len()) {
            let from = from.max(line.cells.len());
            let color = shade(page, tone.colors.cursor, CHOSEN_SHARE);
            let across = (to - from) as i32 * width;
            let area = [spot(from), top, across, height].map(|edge| edge as f32);
            bar(canvas, area, color);
        }
        let thick = self.thick();
        let base = (top + self.mono.base) as f32;
        let under = (base + thick * 2.0).min((top + height) as f32 - thick);
        for (at, cell) in line.cells.iter().enumerate() {
            let cell = *cell;
            if cell.has(SPACER) {
                continue;
            }
            let ink = paints[at].ink;
            let wide = cell.has(WIDE);
            let across = (width * if wide { 2 } else { 1 }) as f32;
            let x = spot(at);
            if !cell.is_empty() && cell.glyph != 32 && !cell.has(HIDDEN) {
                let face = Face {
                    bold: cell.has(BOLD),
                    italic: cell.has(ITALIC),
                    wide,
                };
                for stamp in self.stamps(cell, face, tone.pools).iter() {
                    let (x, y) = (x + stamp.left, top + stamp.top);
                    let (wide, tall) = (stamp.width, stamp.height);
                    match &stamp.ink {
                        Ink::Mask(mask) => canvas.mask(mask, (x, y, wide, tall), ink, opacity),
                        Ink::Colors(image) => {
                            let area = [x, y, wide, tall].map(|edge| edge as f32);
                            canvas.image(image, area, 0.0, opacity);
                        }
                    }
                }
            }
            let x = x as f32;
            let linked = line.link.is_some_and(|(from, to)| (from..to).contains(&at));
            let kind = (cell.pen.flags & UNDERLINE) >> UNDERLINE.trailing_zeros();
            let kind = if kind == 0 && linked { 1 } else { kind };
            if kind > 0 {
                let extra = tone.pools.extras.get(u32::from(cell.pen.extra));
                let color = tone.colors.paint(extra.line, ink);
                match kind {
                    2 => {
                        let second = under + thick * 2.0;
                        let second = second.min((top + height) as f32 - thick);
                        bar(canvas, [x, second - thick * 2.0, across, thick], color);
                        bar(canvas, [x, second, across, thick], color);
                    }
                    CURLY => {
                        let wave = &self.wave;
                        let y = (under as i32).min(top + height - wave.height);
                        if let Ink::Mask(mask) = &wave.ink {
                            for part in 0..=i32::from(wide) {
                                let place = (x as i32 + part * width, y, wave.width, wave.height);
                                canvas.mask(mask, place, color, opacity);
                            }
                        }
                    }
                    4 | 5 => {
                        let piece = if kind == 4 {
                            thick
                        } else {
                            (width as f32 / 2.0).round()
                        };
                        let mut from = x;
                        while from < x + across {
                            let long = piece.min(x + across - from);
                            bar(canvas, [from, under, long, thick], color);
                            from += if kind == 4 { thick * 2.0 } else { width as f32 };
                        }
                    }
                    _ => bar(canvas, [x, under, across, thick], color),
                }
            }
            if cell.has(STRUCK) {
                let y = (base - self.mono.size() * 0.3).round();
                bar(canvas, [x, y, across, thick], ink);
            }
            if cell.has(OVERLINE) {
                bar(canvas, [x, top as f32, across, thick], ink);
            }
        }
        if let Some(caret) = line.caret {
            self.caret(canvas, (left, top), line, caret, tone, opacity);
        }
    }

    fn caret(
        &self,
        canvas: &mut Canvas,
        (left, top): (i32, i32),
        line: &Line,
        caret: Caret,
        tone: &Tone,
        opacity: f32,
    ) {
        let (width, height) = self.mono.cell;
        let wide = line.cells.get(caret.at).is_some_and(|cell| cell.has(WIDE));
        let across = (width * if wide { 2 } else { 1 }) as f32;
        let (x, y) = ((left + caret.at as i32 * width) as f32, top as f32);
        let height = height as f32;
        let [r, g, b] = tone.colors.cursor;
        let mut bar = |frame: [f32; 4], share: f32| {
            canvas.panel(frame, 0.0, [r, g, b, 255], opacity * share);
        };
        let thick = self.thick();
        match caret.shape {
            Shape::Bar => bar([x, y, thick * 2.0, height], 0.4 + 0.6 * tone.awake),
            Shape::Underline => {
                let y = y + height - thick * 2.0;
                bar([x, y, across, thick * 2.0], 0.4 + 0.6 * tone.awake);
            }
            Shape::Block => {
                let asleep = 1.0 - tone.awake;
                bar([x, y, across, thick], asleep);
                bar([x, y + height - thick, across, thick], asleep);
                bar([x, y + thick, thick, height - thick * 2.0], asleep);
                bar(
                    [x + across - thick, y + thick, thick, height - thick * 2.0],
                    asleep,
                );
            }
        }
    }
}
