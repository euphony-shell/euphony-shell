use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use tiny_skia::{Path, Transform};

use crate::{
    canvas::{Area, Canvas, is_empty, overlap, path_area, turned_bounds},
    config::Rgba,
    glass::{Cut, Pane, pane},
    image::Picture,
    text::{Line, Style, Text},
    theme::theme,
};

pub type Frame = [f32; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    print: u64,
    area: Area,
}

#[derive(Default)]
pub struct Lines(HashMap<u64, (Rc<Line>, bool)>);

pub enum Target<'a, 'b> {
    Marks(&'a mut Vec<Mark>),
    Canvas(&'a mut Canvas<'b>),
}

pub struct Sheet<'a, 'b> {
    target: Target<'a, 'b>,
    text: &'a mut Text,
    lines: &'a mut Lines,
    limits: Area,
    pub hidden: Area,
    pub shift: (f32, f32),
    pub opacity: f32,
    pub panes: Vec<Pane>,
}

fn print(look: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    look.hash(&mut hasher);
    hasher.finish()
}

fn whole([x, y, width, height]: Frame) -> Area {
    [
        x.floor() as i32,
        y.floor() as i32,
        (x + width).ceil() as i32,
        (y + height).ceil() as i32,
    ]
}

pub fn join(one: Area, other: Area) -> Area {
    if is_empty(one) {
        return other;
    }
    if is_empty(other) {
        return one;
    }
    [
        one[0].min(other[0]),
        one[1].min(other[1]),
        one[2].max(other[2]),
        one[3].max(other[3]),
    ]
}

pub fn difference(old: &[Mark], new: &[Mark]) -> Area {
    let (mut old, mut new) = (old.iter().peekable(), new.iter().peekable());
    let mut area = [0; 4];
    loop {
        let changed = match (old.peek(), new.peek()) {
            (Some(one), Some(other)) if one == other => {
                old.next();
                new.next();
                continue;
            }
            (Some(one), Some(other)) if one < other => old.next(),
            (_, Some(_)) => new.next(),
            (Some(_), None) => old.next(),
            (None, None) => return area,
        };
        area = join(area, changed.map_or([0; 4], |mark| mark.area));
    }
}

impl Lines {
    fn shape(&mut self, text: &mut Text, words: &str, style: Style, room: f32) -> (u64, Rc<Line>) {
        let key = print((words, style.size.to_bits(), style.weight.0));
        let whole = self.line(key, || text.line(words, style));
        if whole.width <= room {
            return (key, whole);
        }
        let key = print((key, room.to_bits()));
        let cut = self.line(key, || {
            let cut = text.wrap(words, style, room, 1).concat();
            text.line(&cut, style)
        });
        (key, cut)
    }

    fn line(&mut self, key: u64, make: impl FnOnce() -> Line) -> Rc<Line> {
        let line = self.0.entry(key);
        let (line, used) = line.or_insert_with(|| (Rc::new(make()), true));
        *used = true;
        line.clone()
    }

    pub fn tidy(&mut self) {
        self.0.retain(|_, (_, used)| std::mem::take(used));
    }
}

impl<'a, 'b> Sheet<'a, 'b> {
    pub fn new(
        target: Target<'a, 'b>,
        text: &'a mut Text,
        lines: &'a mut Lines,
        (width, height): (u32, u32),
    ) -> Self {
        Self {
            target,
            text,
            lines,
            limits: [0, 0, width as i32, height as i32],
            hidden: [0; 4],
            shift: (0.0, 0.0),
            opacity: 1.0,
            panes: Vec::new(),
        }
    }

    pub fn glaze(&mut self, frame: Frame, radius: f32, cut: Cut) {
        if self.opacity > 0.0 {
            let pane = pane(self.moved(frame), radius);
            self.panes.push(Pane { cut, ..pane });
        }
    }

    pub fn within(&mut self, frame: Frame, draw: impl FnOnce(&mut Self)) {
        let before = self.limits;
        self.limits = overlap(before, whole(self.moved(frame)));
        draw(self);
        self.limits = before;
    }

