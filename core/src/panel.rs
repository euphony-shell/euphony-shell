use std::{sync::mpsc, thread};

use euphony_ui::{
    app::{Key, Point, Turn, Waker},
    form::{Form, Kind, Place},
    mono::{self, Family},
    scroll::Scroll,
    sheet::{Frame, Sheet},
    spring::Spring,
    text::{Align, Weight},
    theme::theme,
    widgets::{Icon, button, holds, icon_sized, lift, lines, style},
};

use crate::{
    config::{FIND_GAP, FONT_SIZES, PANEL_WIDTH},
    settings::{Choices, SHAPES, window},
};

const PAD: f32 = 18.0;
const RADIUS: f32 = 16.0;
const TALL: f32 = 460.0;
const TITLE: f32 = 30.0;
const FONT: f32 = 66.0;
const SIZE: f32 = 146.0;
const CURSOR: f32 = 188.0;
const COLORS: f32 = 258.0;
const RULE: f32 = 288.0;
const OPENS: f32 = 314.0;
const TELLS: f32 = 370.0;
const FOOT: f32 = 426.0;
const ROW: f32 = 30.0;
const STEP: f32 = 30.0;
const SLIDER: f32 = 150.0;
const SAVE: f32 = 116.0;
const RESET: f32 = 70.0;
const SWITCH: (f32, f32) = (44.0, 24.0);
const NAMES: [&str; 3] = ["Block", "Line", "Underline"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Close,
    Before,
    After,
    Smaller,
    Larger,
    Cursor,
    Colors,
    Window,
    Tells,
    Reset,
}

struct Fonts {
    usual: Option<String>,
    all: Vec<Family>,
}

pub struct Panel {
    pub choices: Choices,
    pub font: f32,
    name: String,
    fonts: Fonts,
    found: mpsc::Receiver<Fonts>,
    form: Form<Part>,
    scroll: Scroll,
    open: Spring,
    size: (f32, f32),
    card: Frame,
    unsaved: bool,
    note: Option<String>,
}

fn words_of((width, height): (u32, u32)) -> String {
    format!("{width} × {height}")
}

