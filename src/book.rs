use cosmic_text::Weight;

use crate::{
    app::{Key, Point, Turn},
    config::{INK_LINE, Rgba},
    form::{Form, Kind, Place},
    scroll::Scroll,
    sheet::{Frame, Sheet},
    side::{Notice, Row, Side},
    spring::{Ramp, Spring},
    text::{Align, Style, Text},
    theme::{shade, theme},
    widgets::{Icon, float, style},
};

pub const MARGIN: f32 = 26.0;
pub const PAD: f32 = 18.0;
pub const LINE: f32 = 18.0;
pub const FOOT: f32 = 60.0;
pub const BUTTON: (f32, f32) = (78.0, 30.0);

const SHRINKS: (f32, f32) = (560.0, 760.0);
const COLUMN: f32 = 620.0;
const CARD_GAP: f32 = 22.0;
const FACT: f32 = 40.0;
const SWITCH: (f32, f32) = (44.0, 24.0);
const SLIDER: f32 = 24.0;
const CHOICE: f32 = 34.0;
const PAGE_SLIDE: f32 = 26.0;
const BAR_WIDTH: f32 = 4.0;
const BAR_SECONDS: (f32, f32) = (0.15, 0.9);

pub type Names = &'static [(&'static str, Icon)];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot<Id> {
    Page(usize),
    Own(Id),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Title,
    Heading,
    Label,
    Hint,
    Value,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Layer {
    Always,
    Late,
}

struct Line {
    words: String,
    at: Point,
    tone: Tone,
    align: Align,
    room: f32,
    layer: Layer,
}

enum Block<Id> {
    Card(Frame),
    Rule(Frame),
    Line(Line),
    Value(Id, Point),
    Control(Id),
}

pub struct Sketch<'a, Id> {
    pub text: &'a mut Text,
    pub left: f32,
    pub width: f32,
    pub y: f32,
    blocks: Vec<Block<Id>>,
    places: Vec<(Spot<Id>, Kind, Place)>,
}

pub struct Draft<Id> {
    blocks: Vec<Block<Id>>,
    places: Vec<(Spot<Id>, Kind, Place)>,
    height: f32,
}

pub trait Paint {
    type Id;

    fn words(&self, _: Self::Id) -> String {
        String::new()
    }

    fn shown(&self, _: Self::Id) -> f32 {
        1.0
    }

    fn late(&self) -> f32 {
        1.0
    }

    fn card(&self, _: usize, frame: Frame) -> Frame {
        frame
    }

    fn on_card(&self, _: &mut Sheet, _: usize, _: Frame) {}

    fn control(&self, _: &mut Sheet, _: Self::Id, _: Rgba) -> bool {
        false
    }

    fn on_page(&self, _: &mut Sheet, _: usize, _: Rgba, _: Rgba) {}
}

struct Leaf<Id> {
    presence: Spring,
    slide: Spring,
    scroll: Scroll,
    blocks: Vec<Block<Id>>,
}

pub struct Book<Id> {
    pub size: (f32, f32),
    pub page: usize,
    pub closed: bool,
    pub form: Form<Spot<Id>>,
    names: Names,
    stale: bool,
    star: Spring,
    leaves: Vec<Leaf<Id>>,
    bar: Ramp,
    awake: Spring,
    notice: Notice,
}

impl Tone {
    pub fn style(self, align: Align) -> Style {
        let theme = theme();
        let (size, weight, color) = match self {
            Self::Title => (22.0, Weight::SEMIBOLD, theme.text),
            Self::Heading => (13.0, Weight::SEMIBOLD, theme.muted),
            Self::Label => (14.0, Weight::MEDIUM, theme.text),
            Self::Hint => (12.0, Weight::MEDIUM, theme.muted),
            Self::Value => (13.0, Weight::MEDIUM, theme.muted),
        };
        style(size, weight, color, align)
    }
}