    fn moved(&self, [x, y, width, height]: Frame) -> Frame {
        [x + self.shift.0, y + self.shift.1, width, height]
    }

    fn put(&mut self, area: Area, look: impl Hash, paint: impl FnOnce(&mut Canvas, &mut Text)) {
        let area = overlap(area, self.limits);
        if is_empty(area) || overlap(area, self.hidden) == area {
            return;
        }
        match &mut self.target {
            Target::Marks(marks) => marks.push(Mark {
                print: print(look),
                area,
            }),
            Target::Canvas(canvas) => {
                let before = canvas.clip_area();
                let seen = overlap(self.limits, whole_edges(before));
                let seen = overlap(seen, area);
                if !is_empty(seen) {
                    canvas.clip(seen.map(|edge| edge as f32));
                    paint(canvas, self.text);
                    canvas.clip(before);
                }
            }
        }
    }

    pub fn panel(&mut self, frame: Frame, radius: f32, color: Rgba, opacity: f32) {
        let (frame, opacity) = (self.moved(frame), opacity * self.opacity);
        if opacity > 0.0 {
            let numbers = [frame[0], frame[1], frame[2], frame[3], radius, opacity];
            let look = (0_u8, numbers.map(f32::to_bits), color);
            self.put(whole(frame), look, |canvas, _| {
                canvas.panel(frame, radius, color, opacity);
            });
        }
    }

    pub fn ground(&mut self, [x, y, width, height]: Frame, side: f32, color: Rgba) {
        let glass = theme().glass;
        let [r, g, b, _] = color;
        let side = side.round().clamp(0.0, width);
        let parts = [
            ([x, y, side, height], glass.veil),
            ([x + side, y, width - side, height], glass.sheer),
        ];
        for (frame, veil) in parts.into_iter().filter(|(frame, _)| frame[2] > 0.0) {
            let color = [r, g, b, (veil * 255.0).round() as u8];
            let look = (8_u8, frame.map(f32::to_bits), color);
            self.put(whole(frame), look, |canvas, _| {
                canvas.wipe();
                canvas.panel(frame, 0.0, color, 1.0);
            });
        }
    }

    pub fn cast(&mut self, frame: Frame, radius: f32, (down, reach): (f32, f32), strength: f32) {
        let (frame, strength) = (self.moved(frame), strength * self.opacity);
        if strength > 0.0 {
            let [x, y, width, height] = frame;
            let around = [x - reach, y + down - reach];
            let around = [
                around[0],
                around[1],
                width + reach * 2.0,
                height + reach * 2.0,
            ];
            let numbers = [x, y, width, height, radius, down, reach, strength];
            let look = (5_u8, numbers.map(f32::to_bits));
            self.put(whole(around), look, |canvas, _| {
                canvas.cast(frame, radius, (down, reach), strength);
            });
        }
    }

    pub fn strip(&mut self, frame: Frame, radius: f32, inset: f32, stops: &[Rgba]) {
        let frame = self.moved(frame);
        let numbers = [frame[0], frame[1], frame[2], frame[3], radius, inset];
        let look = (3_u8, numbers.map(f32::to_bits), stops);
        self.put(whole(frame), look, |canvas, _| {
            canvas.strip(frame, radius, inset, stops);
        });
    }

    pub fn picture(&mut self, picture: &Picture, frame: Frame, radius: f32, opacity: f32) {
        let (frame, opacity) = (self.moved(frame), opacity * self.opacity);
        if opacity > 0.0 {
            let numbers = [frame[0], frame[1], frame[2], frame[3], radius, opacity];
            let look = (4_u8, numbers.map(f32::to_bits), picture.id);
            self.put(whole(frame), look, |canvas, _| {
                canvas.image(&picture.image, frame, radius, opacity);
            });
        }
    }

    pub fn picture_turned(&mut self, picture: &Picture, frame: Frame, turn: f32, opacity: f32) {
        let (frame, opacity) = (self.moved(frame), opacity * self.opacity);
        if opacity > 0.0 {
            let numbers = [frame[0], frame[1], frame[2], frame[3], turn, opacity];
            let look = (6_u8, numbers.map(f32::to_bits), picture.id);
            self.put(whole(turned_bounds(frame, turn)), look, |canvas, _| {
                canvas.image_turned(&picture.image, frame, (3.0, turn), opacity);
            });
        }
    }