impl Panel {
    pub fn new(choices: Choices, font: f32, name: &str, wake: &Waker) -> Self {
        let (sender, found) = mpsc::channel();
        let wake = wake.clone();
        thread::spawn(move || {
            let fonts = Fonts {
                usual: mono::usual_name(),
                all: mono::families(),
            };
            if sender.send(fonts).is_ok() {
                wake();
            }
        });
        let mut open = Spring::default();
        open.set_target(1.0);
        Self {
            choices,
            font,
            name: name.to_owned(),
            fonts: Fonts {
                usual: None,
                all: Vec::new(),
            },
            found,
            form: Form::default(),
            scroll: Scroll::default(),
            open,
            size: (0.0, 0.0),
            card: [0.0; 4],
            unsaved: false,
            note: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.target() == 1.0
    }

    pub fn close(&mut self) {
        self.open.set_target(0.0);
    }

    pub fn closed(&self) -> bool {
        self.open.rests_at(false)
    }

    pub fn holds(&self, at: Point) -> bool {
        holds(self.card, at)
    }

    pub fn wears(&mut self, name: &str) {
        name.clone_into(&mut self.name);
    }

    pub fn hear(&mut self) {
        if let Ok(fonts) = self.found.try_recv() {
            self.fonts = fonts;
        }
    }

    pub fn take_unsaved(&mut self) -> bool {
        std::mem::take(&mut self.unsaved)
    }

    pub fn tell(&mut self, note: Option<String>) {
        self.note = note;
    }

    fn place(&self) -> Option<usize> {
        let mut all = self.fonts.all.iter();
        all.position(|family| family.name == self.name)
    }

    fn window(&self) -> (u32, u32) {
        window(self.size)
    }

    pub fn arrange(&mut self, size: (f32, f32)) {
        if self.size != size {
            self.size = size;
            let width = PANEL_WIDTH.min(size.0 - FIND_GAP * 2.0);
            let tall = TALL.min(size.1 - FIND_GAP * 2.0);
            self.card = [size.0 - width - FIND_GAP, FIND_GAP, width, tall];
            self.lay();
            if let Some(chosen) = self.form.focus() {
                self.reveal(chosen);
            }
        }
        let many = self.fonts.all.len() > 1;
        let (font, opens) = (self.font, self.choices.window != self.window());
        let changed = self.choices != Choices::default();
        self.form.open(|part| match part {
            Part::Before | Part::After => many,
            Part::Smaller => font > FONT_SIZES.0,
            Part::Larger => font < FONT_SIZES.1,
            Part::Window => opens,
            Part::Reset => changed,
            Part::Close | Part::Cursor | Part::Colors | Part::Tells => true,
        });
    }

    fn lay(&mut self) {
        let [x, y, width, tall] = self.card;
        let (left, right) = (x + PAD, x + width - PAD);
        let place = |left: f32, middle: f32, width: f32, tall: f32| {
            let frame = [left, y + middle - tall / 2.0, width, tall];
            Place::new(frame, tall / 2.0)
        };
        let step = |left: f32, middle: f32| place(left, middle, STEP, STEP);
        let first = self.size.0 > 0.0 && self.form.frame(Part::Close).is_none();
        self.form.lay(vec![
            (Part::Close, Kind::Drawn, step(right - STEP + 6.0, TITLE)),
            (Part::Before, Kind::Drawn, step(left, FONT + 34.0)),
            (Part::After, Kind::Drawn, step(right - STEP, FONT + 34.0)),
            (Part::Smaller, Kind::Drawn, step(right - 104.0, SIZE)),
            (Part::Larger, Kind::Drawn, step(right - STEP, SIZE)),
            (
                Part::Cursor,
                Kind::Choice(&NAMES),
                place(left, CURSOR + 32.0, width - PAD * 2.0, ROW),
            ),
            (
                Part::Colors,
                Kind::Slider { step: 0.05 },
                place(right - SLIDER, COLORS, SLIDER, 24.0),
            ),
            (
                Part::Window,
                Kind::Button("Use this size"),
                place(right - SAVE, OPENS + 9.0, SAVE, ROW),
            ),
            (
                Part::Tells,
                Kind::Switch,
                place(right - SWITCH.0, TELLS + 9.0, SWITCH.0, SWITCH.1),
            ),
            (
                Part::Reset,
                Kind::Button("Reset"),
                place(right - RESET, FOOT + 4.0, RESET, ROW),
            ),
        ]);
        if first {
            self.form.start(Part::Cursor, self.cursor());
            self.form.start(Part::Colors, self.lively());
            let tells = f32::from(self.choices.tells);
            self.form.start(Part::Tells, tells);
        }
        self.scroll.fit(TALL, tall);
        self.form.scrolled(self.scroll.offset());
    }

    fn cursor(&self) -> f32 {
        let mut shapes = SHAPES.iter();
        let place = shapes.position(|(_, shape)| *shape == self.choices.shape);
        place.unwrap_or(0) as f32
    }

    fn lively(&self) -> f32 {
        f32::from(self.choices.lively) / 100.0
    }

    fn reveal(&mut self, part: Part) {
        if let Some([_, y, _, tall]) = self.form.frame(part) {
            let top = y - self.card[1];
            self.scroll.reveal(top, top + tall);
        }
    }

    fn turn_font(&mut self, forward: bool) {
        let count = self.fonts.all.len();
        let next = match (self.place(), forward) {
            _ if count == 0 => return,
            (Some(place), true) => (place + 1) % count,
            (Some(place), false) => (place + count - 1) % count,
            (None, _) => 0,
        };
        let family = self.fonts.all[next].clone();
        let usual = self.fonts.usual.as_ref() == Some(&family.name);
        self.choices.font = (!usual).then_some(family);
    }

    fn grow(&mut self, by: f32) {
        self.font = (self.font + by).clamp(FONT_SIZES.0, FONT_SIZES.1);
        self.choices.size = self.font;
    }

    fn act(&mut self, did: Option<(Part, f32)>) {
        let Some((part, value)) = did else {
            return;
        };
        let before = self.choices.clone();
        match part {
            Part::Close => self.close(),
            Part::Before => self.turn_font(false),
            Part::After => self.turn_font(true),
            Part::Smaller => self.grow(-1.0),
            Part::Larger => self.grow(1.0),
            Part::Cursor => self.choices.shape = SHAPES[value as usize].1,
            Part::Colors => self.choices.lively = (value * 100.0).round() as u8,
            Part::Window => self.choices.window = self.window(),
            Part::Tells => self.choices.tells = value > 0.5,
            Part::Reset => {
                self.choices = Choices::default();
                self.font = self.choices.size;
                self.form.set(Part::Cursor, self.cursor());
                self.form.set(Part::Colors, self.lively());
                let tells = f32::from(self.choices.tells);
                self.form.set(Part::Tells, tells);
            }
        }
        self.unsaved |= self.choices != before;
    }

    fn over(&self, at: Option<Point>) -> Option<Point> {
        at.filter(|at| self.holds(*at))
    }

    pub fn point(&mut self, at: Option<Point>) {
        if self.form.held().is_some()
            && let Some(at) = at
        {
            let did = self.form.drag(at);
            self.act(did);
        } else {
            self.form.point(self.over(at));
        }
    }

    pub fn press(&mut self, at: Point) {
        if self.holds(at) {
            let did = self.form.press(at);
            self.act(did);
        } else {
            self.close();
        }
    }

    pub fn release(&mut self) {
        self.form.release();
    }

    pub fn is_held(&self) -> bool {
        self.form.held().is_some()
    }

    pub fn turn(&mut self, turn: Turn) {
        self.scroll.turn(turn);
    }

    pub fn key(&mut self, key: Key) {
        let next = match key {
            Key::Close => return self.close(),
            Key::Next | Key::Down => self.form.advance(true, |_| true),
            Key::Previous | Key::Up => self.form.advance(false, |_| true),
            Key::Left | Key::Right => {
                let slides = matches!(self.form.focus(), Some(Part::Cursor | Part::Colors));
                if slides {
                    let did = self.form.adjust(key == Key::Right);
                    return self.act(did);
                }
                let next = self.form.toward(key);
                if let Some(next) = next {
                    self.form.focus_on(next);
                }
                next
            }
            Key::Press | Key::Space => {
                let did = self.form.push();
                return self.act(did);
            }
            _ => None,
        };
        if let Some(next) = next {
            self.reveal(next);
        }
    }

    pub fn step(&mut self, elapsed: f32) {
        self.open.step(elapsed);
        self.scroll.step(elapsed);
        self.form.scrolled(self.scroll.offset());
        self.form.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.open.settled() && self.scroll.settled() && self.form.settled()
    }

    fn draw_round(&self, sheet: &mut Sheet, part: Part) {
        let Some(frame) = self.form.frame(part) else {
            return;
        };
        let theme = theme();
        let opacity = 0.35 + 0.65 * self.form.ready(part);
        let heat = self.form.heat(part) + self.form.depth(part);
        let rest = if part == Part::Close { 0.0 } else { 0.08 };
        let [x, y, width, height] = frame;
        sheet.panel(
            frame,
            height / 2.0,
            theme.text,
            (rest + 0.07 * heat) * opacity,
        );
        let center = (x + width / 2.0, y + height / 2.0);
        let icon = match part {
            Part::Before => Icon::Before,
            Part::After => Icon::After,
            Part::Larger => Icon::Plus,
            Part::Close => Icon::Halt,
            _ => {
                for path in lines(center, &[&[(-4.5, 0.0), (4.5, 0.0)]]) {
                    sheet.path(path, Some(1.5), theme.text, opacity);
                }
                return;
            }
        };
        icon_sized(sheet, icon, center, 1.0, (theme.text, opacity));
    }

    fn draw_rows(&self, sheet: &mut Sheet) {
        let theme = theme();
        let [x, y, width, _] = self.card;
        let (left, right) = (x + PAD, x + width - PAD);
        let title = style(15.0, Weight::SEMIBOLD, theme.text, Align::Start);
        let label = style(13.0, Weight::MEDIUM, theme.text, Align::Start);
        let quiet = style(12.0, Weight::MEDIUM, theme.muted, Align::Start);
        let middle = style(13.0, Weight::SEMIBOLD, theme.text, Align::Center);
        sheet.text("Core settings", (left, y + TITLE), title, 1.0);
        sheet.text("Font", (left, y + FONT), label, 1.0);
        if let Some(place) = self.place() {
            let words = format!("{} of {}", place + 1, self.fonts.all.len());
            let look = style(12.0, Weight::MEDIUM, theme.muted, Align::End);
            sheet.text(&words, (right, y + FONT), look, 1.0);
        }
        let room = width - PAD * 2.0 - (STEP + 8.0) * 2.0;
        let taken = sheet.width(&self.name, middle).min(room);
        let start = left + STEP + 8.0 + (room - taken) / 2.0;
        let look = style(13.0, Weight::SEMIBOLD, theme.text, Align::Start);
        sheet.text_within(&self.name, (start, y + FONT + 34.0), look, room, 1.0);
        sheet.text("Font size", (left, y + SIZE), label, 1.0);
        let size = format!("{}", self.font);
        sheet.text(&size, (right - 52.0, y + SIZE), middle, 1.0);
        sheet.text("Cursor", (left, y + CURSOR), label, 1.0);
        sheet.text("Color strength", (left, y + COLORS), label, 1.0);
        let rule = [left, y + RULE, width - PAD * 2.0, 1.0];
        sheet.panel(rule, 0.0, theme.text, 0.1);
        sheet.text("New windows open at", (left, y + OPENS), label, 1.0);
        let opens = words_of(self.choices.window);
        sheet.text(&opens, (left, y + OPENS + 19.0), quiet, 1.0);
        sheet.text(
            "Tell when a long command ends",
            (left, y + TELLS),
            label,
            1.0,
        );
        let when = "Only while you are in another window";
        sheet.text(when, (left, y + TELLS + 19.0), quiet, 1.0);
        for part in [
            Part::Close,
            Part::Before,
            Part::After,
            Part::Smaller,
            Part::Larger,
        ] {
            self.draw_round(sheet, part);
        }
        self.form.draw(sheet, Part::Cursor, theme.card, 1.0);
        self.form.draw(sheet, Part::Colors, theme.card, 1.0);
        self.form.draw(sheet, Part::Tells, theme.card, 1.0);
        for (part, words) in [(Part::Window, "Use this size"), (Part::Reset, "Reset")] {
            if let Some(frame) = self.form.frame(part) {
                let opacity = 0.35 + 0.65 * self.form.ready(part);
                button(sheet, frame, words, self.form.heat(part), opacity);
            }
        }
        let note = self.note.as_deref().unwrap_or("Saved as you change them");
        let room = width - PAD * 2.0 - RESET - 10.0;
        sheet.text_within(note, (left, y + FOOT + 4.0), quiet, room, 1.0);
    }

    pub fn draw(&self, sheet: &mut Sheet) {
        let open = self.open.value.clamp(0.0, 1.0);
        let before = (sheet.opacity, sheet.shift);
        sheet.opacity *= open;
        sheet.shift.1 -= ((1.0 - open) * FIND_GAP).round();
        lift(sheet, self.card, RADIUS, 1.0);
        let [x, y, width, tall] = self.card;
        let inside = [x + 1.0, y + 1.0, width - 2.0, tall - 2.0];
        sheet.within(inside, |sheet| {
            let shift = sheet.shift;
            sheet.shift.1 -= self.scroll.offset().round();
            self.draw_rows(sheet);
            sheet.shift = shift;
            self.form.draw_ring(sheet);
        });
        (sheet.opacity, sheet.shift) = before;
    }

    #[cfg(test)]
    pub fn middle(&self, part: Part) -> Point {
        let [x, y, width, tall] = self.form.frame(part).unwrap();
        (x + width / 2.0, y + tall / 2.0 - self.scroll.offset())
    }

    #[cfg(test)]
    pub fn fonts(&self) -> usize {
        self.fonts.all.len()
    }
}