impl<Id: Copy> Sketch<'_, Id> {
    pub fn line(
        &mut self,
        words: impl Into<String>,
        at: Point,
        (tone, align): (Tone, Align),
        room: f32,
        layer: Layer,
    ) {
        self.blocks.push(Block::Line(Line {
            words: words.into(),
            at,
            tone,
            align,
            room,
            layer,
        }));
    }

    pub fn header(&mut self, title: &str) {
        let at = (self.left, self.y + BUTTON.1 / 2.0);
        let look = (Tone::Title, Align::Start);
        self.line(title, at, look, self.width, Layer::Always);
        self.y += BUTTON.1 + 20.0;
    }

    pub fn corner_button(&mut self, id: Id, label: &'static str) {
        let right = self.left + self.width;
        let frame = [right - BUTTON.0, MARGIN, BUTTON.0, BUTTON.1];
        self.control(id, Kind::Button(label), Place::new(frame, BUTTON.1 / 2.0));
    }

    pub fn control(&mut self, id: Id, kind: Kind, place: Place) {
        self.places.push((Spot::Own(id), kind, place));
        self.blocks.push(Block::Control(id));
    }

    pub fn value(&mut self, id: Id, at: Point) {
        self.blocks.push(Block::Value(id, at));
    }

    pub fn heading(&mut self, title: &str) {
        if !title.is_empty() {
            let at = (self.left + 2.0, self.y + 9.0);
            let look = (Tone::Heading, Align::Start);
            self.line(title, at, look, self.width, Layer::Always);
            self.y += LINE + 10.0;
        }
    }

    pub fn card(&mut self, fill: impl FnOnce(&mut Self)) -> Frame {
        let (top, index) = (self.y, self.blocks.len());
        fill(self);
        let frame = [self.left, top, self.width, self.y - top];
        self.blocks.insert(index, Block::Card(frame));
        self.y += CARD_GAP;
        frame
    }

    pub fn rule(&mut self) {
        let frame = [self.left + PAD, self.y, self.inside(), 1.0];
        self.blocks.push(Block::Rule(frame));
    }

    pub fn inside(&self) -> f32 {
        self.width - PAD * 2.0
    }

    pub fn wrapped(&mut self, words: &str, tone: Tone, room: f32, most: usize, layer: Layer) {
        let lines = self.text.wrap(words, tone.style(Align::Start), room, most);
        for words in lines {
            let at = (self.left + PAD, self.y + LINE / 2.0);
            self.line(words, at, (tone, Align::Start), f32::INFINITY, layer);
            self.y += LINE;
        }
    }

    pub fn wrapped_note(&mut self, words: &str) {
        self.y -= CARD_GAP - 12.0;
        let room = self.inside();
        self.wrapped(words, Tone::Hint, room, 3, Layer::Always);
        self.y += CARD_GAP;
    }

    pub fn offer(&mut self, words: &str, id: Id, label: &'static str) -> Place {
        let right = self.left + self.width - PAD + 4.0;
        let room = self.inside() - BUTTON.0 - 34.0;
        let look = (Tone::Hint, Align::Start);
        let lines = self.text.wrap(words, look.0.style(look.1), room, 3);
        let height = FOOT.max(lines.len() as f32 * LINE + 24.0);
        let middle = self.y + height / 2.0;
        let first = middle - (lines.len() as f32 - 1.0) * LINE / 2.0;
        for (index, words) in lines.into_iter().enumerate() {
            let at = (self.left + PAD, first + index as f32 * LINE);
            self.line(words, at, look, f32::INFINITY, Layer::Always);
        }
        let frame = [
            right - BUTTON.0,
            middle - BUTTON.1 / 2.0,
            BUTTON.0,
            BUTTON.1,
        ];
        let place = Place::new(frame, BUTTON.1 / 2.0);
        self.control(id, Kind::Button(label), place);
        self.y += height;
        place
    }

    pub fn setting(&mut self, id: Id, kind: Kind, label: &str, hint: &str) {
        let inside = self.inside();
        let (left, right) = (self.left + PAD, self.left + self.width - PAD);
        let room = match kind {
            Kind::Switch => inside - SWITCH.0 - 16.0,
            _ => inside,
        };
        let top = self.y;
        self.y += 15.0;
        let middle = self.y + LINE / 2.0;
        let look = (Tone::Label, Align::Start);
        self.line(label, (left, middle), look, room, Layer::Always);
        self.y += LINE;
        if !hint.is_empty() {
            self.y += 2.0;
            self.wrapped(hint, Tone::Hint, room, 3, Layer::Always);
        }
        let place =
            match kind {
                Kind::Switch => {
                    self.y += 15.0;
                    let y = (top + self.y - SWITCH.1) / 2.0;
                    Place::new([right - SWITCH.0, y, SWITCH.0, SWITCH.1], SWITCH.1 / 2.0)
                        .reaching([self.left, top, self.width, self.y - top])
                }
                Kind::Choice(_) => {
                    let frame = [left, self.y + 10.0, inside, CHOICE];
                    self.y += 10.0 + CHOICE + 18.0;
                    Place::new(frame, CHOICE / 2.0)
                }
                _ => {
                    let frame = [left, self.y + 7.0, inside, SLIDER];
                    self.y += 7.0 + SLIDER + 12.0;
                    Place::new(frame, SLIDER / 2.0)
                }
            };
        if kind != Kind::Switch {
            self.value(id, (right, middle));
        }
        self.control(id, kind, place);
    }

    pub fn fact(&mut self, name: &str, words: &str, first: bool) {
        self.fact_with(name, words, first, 0.62);
    }

    pub fn fact_with(&mut self, name: &str, words: &str, first: bool, share: f32) {
        if !first {
            self.rule();
        }
        let middle = self.y + FACT / 2.0;
        self.pair(name, words, middle, share, Layer::Always);
        self.y += FACT;
    }

    pub fn pair(&mut self, name: &str, words: &str, middle: f32, share: f32, layer: Layer) {
        let (left, right) = (self.left + PAD, self.left + self.width - PAD);
        let room = self.inside() * share;
        let look = (Tone::Label, Align::Start);
        self.line(name, (left, middle), look, room, layer);
        let look = (Tone::Value, Align::End);
        self.line(words, (right, middle), look, self.inside() - room, layer);
    }

    pub fn done(self) -> Draft<Id> {
        Draft {
            blocks: self.blocks,
            places: self.places,
            height: self.y - CARD_GAP + MARGIN,
        }
    }
}