    pub fn stamp(&mut self, frame: Frame, look: u64, paint: impl FnOnce(&mut Canvas, Frame, f32)) {
        let (frame, opacity) = (self.moved(frame), self.opacity);
        if opacity > 0.0 {
            let numbers = [frame[0], frame[1], frame[2], frame[3], opacity];
            let look = (7_u8, numbers.map(f32::to_bits), look);
            self.put(whole(frame), look, |canvas, _| {
                paint(canvas, frame, opacity)
            });
        }
    }

    pub fn text(&mut self, words: &str, place: (f32, f32), style: Style, opacity: f32) {
        self.text_within(words, place, style, f32::INFINITY, opacity);
    }

    pub fn text_within(
        &mut self,
        words: &str,
        (x, middle): (f32, f32),
        style: Style,
        room: f32,
        opacity: f32,
    ) {
        let opacity = opacity * self.opacity;
        if opacity <= 0.0 || words.is_empty() {
            return;
        }
        let place = (x + self.shift.0, middle + self.shift.1);
        let (key, line) = self.lines.shape(self.text, words, style, room);
        let left = line.left(place.0, style.align);
        let area = whole([
            left - style.size / 2.0,
            place.1 - style.size,
            line.width + style.size,
            style.size * 2.0,
        ]);
        let numbers = [left, place.1, opacity].map(f32::to_bits);
        self.put(area, (1_u8, key, numbers, style.color), |canvas, text| {
            text.paint(canvas, &line, place, style, opacity);
        });
    }

    pub fn width(&mut self, words: &str, style: Style) -> f32 {
        let (_, line) = self.lines.shape(self.text, words, style, f32::INFINITY);
        line.width
    }

    pub fn path(&mut self, path: Option<Path>, width: Option<f32>, color: Rgba, opacity: f32) {
        let opacity = opacity * self.opacity;
        let place = Transform::from_translate(self.shift.0, self.shift.1);
        let Some(path) = path.and_then(|path| path.transform(place)) else {
            return;
        };
        if opacity > 0.0 {
            let points: Vec<[u32; 2]> = path
                .points()
                .iter()
                .map(|point| [point.x.to_bits(), point.y.to_bits()])
                .collect();
            let line = [width.unwrap_or(0.0), opacity].map(f32::to_bits);
            let look = (2_u8, points, line, color);
            self.put(path_area(&path, width), look, |canvas, _| {
                canvas.path_inside(&path, width, color, opacity);
            });
        }
    }
}

fn whole_edges(edges: [f32; 4]) -> Area {
    edges.map(|edge| edge as i32)
}

#[cfg(test)]
mod tests {
    use cosmic_text::Weight;

    use super::*;
    use crate::{canvas::star, text::Align};

    const SIZE: (u32, u32) = (160, 90);

    struct Desk {
        text: Text,
        lines: Lines,
        marks: Vec<Mark>,
        pixels: Vec<u8>,
    }

    fn scene(sheet: &mut Sheet, at: f32) {
        sheet.panel([0.0, 0.0, 160.0, 90.0], 0.0, [20, 20, 30, 255], 1.0);
        sheet.panel([10.0, 10.0, 60.0, 30.0], 8.0, [60, 60, 70, 255], 1.0);
        let style = Style {
            size: 14.0,
            weight: Weight::MEDIUM,
            color: [240, 240, 240, 255],
            align: Align::Start,
            floating: false,
        };
        sheet.text("Still words", (14.0, 24.0), style, 1.0);
        sheet.within([80.0, 0.0, 70.0, 60.0], |sheet| {
            sheet.opacity = 0.7;
            sheet.panel([75.0, at, 50.0, 20.0], 5.0, [200, 90, 90, 255], 1.0);
            let star = star((120.0, at + 5.0), 9.0, at / 9.0);
            sheet.path(star, None, [90, 200, 90, 255], 1.0);
            sheet.text("Moving", (100.0, at + 12.0), style, 1.0);
            sheet.opacity = 1.0;
        });
    }

