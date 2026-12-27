use cosmic_text::Weight;

use crate::{
    app::{Key, Point},
    form::{Form, Kind, Place},
    sheet::Sheet,
    spring::Spring,
    text::{Align, Text},
    theme::{shade, theme},
    widgets::{lift, style},
};

const WIDTH: f32 = 420.0;
const INSET: f32 = 22.0;
const BUTTON: (f32, f32) = (32.0, 9.0);
const SWITCH: (f32, f32) = (38.0, 22.0);
const LINE: f32 = 19.0;
const RADIUS: f32 = 16.0;
const RISE: f32 = 14.0;
const SHADOW: [u8; 4] = [0, 0, 0, 255];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Button(usize),
    Always,
}

pub struct Question {
    title: String,
    words: &'static str,
    buttons: &'static [&'static str],
    safe: usize,
    more: bool,
    lines: Vec<String>,
    size: (f32, f32),
    top: f32,
    form: Form<Part>,
    always: bool,
    open: Spring,
}

impl Question {
    pub fn new(
        title: String,
        words: &'static str,
        buttons: &'static [&'static str],
        safe: usize,
    ) -> Self {
        let mut question = Self {
            title,
            words,
            buttons,
            safe,
            more: false,
            lines: Vec::new(),
            size: (0.0, 0.0),
            top: 0.0,
            form: Form::default(),
            always: false,
            open: Spring::default(),
        };
        question.open.set_target(1.0);
        question
    }

    pub fn with_more(self, more: bool) -> Self {
        Self { more, ..self }
    }

    pub fn always(&self) -> bool {
        self.always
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

    pub fn arrange(&mut self, text: &mut Text, size: (f32, f32)) {
        if self.size == size {
            return;
        }
        let first = self.lines.is_empty();
        self.size = size;
        let width = WIDTH.min(size.0 - 24.0);
        let look = style(13.0, Weight::MEDIUM, [0; 4], Align::Start);
        self.lines = text.wrap(self.words, look, width - INSET * 2.0, 4);
        let (left, tall) = (((size.0 - width) / 2.0).round(), self.height());
        self.top = ((size.1 - tall) / 2.0).round();
        let bottom = self.top + tall - INSET;
        let look = style(13.0, Weight::SEMIBOLD, [0; 4], Align::Center);
        let mut right = left + width - INSET;
        let mut places = Vec::new();
        for (index, name) in self.buttons.iter().enumerate().rev() {
            let across = (text.width(name, look) + 30.0).round();
            let frame = [right - across, bottom - BUTTON.0, across, BUTTON.0];
            right -= across + BUTTON.1;
            let place = Place::new(frame, BUTTON.0 / 2.0);
            places.insert(0, (Part::Button(index), Kind::Button(name), place));
        }
        if self.more {
            let y = bottom - BUTTON.0 - 18.0 - SWITCH.1;
            let frame = [left + width - INSET - SWITCH.0, y, SWITCH.0, SWITCH.1];
            let reach = [left + INSET, y, width - INSET * 2.0, SWITCH.1];
            let place = Place::new(frame, SWITCH.1 / 2.0).reaching(reach);
            places.push((Part::Always, Kind::Switch, place));
        }
        self.form.lay(places);
        if first {
            self.form.focus_on(Part::Button(self.safe));
        }
    }

    fn height(&self) -> f32 {
        let more = if self.more { SWITCH.1 + 18.0 } else { 0.0 };
        INSET * 2.0 + 24.0 + LINE * self.lines.len() as f32 + 18.0 + more + BUTTON.0
    }

    fn take(&mut self, pushed: Option<(Part, f32)>) -> Option<usize> {
        match pushed? {
            (Part::Button(index), _) => return Some(index),
            (Part::Always, value) => self.always = value > 0.5,
        }
        None
    }

    pub fn point(&mut self, at: Option<Point>) {
        self.form.point(at);
    }

    pub fn press(&mut self, at: Point) -> Option<usize> {
        let pushed = self.form.press(at);
        self.take(pushed)
    }

    pub fn release(&mut self) {
        self.form.release();
    }

    pub fn key(&mut self, key: Key) -> Option<usize> {
        match key {
            Key::Next | Key::Right | Key::Down => {
                self.form.advance(true, |_| true);
            }
            Key::Previous | Key::Left | Key::Up => {
                self.form.advance(false, |_| true);
            }
            Key::Press | Key::Space => {
                let pushed = self.form.push();
                return self.take(pushed);
            }
            _ => {}
        }
        None
    }

    pub fn step(&mut self, elapsed: f32) {
        self.open.step(elapsed);
        self.form.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.open.settled() && self.form.settled()
    }

    pub fn draw(&self, sheet: &mut Sheet) {
        let theme = theme();
        let open = self.open.value.clamp(0.0, 1.0);
        let before = (sheet.opacity, sheet.shift);
        sheet.opacity *= open;
        let veil = shade(theme.backdrop, SHADOW, 0.6);
        sheet.panel([0.0, 0.0, self.size.0, self.size.1], 0.0, veil, 0.6);
        sheet.shift.1 += (RISE * (1.0 - open)).round();
        let width = WIDTH.min(self.size.0 - 24.0);
        let left = ((self.size.0 - width) / 2.0).round();
        let card = [left, self.top, width, self.height()];
        let ground = theme.card;
        lift(sheet, card, RADIUS, 1.0);
        let (x, room) = (left + INSET, width - INSET * 2.0);
        let look = style(15.0, Weight::SEMIBOLD, theme.text, Align::Start);
        let y = self.top + INSET + 8.0;
        sheet.text_within(&self.title, (x, y), look, room, 1.0);
        let look = style(13.0, Weight::MEDIUM, theme.muted, Align::Start);
        for (index, line) in self.lines.iter().enumerate() {
            let y = self.top + INSET + 24.0 + LINE * (index as f32 + 0.5);
            sheet.text(line, (x, y), look, 1.0);
        }
        for index in 0..self.buttons.len() {
            self.form.draw(sheet, Part::Button(index), ground, 1.0);
        }
        if let Some([_, y, _, height]) = self.form.frame(Part::Always) {
            self.form.draw(sheet, Part::Always, ground, 1.0);
            let look = style(13.0, Weight::MEDIUM, theme.text, Align::Start);
            sheet.text("Do the same for the rest", (x, y + height / 2.0), look, 1.0);
        }
        self.form.draw_ring(sheet);
        (sheet.opacity, sheet.shift) = before;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_answers_with_the_safe_button_until_another_is_chosen() {
        let mut text = Text::new().unwrap();
        let ask =
            |more| Question::new("Gone?".into(), "For good.", &["No", "Yes"], 0).with_more(more);
        let mut question = ask(false);
        question.arrange(&mut text, (600.0, 400.0));
        assert_eq!(question.key(Key::Press), Some(0));
        question.key(Key::Right);
        assert_eq!(question.key(Key::Press), Some(1));
        let mut question = ask(true);
        question.arrange(&mut text, (600.0, 400.0));
        question.key(Key::Previous);
        assert_eq!((question.key(Key::Space), question.always()), (None, true));
        question.key(Key::Next);
        assert_eq!(question.key(Key::Press), Some(0));
        assert_eq!(question.press((5.0, 5.0)), None);
    }
}