impl<Id: Copy + PartialEq> Book<Id> {
    pub fn new(names: Names) -> Self {
        let leaves = (0..names.len()).map(|page| {
            let mut leaf = Leaf {
                presence: Spring::default(),
                slide: Spring::default(),
                scroll: Scroll::default(),
                blocks: Vec::new(),
            };
            leaf.presence.jump(f32::from(page == 0));
            leaf.slide.jump(if page == 0 { 0.0 } else { PAGE_SLIDE });
            leaf
        });
        let mut bar = Ramp::new(BAR_SECONDS.1);
        bar.head_to(0.0, BAR_SECONDS.1);
        Self {
            size: (1.0, 1.0),
            page: 0,
            closed: false,
            form: Form::default(),
            names,
            stale: true,
            star: Spring::default(),
            leaves: leaves.collect(),
            bar,
            awake: Spring::default(),
            notice: Notice::default(),
        }
    }

    pub fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
        self.stale = true;
    }

    pub fn activate(&mut self, active: bool) {
        self.awake.set_target(f32::from(active));
    }

    pub fn spoil(&mut self) {
        self.stale = true;
    }

    pub fn take_stale(&mut self) -> bool {
        std::mem::take(&mut self.stale)
    }

    pub fn tell(&mut self, words: String) {
        self.notice.tell(words);
    }

    pub fn hush(&mut self) {
        self.notice.hush();
    }

    #[cfg(test)]
    pub fn notice(&self) -> (&str, f32) {
        self.notice.read()
    }

    fn wide(&self) -> f32 {
        let (narrow, wide) = SHRINKS;
        ((self.size.0 - narrow) / (wide - narrow)).clamp(0.0, 1.0)
    }

    fn column(&self) -> Side {
        Side::new(self.size.1, &vec![None; self.names.len()], self.wide())
    }

    pub fn side(&self) -> f32 {
        Side::across(self.wide()).round()
    }

    pub fn sketch<'a>(&self, text: &'a mut Text) -> Sketch<'a, Id> {
        let side = self.side();
        let room = self.size.0 - side;
        let width = (room - MARGIN * 2.0).clamp(120.0, COLUMN);
        Sketch {
            text,
            left: (side + (room - width) / 2.0).round(),
            width: width.round(),
            y: MARGIN,
            blocks: Vec::new(),
            places: Vec::new(),
        }
    }

    pub fn lay(&mut self, drafts: Vec<Draft<Id>>) -> bool {
        let first = self.form.frame(Spot::Page(0)).is_none();
        let column = self.column();
        let corner = theme().corners.min(8.0);
        let mut places: Vec<(Spot<Id>, Kind, Place)> = (0..self.names.len())
            .map(|page| {
                let place = Place::new(column.row(page), corner).still();
                (Spot::Page(page), Kind::Drawn, place)
            })
            .collect();
        for (leaf, draft) in self.leaves.iter_mut().zip(drafts) {
            leaf.scroll.fit(draft.height, self.size.1);
            leaf.blocks = draft.blocks;
            places.extend(draft.places);
        }
        self.form.lay(places);
        first
    }

    pub fn open(&mut self, is_open: impl Fn(Id) -> bool) {
        self.form.open(|spot| match spot {
            Spot::Page(_) => true,
            Spot::Own(id) => is_open(id),
        });
    }

    pub fn start_at(&mut self, page: usize) {
        self.turn_to(page);
        self.star.jump(page as f32);
        for leaf in &mut self.leaves {
            let (presence, slide) = (leaf.presence.target(), leaf.slide.target());
            leaf.presence.jump(presence);
            leaf.slide.jump(slide);
        }
    }

    pub fn enter(&mut self) {
        self.form.focus_on(Spot::Page(self.page));
        self.walk(true);
    }

    pub fn turn_to(&mut self, page: usize) -> bool {
        if page == self.page {
            return false;
        }
        self.page = page;
        self.star.set_target(page as f32);
        for (other, leaf) in self.leaves.iter_mut().enumerate() {
            leaf.presence.set_target(f32::from(other == page));
            leaf.slide.set_target(match other {
                _ if other < page => -PAGE_SLIDE,
                _ if other > page => PAGE_SLIDE,
                _ => 0.0,
            });
        }
        self.form.scrolled(self.leaves[page].scroll.offset());
        true
    }

    pub fn rise(&mut self) {
        self.leaves[self.page].scroll.head_to(0.0);
    }

    pub fn offset(&self) -> f32 {
        self.leaves[self.page].scroll.offset()
    }

    pub fn reveal(&mut self, page: usize, [_, y, _, height]: Frame) {
        self.leaves[page].scroll.reveal(y, y + height);
    }

    pub fn follow(&mut self, page: usize, [_, y, _, height]: Frame, grown: f32) {
        self.leaves[page].scroll.follow(y + height, grown);
    }

    pub fn show_focus(&mut self) {
        if let Some(spot @ Spot::Own(_)) = self.form.focus()
            && let Some(frame) = self.form.frame(spot)
        {
            self.reveal(self.page, frame);
        }
    }

    fn walk(&mut self, forward: bool) {
        let page = self.page;
        self.form.advance(
            forward,
            |spot| !matches!(spot, Spot::Page(other) if other != page),
        );
        self.show_focus();
    }

    pub fn key(&mut self, key: Key) -> Option<(Spot<Id>, f32)> {
        let on_pages = matches!(self.form.focus(), Some(Spot::Page(_)) | None);
        match key {
            Key::Close => self.closed = true,
            Key::Next => self.walk(true),
            Key::Previous => self.walk(false),
            Key::Press | Key::Space => return self.form.push(),
            Key::Up | Key::Down if on_pages => {
                let page = if key == Key::Down {
                    (self.page + 1).min(self.names.len() - 1)
                } else {
                    self.page.saturating_sub(1)
                };
                self.form.focus_on(Spot::Page(page));
                return Some((Spot::Page(page), 1.0));
            }
            Key::Right if on_pages => self.walk(true),
            Key::Up | Key::Down => self.walk(key == Key::Down),
            Key::Left | Key::Right => return self.form.adjust(key == Key::Right),
            _ => {}
        }
        None
    }

    pub fn scroll(&mut self, turn: Turn) {
        self.leaves[self.page].scroll.turn(turn);
        self.bar.head_to(1.0, BAR_SECONDS.0);
    }

    pub fn step(&mut self, elapsed: f32) {
        self.star.step(elapsed);
        self.awake.step(elapsed);
        self.notice.step(elapsed);
        for leaf in &mut self.leaves {
            leaf.presence.step(elapsed);
            leaf.slide.step_pixels(elapsed);
            leaf.scroll.step(elapsed);
        }
        let scroll = &self.leaves[self.page].scroll;
        let (target, seconds) = if scroll.settled() {
            (0.0, BAR_SECONDS.1)
        } else {
            (1.0, BAR_SECONDS.0)
        };
        self.bar.head_to(target, seconds);
        self.bar.step(elapsed);
        self.form.scrolled(scroll.offset());
        self.form.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.star.settled()
            && self.awake.settled()
            && self.notice.settled()
            && self.bar.value == 0.0
            && self.form.settled()
            && self.leaves.iter().all(|leaf| {
                leaf.presence.settled() && leaf.slide.settled() && leaf.scroll.settled()
            })
    }

    pub fn draw(&self, sheet: &mut Sheet, paint: &impl Paint<Id = Id>) {
        let theme = theme();
        let (width, height) = self.size;
        let side = self.side();
        let awake = self.awake.value.clamp(0.0, 1.0);
        let ground = shade(theme.title_idle, theme.title_active, awake);
        sheet.panel([0.0, 0.0, width, height], 0.0, ground, 1.0);
        let rows = self.names.iter().enumerate();
        let rows = rows.map(|(page, (name, icon))| Row {
            name,
            icon: *icon,
            heat: self.form.heat(Spot::Page(page)),
        });
        self.column().draw(sheet, rows, (ground, self.star.value));
        sheet.within([side, 0.0, width - side, height], |sheet| {
            for (page, leaf) in self.leaves.iter().enumerate() {
                sheet.opacity = ((leaf.presence.value - 0.35) / 0.65).clamp(0.0, 1.0);
                if sheet.opacity > 0.0 {
                    sheet.shift = (0.0, leaf.slide.value - leaf.scroll.offset());
                    self.draw_page(sheet, page, ground, paint);
                }
            }
            (sheet.opacity, sheet.shift) = (1.0, (0.0, 0.0));
            if let Some((start, share)) = self.leaves[self.page].scroll.bar() {
                let room = height - 12.0;
                let bar = [
                    width - BAR_WIDTH - 5.0,
                    6.0 + room * start,
                    BAR_WIDTH,
                    room * share,
                ];
                sheet.panel(bar, BAR_WIDTH / 2.0, theme.text, 0.3 * self.bar.value);
            }
            self.notice.draw(sheet, (side, width - side, height));
        });
        self.form.draw_ring(sheet);
    }

    fn draw_page(&self, sheet: &mut Sheet, page: usize, around: Rgba, paint: &impl Paint<Id = Id>) {
        let theme = theme();
        let ground = theme.plate;
        for block in &self.leaves[page].blocks {
            match block {
                Block::Card(frame) => {
                    let frame = paint.card(page, *frame);
                    float(sheet, frame, around);
                    paint.on_card(sheet, page, frame);
                }
                Block::Rule(frame) => sheet.panel(*frame, 0.0, theme.text, INK_LINE),
                Block::Line(line) => {
                    let shown = match line.layer {
                        Layer::Always => 1.0,
                        Layer::Late => paint.late(),
                    };
                    let look = line.tone.style(line.align);
                    sheet.text_within(&line.words, line.at, look, line.room, shown);
                }
                Block::Value(id, at) => {
                    let look = Tone::Value.style(Align::End);
                    sheet.text(&paint.words(*id), *at, look, 1.0);
                }
                Block::Control(id) => {
                    if !paint.control(sheet, *id, ground) {
                        let shown = paint.shown(*id).clamp(0.0, 1.0);
                        self.form.draw(sheet, Spot::Own(*id), ground, shown);
                    }
                }
            }
        }
        paint.on_page(sheet, page, ground, around);
    }
}
