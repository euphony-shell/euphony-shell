use std::{ffi::OsString, path::PathBuf};

use cosmic_text::Weight;

use crate::{
    app::Point,
    canvas::Area,
    clock,
    config::SYMBOL_SIDE,
    folder::{Shape, size_words},
    image::Picture,
    leaf::{Face, Item, Leaf},
    scout::Body,
    sheet::{Frame, Sheet},
    spring::{Glider, Spring},
    symbols::{Scale, Symbols},
    text::Align,
    theme::theme,
    widgets::{self, holds, lift, style},
};

const FOOT: f32 = 44.0;
const AWAY: f32 = 36.0;
const PLAIN: (f32, f32) = (320.0, 236.0);
const WORDS: f32 = 640.0;
const LINE: f32 = 18.0;
const INSET: f32 = 20.0;
const RADIUS: f32 = 14.0;
const SOLID: f32 = 0.5;
const FRAME: (f32, f32) = (20.0, 10.0);
const WHOLE: usize = 72;

pub struct Peek {
    pub name: OsString,
    pub path: PathBuf,
    next: Option<OsString>,
    body: Option<Body>,
    open: Spring,
    seen: Spring,
    fresh: Spring,
    card: Glider,
}

impl Peek {
    pub fn new(name: OsString, path: PathBuf, from: Frame) -> Self {
        let mut peek = Self {
            name,
            path,
            next: None,
            body: None,
            open: Spring::default(),
            seen: Spring::default(),
            fresh: Spring::default(),
            card: Glider::default(),
        };
        peek.open.set_target(1.0);
        peek.seen.jump(1.0);
        peek.card.jump(from);
        peek
    }

    pub fn lies_in(&self, leaf: &Leaf) -> bool {
        self.path.parent() == Some(&leaf.folder)
    }

    pub fn is_open(&self) -> bool {
        self.open.target() == 1.0
    }

    pub fn close(&mut self) {
        self.open.set_target(0.0);
    }

    pub fn reopen(&mut self) {
        self.open.set_target(1.0);
    }

    pub fn closed(&self) -> bool {
        self.open.rests_at(false)
    }

    pub fn turn_to(&mut self, name: OsString) {
        if name == self.name {
            self.next = None;
            self.seen.set_target(1.0);
        } else {
            self.next = Some(name);
            self.seen.set_target(0.0);
        }
    }

    pub fn take_next(&mut self) -> Option<OsString> {
        if self.seen.value > 0.03 {
            return None;
        }
        self.next.take()
    }

    pub fn show(&mut self, name: OsString, path: PathBuf) {
        (self.name, self.path) = (name, path);
        self.body = None;
        self.fresh.jump(0.0);
        self.seen.set_target(1.0);
    }

    pub fn receive(&mut self, body: Body) {
        self.body = Some(body);
        self.fresh.jump(0.0);
        self.fresh.set_target(1.0);
    }

    pub fn covers(&self) -> Area {
        if self.open.value < SOLID {
            return [0; 4];
        }
        let [x, y, width, height] = self.card.frame();
        [
            (x + RADIUS).ceil() as i32,
            (y + RADIUS).ceil() as i32,
            (x + width - RADIUS).floor() as i32,
            (y + height - RADIUS).floor() as i32,
        ]
    }

    pub fn holds(&self, at: Point) -> bool {
        holds(self.card.frame(), at)
    }

    pub fn aim(&mut self, room: Frame, item: Option<&Item>, home: Option<Frame>) {
        if !self.is_open() {
            let [x, y, width, height] = self.card.frame();
            let middle = [x + width / 2.0, y + height / 2.0];
            let small = [middle[0] - 20.0, middle[1] - 20.0, 40.0, 40.0];
            return self.card.head_to(home.unwrap_or(small));
        }
        let most = (room[2] - AWAY * 2.0, room[3] - AWAY * 2.0);
        let fitted = |width: f32, height: f32, scale: f32| {
            let scale = scale
                .min((most.0 - FRAME.0) / width)
                .min((most.1 - FRAME.1 - FOOT) / height)
                .max(0.0);
            let across = (width * scale + FRAME.0).max(PLAIN.0.min(most.0));
            (across, (height * scale + FRAME.1).max(100.0) + FOOT)
        };
        let thumb = item.and_then(|item| match &item.face {
            Face::Thumb(thumb) => Some(&thumb.big.image),
            _ => None,
        });
        let (width, height) = match (&self.body, thumb) {
            (Some(Body::Picture(Picture { image, .. })), _) => {
                fitted(image.width as f32, image.height as f32, 1.0)
            }
            (Some(Body::Words(lines)), _) => {
                let height = lines.len() as f32 * LINE + INSET * 2.0 + FOOT;
                (WORDS.min(most.0), height.clamp(PLAIN.1.min(most.1), most.1))
            }
            (None, Some(image)) if image.width.max(image.height) >= WHOLE => {
                fitted(image.width as f32, image.height as f32, f32::INFINITY)
            }
            _ => (PLAIN.0.min(most.0), PLAIN.1.min(most.1)),
        };
        let (width, height) = (width.round(), height.round());
        self.card.head_to([
            (room[0] + (room[2] - width) / 2.0).round(),
            (room[1] + (room[3] - height) / 2.0).round(),
            width,
            height,
        ]);
    }

