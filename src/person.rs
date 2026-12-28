use std::{io, path::PathBuf, sync::mpsc, thread};

use cosmic_text::Weight;

use crate::{
    app::{Key, Point, Waker},
    book::{BUTTON, PAD, Sketch},
    canvas::star,
    field::Field,
    form::{Kind, Place},
    image::Picture,
    pictures::{self, Heard, Pictures},
    profile::{Profile, account},
    sheet::{Frame, Sheet},
    spring::Spring,
    text::{Align, Text},
    theme::theme,
    widgets::{circle, style},
};

const FACE: f32 = 76.0;
const TALL: f32 = 116.0;
const FIELD: f32 = 32.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Name,
    Choose,
    Remove,
}

pub struct Person {
    profile: Option<Profile>,
    account: String,
    name: Option<String>,
    faces: [Option<Picture>; 2],
    turned: Spring,
    field: Option<Field>,
    pictures: Pictures,
    worn: mpsc::Receiver<io::Result<Picture>>,
    wear: mpsc::Sender<io::Result<Picture>>,
    wake: Waker,
    card: Frame,
    pub notice: Option<String>,
}

impl Person {
    pub fn new(profile: Option<Profile>, wake: Waker) -> Self {
        let (wear, worn) = mpsc::channel();
        let mut turned = Spring::default();
        turned.jump(1.0);
        Self {
            account: account(),
            name: profile.as_ref().and_then(Profile::name),
            faces: [profile.as_ref().and_then(Profile::face), None],
            profile,
            turned,
            field: None,
            pictures: Pictures::new(wake.clone()),
            worn,
            wear,
            wake,
            card: [0.0; 4],
            notice: None,
        }
    }

