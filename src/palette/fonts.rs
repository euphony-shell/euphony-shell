use std::{
    sync::mpsc::{self, Receiver},
    thread,
};

use cosmic_text::Weight;

use super::{Id, Palette};
use crate::{
    app::Waker,
    book::{PAD, Sketch},
    canvas::{Canvas, STAR_TURN, star},
    config::Rgba,
    form::{Kind, Place},
    image::{Image, Picture},
    mono::{self, Family},
    sheet::{Frame, Sheet},
    spring::Spring,
    text::{Align, Text},
    theme::{shade, theme},
    widgets::style,
};

const ROW: f32 = 34.0;
const SAMPLE: (usize, usize) = (420, 30);
const LETTERS: f32 = 15.0;
const USUAL: &str = "Usual";

pub(super) struct Sample {
    pub family: Option<Family>,
    name: String,
    picture: Option<Picture>,
}

pub(super) struct Fonts {
    pub list: Vec<Sample>,
    arriving: Option<Receiver<Vec<Sample>>>,
    ink: Rgba,
    growth: Spring,
    shown: Spring,
}

fn sample(family: Family, ink: Rgba) -> Option<Sample> {
    let mut text = Text::open(Some(&family))?;
    if text.family() != family.name {
        return None;
    }
    let (width, height) = SAMPLE;
    let mut pixels = vec![0; width * height * 4];
    let mut touched = Vec::new();
    let mut canvas = Canvas::new(&mut pixels, width as u32, height as u32, &mut touched)?;
    let place = (0.0, height as f32 / 2.0);
    let look = style(LETTERS, Weight::MEDIUM, ink, Align::Start);
    text.draw(&mut canvas, &family.name, place, look, 1.0);
    drop(canvas);
    let pixels = pixels.as_chunks::<4>().0.to_vec();
    if pixels.iter().all(|pixel| pixel[3] == 0) {
        return None;
    }
    Some(Sample {
        name: family.name.clone(),
        family: Some(family),
        picture: Some(Picture::new(Image {
            pixels,
            width,
            height,
        })),
    })
}

impl Fonts {
    pub fn new() -> Self {
        Self {
            list: vec![Sample {
                family: None,
                name: USUAL.into(),
                picture: None,
            }],
            arriving: None,
            ink: [0; 4],
            growth: Spring::default(),
            shown: Spring::default(),
        }
    }

    pub fn look(&mut self, wake: &Waker) {
        let ink = theme().text;
        if self.arriving.is_some() || self.ink == ink {
            return;
        }
        self.ink = ink;
        let (tell, arriving) = mpsc::channel();
        self.arriving = Some(arriving);
        let wake = wake.clone();
        thread::spawn(move || {
            let families = mono::all_families().into_iter();
            let samples = families.filter_map(|family| sample(family, ink));
            let _ = tell.send(samples.collect());
            wake();
        });
    }

    pub fn hear(&mut self) -> bool {
        let Some(samples) = self.arriving.as_ref().and_then(|it| it.try_recv().ok()) else {
            return false;
        };
        self.arriving = None;
        self.list.truncate(1);
        self.list.extend(samples);
        self.shown.set_target(1.0);
        true
    }

    pub fn step(&mut self, elapsed: f32) -> bool {
        self.shown.step(elapsed);
        let growing = !self.growth.settled();
        self.growth.step_pixels(elapsed);
        growing
    }

    pub fn settled(&self) -> bool {
        self.growth.settled() && self.shown.settled()
    }

    pub fn sketch(&mut self, sketch: &mut Sketch<Id>) {
        sketch.card(|sketch| {
            let (left, top) = (sketch.left + PAD / 2.0, sketch.y + PAD / 2.0);
            let width = sketch.width - PAD;
            for index in 0..self.list.len() {
                let frame = [left, top + ROW * index as f32, width, ROW];
                let place = Place::new(frame, 8.0);
                sketch.control(Id::Font(index), Kind::Drawn, place);
            }
            let height = ROW * self.list.len() as f32 + PAD;
            if self.growth.value == 0.0 {
                self.growth.jump(height);
            } else {
                self.growth.set_target(height);
            }
            sketch.y += self.growth.value;
        });
    }

    pub fn draw(&self, sheet: &mut Sheet, index: usize, frame: Frame, (heat, mark): (f32, f32)) {
        let theme = theme();
        let sample = &self.list[index];
        let [x, y, width, height] = frame;
        let mark = mark.clamp(0.0, 1.0);
        let before = sheet.opacity;
        if index > 0 {
            sheet.opacity *= self.shown.value.clamp(0.0, 1.0);
        }
        sheet.panel(frame, 8.0, theme.text, 0.06 * heat + 0.05 * mark);
        let middle = y + height / 2.0;
        let shape = star(
            (x + width - 18.0, middle),
            6.0 * mark.max(0.1),
            mark * STAR_TURN,
        );
        sheet.path(shape, None, theme.accent, mark);
        let start = (x + PAD / 2.0).round();
        match &sample.picture {
            Some(picture) => {
                let (across, down) = (SAMPLE.0 as f32, SAMPLE.1 as f32);
                let room = [start, y, width - PAD - 28.0, height];
                let place = [start, (middle - down / 2.0).round(), across, down];
                let strength = 0.78 + 0.22 * heat.max(mark);
                sheet.within(room, |sheet| sheet.picture(picture, place, 0.0, strength));
            }
            None => {
                let color = shade(theme.muted, theme.text, heat.max(mark));
                let look = style(LETTERS, Weight::MEDIUM, color, Align::Start);
                sheet.text(&sample.name, (start, middle), look, 1.0);
            }
        }
        sheet.opacity = before;
    }
}

impl Palette {
    pub(super) fn font_values(&self) -> impl Iterator<Item = (Id, f32)> {
        let worn = self.style.font.as_ref().map(|font| &font.name);
        self.fonts
            .list
            .iter()
            .enumerate()
            .map(move |(index, sample)| {
                let name = sample.family.as_ref().map(|family| &family.name);
                (Id::Font(index), f32::from(name == worn))
            })
    }

    pub(super) fn hear_fonts(&mut self) {
        if self.fonts.hear() {
            self.book.spoil();
        }
    }
}