    pub fn step(&mut self, elapsed: f32) {
        for spring in [&mut self.open, &mut self.seen, &mut self.fresh] {
            spring.step(elapsed);
        }
        self.card.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        let springs = [&self.open, &self.seen, &self.fresh];
        self.next.is_none() && self.card.settled() && springs.into_iter().all(Spring::settled)
    }

    pub fn draw(&self, sheet: &mut Sheet, item: Option<&Item>, symbols: &Symbols) {
        let theme = theme();
        let open = self.open.value.clamp(0.0, 1.0);
        let card = self.card.frame();
        let [x, y, width, height] = card;
        if width < 2.0 || height < 2.0 {
            return;
        }
        let shown = (open / SOLID).min(1.0);
        let radius = RADIUS.min(width / 2.0).min(height / 2.0);
        lift(sheet, card, radius, shown);
        let Some(item) = item else { return };
        let inner = ((open - 0.25) / 0.75).clamp(0.0, 1.0) * self.seen.value.clamp(0.0, 1.0);
        sheet.within(card, |sheet| {
            let stage = [x, y, width, (height - FOOT).max(1.0)];
            self.draw_body(sheet, item, stage, symbols, (inner, shown));
            let foot = y + height - FOOT / 2.0;
            let facts = facts(item, self.body.as_ref());
            let look = style(12.0, Weight::MEDIUM, theme.muted, Align::End);
            let taken = sheet.width(&facts, look);
            sheet.text(&facts, (x + width - 16.0, foot), look, inner);
            let look = style(13.0, Weight::SEMIBOLD, theme.text, Align::Start);
            let left = (width - taken - 48.0).max(1.0);
            sheet.text_within(&item.entry.words(), (x + 16.0, foot), look, left, inner);
        });
    }

    fn draw_body(
        &self,
        sheet: &mut Sheet,
        item: &Item,
        stage: Frame,
        symbols: &Symbols,
        (inner, shown): (f32, f32),
    ) {
        let fresh = self.fresh.value.clamp(0.0, 1.0);
        let picture = match &self.body {
            Some(Body::Picture(picture)) => Some(picture),
            _ => None,
        };
        let words = matches!(self.body, Some(Body::Words(_)));
        let before = if picture.is_some() || words {
            1.0 - fresh
        } else {
            1.0
        };
        let seen = self.seen.value.clamp(0.0, 1.0);
        if let Face::Thumb(thumb) = &item.face {
            let image = &thumb.big.image;
            let whole = image.width.max(image.height) < WHOLE;
            let frame = fit(stage, &thumb.big, if whole { 1.0 } else { f32::INFINITY });
            sheet.picture(&thumb.big, frame, 6.0, before * shown * seen);
        } else {
            let (x, y) = (stage[0] + stage[2] / 2.0, stage[1] + stage[3] / 2.0);
            let side = SYMBOL_SIDE * (stage[3] / 150.0).min(1.0);
            let frame = [x - side / 2.0, y - side / 2.0, side, side];
            let named = (item.family, &*item.entry.words());
            symbols.show(sheet, named, frame, Scale::Show, before * shown * seen);
        }
        if let Some(picture) = picture {
            sheet.picture(picture, fit(stage, picture, 1.0), 6.0, fresh * shown * seen);
        }
        if let Some(Body::Words(lines)) = &self.body {
            let look = style(13.0, Weight::MEDIUM, theme().text, Align::Start);
            let room = (stage[2] - INSET * 2.0).max(1.0);
            sheet.within(stage, |sheet| {
                for (index, line) in lines.iter().enumerate() {
                    let y = stage[1] + INSET + LINE * (index as f32 + 0.5);
                    let at = (stage[0] + INSET, y);
                    sheet.text_within(line, at, look, room, inner * fresh);
                }
            });
        }
    }
}

fn fit([x, y, width, height]: Frame, picture: &Picture, most: f32) -> Frame {
    let inner = [
        x + FRAME.0 / 2.0,
        y + FRAME.1,
        width - FRAME.0,
        height - FRAME.1,
    ];
    widgets::fit(inner, &picture.image, most)
}

fn facts(item: &Item, body: Option<&Body>) -> String {
    let changed = clock::when(item.entry.changed).unwrap_or_default();
    match (item.entry.shape, body) {
        (Shape::Folder, Some(Body::Inside(1))) => format!("1 item, {changed}"),
        (Shape::Folder, Some(Body::Inside(count))) => format!("{count} items, {changed}"),
        (Shape::File, _) => format!("{}, {changed}", size_words(item.entry.size)),
        _ => changed,
    }
}