    fn shown_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.account)
    }

    pub fn is_open(&self, part: Part) -> bool {
        part != Part::Remove || self.faces[0].is_some()
    }

    pub fn is_writing(&self) -> bool {
        self.field.as_ref().is_some_and(Field::is_open)
    }

    pub fn sketch<Id: Copy>(&mut self, sketch: &mut Sketch<Id>, lift: impl Fn(Part) -> Id) {
        let writing = self.is_writing();
        let has_face = self.faces[0].is_some();
        self.card = sketch.card(|sketch| {
            let right = sketch.left + sketch.width - PAD + 4.0;
            let y = sketch.y + (TALL - BUTTON.1) / 2.0;
            let frame = [right - BUTTON.0, y, BUTTON.0, BUTTON.1];
            let label = if writing { "Save" } else { "Rename" };
            let place = Place::new(frame, BUTTON.1 / 2.0);
            sketch.control(lift(Part::Name), Kind::Button(label), place);
            sketch.y += TALL;
            sketch.rule();
            let words = "Your photo. The middle of the picture is used.";
            sketch.offer(words, lift(Part::Choose), "Choose");
            if has_face {
                sketch.rule();
                let words = "Go back to the star.";
                sketch.offer(words, lift(Part::Remove), "Remove");
            }
        });
        sketch.wrapped_note("The lock screen shows this name and photo.");
    }

    fn name_frame(&self) -> Frame {
        let [x, y, width, _] = self.card;
        let left = x + PAD + FACE + 18.0;
        let right = x + width - PAD - BUTTON.0 - 14.0;
        let top = y + (TALL - FIELD) / 2.0;
        [left - 10.0, top, (right - left + 10.0).max(1.0), FIELD]
    }

    pub fn arrange(&mut self, text: &mut Text) {
        let frame = self.name_frame();
        if let Some(field) = &mut self.field {
            field.arrange(text, frame);
        }
    }

    pub fn act(&mut self, part: Part) {
        match part {
            Part::Name if self.is_writing() => self.save_name(),
            Part::Name => {
                let name = self.shown_name().to_owned();
                let end = name.len();
                self.field = Some(Field::new(name, end).for_any_words());
            }
            Part::Choose => {
                if let Err(error) = self.pictures.pick(pictures::folder().as_deref()) {
                    self.notice = Some(format!("Index cannot open: {error}"));
                }
            }
            Part::Remove => match self.profile.as_ref().map(Profile::bare) {
                Some(Ok(())) => self.turn(None),
                Some(Err(error)) => self.notice = Some(format!("Not removed: {error}")),
                None => {}
            },
        }
    }

    fn save_name(&mut self) {
        let Some(field) = &mut self.field else {
            return;
        };
        field.close();
        let name = field.words().trim().to_owned();
        if name == self.shown_name() {
            return;
        }
        let Some(profile) = &self.profile else {
            return;
        };
        match profile.rename(&name) {
            Ok(()) => {
                self.name = profile.name();
                self.notice = Some(String::new());
            }
            Err(error) => self.notice = Some(format!("Not saved: {error}")),
        }
    }

    pub fn leave(&mut self) {
        if self.is_writing() {
            self.save_name();
        }
    }

    pub fn press(&mut self, at: Point) -> bool {
        let Some(field) = self.field.as_mut().filter(|field| field.is_open()) else {
            return false;
        };
        let held = field.holds(at);
        if held {
            field.press(at);
        }
        held
    }

    pub fn write(&mut self, words: &str) {
        if let Some(field) = &mut self.field {
            field.write(words);
        }
    }

    pub fn key(&mut self, key: Key) -> bool {
        if !self.is_writing() {
            return false;
        }
        match (key, &mut self.field) {
            (Key::Press, _) => self.save_name(),
            (Key::Close, Some(field)) => field.close(),
            (Key::Next | Key::Previous, _) => return false,
            (key, Some(field)) => field.key(key),
            _ => {}
        }
        true
    }

    fn turn(&mut self, face: Option<Picture>) {
        self.faces[1] = std::mem::replace(&mut self.faces[0], face);
        self.turned.jump(0.0);
        self.turned.set_target(1.0);
    }

    fn put_on(&self, picture: PathBuf) {
        let Some(profile) = self.profile.clone() else {
            return;
        };
        let (wear, wake) = (self.wear.clone(), self.wake.clone());
        thread::spawn(move || {
            if wear.send(profile.wear(&picture)).is_ok() {
                wake();
            }
        });
    }

    pub fn learn(&mut self) -> bool {
        let mut learned = false;
        while let Some(heard) = self.pictures.news() {
            if let Heard::Picked(Some(picture)) = heard {
                self.put_on(picture);
            }
        }
        while let Ok(worn) = self.worn.try_recv() {
            match worn {
                Ok(face) => {
                    self.turn(Some(face));
                    self.notice = Some(String::new());
                }
                Err(error) => self.notice = Some(format!("Not changed: {error}")),
            }
            learned = true;
        }
        learned
    }

    pub fn step(&mut self, elapsed: f32) {
        self.turned.step(elapsed);
        if self.turned.settled() {
            self.faces[1] = None;
        }
        if let Some(field) = &mut self.field {
            field.step(elapsed);
            if field.closed() {
                self.field = None;
            }
        }
    }

    pub fn settled(&self) -> bool {
        self.turned.settled() && self.field.as_ref().is_none_or(Field::settled)
    }

    pub fn draw(&self, sheet: &mut Sheet) {
        let theme = theme();
        let [x, y, ..] = self.card;
        let round = FACE / 2.0;
        let center = (x + PAD + round, y + TALL / 2.0);
        sheet.path(circle(center, round), None, theme.panel, 1.0);
        let turned = self.turned.value.clamp(0.0, 1.0);
        for (face, share) in self.faces.iter().zip([turned, 1.0 - turned]) {
            if share <= 0.0 {
                continue;
            }
            match face {
                Some(face) => {
                    let frame = [center.0 - round, center.1 - round, FACE, FACE];
                    sheet.picture(face, frame, round, share);
                }
                None => sheet.path(star(center, 18.0, 0.0), None, theme.accent, share),
            }
        }
        let writing = self.field.as_ref().map_or(0.0, Field::shown);
        let [left, top, width, height] = self.name_frame();
        let look = style(20.0, Weight::SEMIBOLD, theme.text, Align::Start);
        let at = (left + 10.0, top + height / 2.0);
        sheet.text_within(self.shown_name(), at, look, width - 10.0, 1.0 - writing);
        if let Some(field) = &self.field {
            field.draw(sheet);
        }
    }
}
