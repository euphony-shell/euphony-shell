use std::f32::consts::TAU;

use cosmic_text::Weight;

use crate::{
    book::{LINE, PAD, Sketch, Tone},
    canvas::star,
    config::{INK_HEAT, INK_LINE, Rgba},
    form::{Kind, Place},
    sheet::{Frame, Sheet},
    spring::Spring,
    text::Align,
    theme::{shade, theme},
    widgets::{self, Icon, circle, float, icon_sized, outline, style, waves},
};

const ROW: f32 = 54.0;
const DRAWER: f32 = 50.0;
const FIELD: f32 = 34.0;
const BUTTON: (f32, f32) = (96.0, 30.0);
const SMALL: f32 = 78.0;
const INSET: f32 = 42.0;
const HEADING: f32 = 28.0;
const BETWEEN: f32 = 22.0;
const DOT: (f32, f32) = (3.0, 10.0);
const SPIN: f32 = 3.2;
const LINES_APART: f32 = 9.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Waves(usize),
    Icon(Icon),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Drawer {
    #[default]
    Shut,
    Secret,
    Code {
        words: String,
        asks: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub sign: Sign,
    pub on: bool,
    pub busy: bool,
    pub drawer: Drawer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Line(u32),
    Leave(u32),
    Field,
    Go,
    Stop,
}

struct Line {
    key: u32,
    entry: Entry,
    before: String,
    turned: Spring,
    y: Spring,
    shown: Spring,
    drawer: Spring,
    on: Spring,
    busy: Spring,
    kept: Drawer,
}

#[derive(Default)]
pub struct Roster {
    lines: Vec<Line>,
    next: u32,
    frame: Frame,
    top: Spring,
    height: Spring,
    shown: Spring,
    empty: Spring,
    laid: bool,
    spin: f32,
}

#[derive(Clone, Copy)]
pub struct Typed {
    pub letters: usize,
    pub ready: bool,
}

impl Line {
    fn new(key: u32, entry: Entry) -> Self {
        let mut line = Self {
            key,
            before: String::new(),
            turned: Spring::default(),
            y: Spring::default(),
            shown: Spring::default(),
            drawer: Spring::default(),
            on: Spring::default(),
            busy: Spring::default(),
            kept: entry.drawer.clone(),
            entry,
        };
        line.turned.jump(1.0);
        line.on.jump(f32::from(line.entry.on));
        line
    }

    fn learn(&mut self, entry: Entry) {
        if entry.detail != self.entry.detail {
            self.before.clone_from(&self.entry.detail);
            self.turned.jump(0.0);
            self.turned.set_target(1.0);
        }
        if entry.drawer != Drawer::Shut {
            self.kept.clone_from(&entry.drawer);
        }
        self.entry = entry;
        self.on.set_target(f32::from(self.entry.on));
        self.busy.set_target(f32::from(self.entry.busy));
    }

    fn springs(&self) -> [&Spring; 6] {
        [
            &self.turned,
            &self.y,
            &self.shown,
            &self.drawer,
            &self.on,
            &self.busy,
        ]
    }
}

impl Roster {
    pub fn id_of(&self, key: u32) -> Option<&str> {
        let line = self.lines.iter().find(|line| line.key == key);
        line.map(|line| line.entry.id.as_str())
    }

    pub fn is_open(&self, part: Part) -> bool {
        let line = |key: u32| {
            let line = self.lines.iter().find(|line| line.key == key);
            line.filter(|line| line.shown.target() == 1.0)
        };
        let drawer = |wanted: fn(&Drawer) -> bool| {
            let mut lines = self.lines.iter();
            lines.any(|line| line.shown.target() == 1.0 && wanted(&line.entry.drawer))
        };
        match part {
            Part::Line(key) => line(key).is_some_and(|line| !line.entry.on),
            Part::Leave(key) => line(key).is_some_and(|line| line.entry.on && !line.entry.busy),
            Part::Field => drawer(|drawer| *drawer == Drawer::Secret),
            Part::Go => drawer(|drawer| match drawer {
                Drawer::Shut => false,
                Drawer::Secret => true,
                Drawer::Code { asks, .. } => *asks,
            }),
            Part::Stop => drawer(|drawer| matches!(drawer, Drawer::Code { .. })),
        }
    }

    pub fn sketch<Id: Copy>(
        &mut self,
        sketch: &mut Sketch<Id>,
        entries: Option<Vec<Entry>>,
        id: impl Fn(Part) -> Id,
    ) {
        let (left, width) = (sketch.left, sketch.width);
        let first = !std::mem::replace(&mut self.laid, true) || self.frame[2] != width;
        let visible = entries.is_some();
        let entries = entries.unwrap_or_default();
        let top = sketch.y + HEADING;
        for line in &mut self.lines {
            let stays = entries.iter().any(|entry| entry.id == line.entry.id);
            line.shown.set_target(f32::from(stays));
        }
        let mut y = 0.0;
        self.empty
            .set_target(f32::from(visible && entries.is_empty()));
        if entries.is_empty() {
            y = ROW;
        }
        for entry in entries {
            let known = self.lines.iter().position(|line| line.entry.id == entry.id);
            let index = known.unwrap_or_else(|| {
                self.next += 1;
                self.lines.push(Line::new(self.next, entry.clone()));
                self.lines.len() - 1
            });
            let line = &mut self.lines[index];
            line.learn(entry);
            if known.is_none() || line.shown.value <= 0.0 {
                line.y.jump(y);
            }
            line.shown.set_target(1.0);
            line.y.set_target(y);
            let drawer = if line.entry.drawer == Drawer::Shut {
                0.0
            } else {
                DRAWER
            };
            line.drawer.set_target(drawer);
            if first {
                line.y.jump(y);
                line.shown.jump(1.0);
                line.drawer.jump(drawer);
            }
            let row = [left + 4.0, top + y + 3.0, width - 8.0, ROW - 6.0];
            let key = line.key;
            sketch.control(id(Part::Line(key)), Kind::Drawn, Place::new(row, 7.0));
            let button = [
                left + width - PAD - BUTTON.0 + 4.0,
                top + y + (ROW - BUTTON.1) / 2.0,
                BUTTON.0,
                BUTTON.1,
            ];
            let place = Place::new(button, BUTTON.1 / 2.0);
            sketch.control(id(Part::Leave(key)), Kind::Drawn, place);
            y += ROW;
            if drawer > 0.0 {
                let [field, stop, go] = drawer_frames([left, top + y, width, DRAWER]);
                for (part, frame) in [(Part::Field, field), (Part::Stop, stop), (Part::Go, go)] {
                    let round = if part == Part::Field {
                        8.0
                    } else {
                        frame[3] / 2.0
                    };
                    sketch.control(id(part), Kind::Drawn, Place::new(frame, round));
                }
                y += DRAWER;
            }
        }
        self.frame = [left, top, width, y];
        self.shown.set_target(f32::from(visible));
        self.top.set_target(top);
        self.height.set_target(y);
        if first || self.shown.value <= 0.0 {
            self.top.jump(top);
            self.height.jump(y);
        }
        if first {
            self.shown.jump(f32::from(visible));
            self.empty.jump(self.empty.target());
        }
        if visible {
            sketch.y = top + y + BETWEEN;
        }
    }

    pub fn step(&mut self, elapsed: f32) {
        for line in &mut self.lines {
            line.y.step_pixels(elapsed);
            line.drawer.step_pixels(elapsed);
            line.turned.step(elapsed);
            line.shown.step(elapsed);
            line.on.step(elapsed);
            line.busy.step(elapsed);
        }
        self.lines
            .retain(|line| line.shown.target() > 0.0 || line.shown.value > 0.001);
        self.top.step_pixels(elapsed);
        self.height.step_pixels(elapsed);
        self.shown.step(elapsed);
        self.empty.step(elapsed);
        if self.spins() {
            self.spin = (self.spin + SPIN * elapsed) % TAU;
        }
    }

    fn spins(&self) -> bool {
        let busy = self.lines.iter().any(|line| !line.busy.rests_at(false));
        busy || !self.empty.rests_at(false)
    }

    pub fn settled(&self) -> bool {
        let springs = [&self.top, &self.height, &self.shown, &self.empty];
        springs.into_iter().all(Spring::settled)
            && !self.spins()
            && self
                .lines
                .iter()
                .all(|line| line.springs().into_iter().all(Spring::settled))
    }

    pub fn draw(
        &self,
        sheet: &mut Sheet,
        heat: impl Fn(Part) -> f32,
        around: Rgba,
        (title, nothing): (&str, &str),
        typed: Typed,
    ) {
        let shown = self.shown.value.clamp(0.0, 1.0);
        if shown <= 0.0 {
            return;
        }
        let whole = sheet.opacity;
        sheet.opacity *= shown;
        let [left, _, width, _] = self.frame;
        let (top, height) = (self.top.value, self.height.value.max(2.0));
        let look = Tone::Heading.style(Align::Start);
        sheet.text(title, (left + 2.0, top - HEADING + LINE / 2.0), look, 1.0);
        float(sheet, [left, top, width, height], around);
        let inside = [left + 1.0, top + 1.0, width - 2.0, (height - 2.0).max(0.0)];
        sheet.within(inside, |sheet| {
            let empty = self.empty.value.clamp(0.0, 1.0);
            if empty > 0.0 {
                let middle = top + ROW / 2.0;
                let shape = star((left + PAD + 7.0, middle), 7.0, self.spin);
                sheet.path(shape, None, theme().accent, empty);
                let look = Tone::Hint.style(Align::Start);
                sheet.text(nothing, (left + INSET + 4.0, middle), look, empty);
            }
            for line in &self.lines {
                self.draw_line(sheet, line, top, &heat, typed);
            }
        });
        sheet.opacity = whole;
    }

    fn draw_line(
        &self,
        sheet: &mut Sheet,
        line: &Line,
        top: f32,
        heat: &impl Fn(Part) -> f32,
        typed: Typed,
    ) {
        let theme = theme();
        let [left, _, width, _] = self.frame;
        let unit = |spring: &Spring| spring.value.clamp(0.0, 1.0);
        let before = sheet.opacity;
        sheet.opacity *= unit(&line.shown);
        let y = top + line.y.value;
        let middle = y + ROW / 2.0;
        let edge = (line.y.value / 4.0).clamp(0.0, 1.0);
        let rule = [left + PAD, y, width - PAD * 2.0, 1.0];
        sheet.panel(rule, 0.0, theme.text, INK_LINE * edge);
        let (on, busy) = (unit(&line.on), unit(&line.busy));
        let warm = heat(Part::Line(line.key)) * (1.0 - on);
        let row = [left + 4.0, y + 3.0, width - 8.0, ROW - 6.0];
        sheet.panel(row, 7.0, theme.text, INK_HEAT * 0.7 * warm);
        let ink = shade(theme.text, theme.accent, on);
        let center = (left + PAD + 9.0, middle);
        match line.entry.sign {
            Sign::Icon(icon) => icon_sized(sheet, icon, center, 1.0, (ink, 0.9)),
            Sign::Waves(level) => {
                for (index, path) in waves(center).into_iter().enumerate() {
                    let strong = if index <= level { 0.95 } else { 0.22 };
                    sheet.path(path, Some(1.7), ink, strong);
                }
            }
        }
        let start = left + INSET + 4.0;
        let room = width - INSET - PAD - 12.0 - BUTTON.0 * on.max(busy);
        let look = Tone::Label.style(Align::Start);
        sheet.text_within(
            &line.entry.title,
            (start, middle - LINES_APART),
            look,
            room,
            1.0,
        );
        let look = Tone::Hint.style(Align::Start);
        let turned = unit(&line.turned) * 2.0;
        for (words, shown) in [
            (&line.before, 1.0 - turned),
            (&line.entry.detail, turned - 1.0),
        ] {
            if shown > 0.0 {
                sheet.text_within(words, (start, middle + LINES_APART), look, room, shown);
            }
        }
        if busy > 0.0 {
            let center = (left + width - PAD - 10.0, middle);
            let shape = star(center, 7.0 * busy.max(0.1), self.spin);
            sheet.path(shape, None, theme.accent, busy);
        }
        let leaves = on * (1.0 - busy);
        if leaves > 0.0 {
            let frame = [
                left + width - PAD - BUTTON.0 + 4.0,
                middle - BUTTON.1 / 2.0,
                BUTTON.0,
                BUTTON.1,
            ];
            let warm = heat(Part::Leave(line.key));
            widgets::button(sheet, frame, "Disconnect", warm, leaves);
        }
        let drawer = line.drawer.value;
        if drawer > 0.5 {
            let below = [left, y + ROW, width, drawer.min(DRAWER)];
            let shown = (drawer / DRAWER).clamp(0.0, 1.0);
            sheet.within(below, |sheet| {
                let place = [left, y + ROW, width, DRAWER];
                draw_drawer(sheet, &line.kept, place, heat, (typed, shown));
            });
        }
        sheet.opacity = before;
    }
}

fn drawer_frames([left, top, width, _]: Frame) -> [Frame; 3] {
    let (start, end) = (left + INSET + 4.0, left + width - PAD + 4.0);
    let y = top + (FIELD - BUTTON.1) / 2.0;
    let go = [end - SMALL, y, SMALL, BUTTON.1];
    let stop = [go[0] - SMALL - 8.0, y, SMALL, BUTTON.1];
    let field = [start, top, go[0] - 10.0 - start, FIELD];
    [field, stop, go]
}

fn draw_drawer(
    sheet: &mut Sheet,
    drawer: &Drawer,
    place: Frame,
    heat: &impl Fn(Part) -> f32,
    (typed, shown): (Typed, f32),
) {
    let theme = theme();
    let [field, stop, go] = drawer_frames(place);
    let [x, y, across, tall] = field;
    let middle = y + tall / 2.0;
    match drawer {
        Drawer::Shut => {}
        Drawer::Secret => {
            sheet.panel(field, 8.0, theme.card, shown);
            sheet.path(outline(field, 8.0), Some(1.5), theme.accent, shown);
            if typed.letters == 0 {
                let look = style(13.0, Weight::MEDIUM, theme.muted, Align::Start);
                sheet.text("Password", (x + 14.0, middle), look, shown);
            }
            let room = ((across - 28.0) / DOT.1) as usize;
            let count = typed.letters.min(room);
            for index in 0..count {
                let center = (x + 14.0 + DOT.1 * index as f32, middle);
                sheet.path(circle(center, DOT.0), None, theme.text, shown);
            }
            let caret = [x + 10.0 + DOT.1 * count as f32, middle - 8.0, 2.0, 16.0];
            sheet.panel(caret, 1.0, theme.accent, shown);
            let ready = if typed.ready { 1.0 } else { 0.4 };
            widgets::button(sheet, go, "Connect", heat(Part::Go), shown * ready);
        }
        Drawer::Code { words, asks } => {
            let end = if *asks { stop } else { go };
            let look = Tone::Label.style(Align::Start);
            sheet.text_within(words, (x, middle), look, end[0] - x - 10.0, shown);
            if *asks {
                widgets::button(sheet, go, "Pair", heat(Part::Go), shown);
            }
            widgets::button(sheet, end, "Cancel", heat(Part::Stop), shown);
        }
    }
}
