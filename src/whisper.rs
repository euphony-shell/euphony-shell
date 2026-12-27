use cosmic_text::Weight;

use crate::{
    sheet::Sheet,
    spring::Spring,
    text::Align,
    theme::theme,
    widgets::{lift, style},
};

const TALL: f32 = 34.0;
const RISE: f32 = 8.0;

#[derive(Default)]
pub struct Whisper {
    words: String,
    shown: Spring,
}

impl Whisper {
    pub fn tell(&mut self, words: impl Into<String>) {
        self.words = words.into();
        self.shown.set_target(1.0);
    }

    pub fn hush(&mut self) {
        self.shown.set_target(0.0);
    }

    pub fn words(&self) -> Option<&str> {
        (self.shown.target() == 1.0).then_some(&self.words)
    }

    pub fn step(&mut self, elapsed: f32) {
        self.shown.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.shown.settled()
    }

    pub fn draw(&self, sheet: &mut Sheet, (middle, top): (f32, f32)) {
        let shown = self.shown.value.clamp(0.0, 1.0);
        if shown <= 0.0 {
            return;
        }
        let look = style(12.5, Weight::SEMIBOLD, theme().text, Align::Center);
        let across = (sheet.width(&self.words, look) + 32.0).round();
        let top = top + (RISE * (1.0 - shown)).round();
        let frame = [(middle - across / 2.0).round(), top, across, TALL];
        lift(sheet, frame, TALL / 2.0, shown);
        sheet.text(&self.words, (middle, top + TALL / 2.0), look, shown);
    }
}