    impl Desk {
        fn new() -> Self {
            Self {
                text: Text::new().unwrap(),
                lines: Lines::default(),
                marks: Vec::new(),
                pixels: vec![0; (SIZE.0 * SIZE.1 * 4) as usize],
            }
        }

        fn show(&mut self, at: f32) -> Area {
            let mut marks = Vec::new();
            let target = Target::Marks(&mut marks);
            scene(
                &mut Sheet::new(target, &mut self.text, &mut self.lines, SIZE),
                at,
            );
            self.lines.tidy();
            marks.sort_unstable();
            let changed = difference(&self.marks, &marks);
            self.marks = marks;
            let mut touched = Vec::new();
            let mut canvas = Canvas::new(&mut self.pixels, SIZE.0, SIZE.1, &mut touched).unwrap();
            canvas.clip(changed.map(|edge| edge as f32));
            let target = Target::Canvas(&mut canvas);
            scene(
                &mut Sheet::new(target, &mut self.text, &mut self.lines, SIZE),
                at,
            );
            changed
        }
    }

    #[test]
    fn repainting_only_the_changes_looks_like_painting_everything() {
        let mut desk = Desk::new();
        assert_eq!(desk.show(3.0), [0, 0, 160, 90]);
        assert!(is_empty(desk.show(3.0)));
        for step in 0..40 {
            let at = 3.0 + step as f32 * 1.7;
            let changed = desk.show(at);
            let small = is_empty(changed) || changed[0] >= 80;
            assert!(step == 0 || small, "{changed:?}");
            let mut fresh = Desk::new();
            fresh.show(at);
            let near = |(one, other): (&u8, &u8)| one.abs_diff(*other) <= 2;
            assert!(desk.pixels.iter().zip(&fresh.pixels).all(near), "{step}");
        }
    }

    #[test]
    fn what_lies_under_a_solid_card_is_left_out() {
        let (mut text, mut lines) = (Text::new().unwrap(), Lines::default());
        let mut marks = |hidden: Area| {
            let mut marks = Vec::new();
            let target = Target::Marks(&mut marks);
            let mut sheet = Sheet::new(target, &mut text, &mut lines, SIZE);
            sheet.hidden = hidden;
            sheet.panel([20.0, 20.0, 40.0, 30.0], 4.0, [9; 4], 1.0);
            sheet.panel([50.0, 20.0, 40.0, 30.0], 4.0, [9; 4], 1.0);
            marks.len()
        };
        assert_eq!(marks([0; 4]), 2);
        assert_eq!(marks([20, 20, 60, 50]), 1);
        assert_eq!(marks([21, 20, 90, 50]), 1);
        assert_eq!(marks([0, 0, 160, 90]), 0);
    }

    #[test]
    fn what_leaves_the_sheet_is_a_change_too() {
        let mark = |print, left| Mark {
            print,
            area: [left, 0, left + 10, 10],
        };
        let old = [mark(1, 0), mark(2, 50), mark(2, 50), mark(9, 20)];
        assert_eq!(difference(&old, &old), [0; 4]);
        assert_eq!(difference(&old, &old[..3]), [20, 0, 30, 10]);
        assert_eq!(difference(&old[..2], &old[..3]), [50, 0, 60, 10]);
        assert_eq!(difference(&[], &old), [0, 0, 60, 10]);
    }

    #[test]
    fn long_words_are_cut_to_their_room() {
        let (mut text, mut lines) = (Text::new().unwrap(), Lines::default());
        let style = Style {
            size: 13.0,
            weight: Weight::MEDIUM,
            color: [255; 4],
            align: Align::Start,
            floating: false,
        };
        let words = "libc6, libdrm2, libinput10, libwayland-client0, mesa";
        let (_, whole) = lines.shape(&mut text, words, style, f32::INFINITY);
        let (_, cut) = lines.shape(&mut text, words, style, 120.0);
        assert!(whole.width > 200.0 && cut.width <= 130.0 && cut.width > 60.0);
    }
}
