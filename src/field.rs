use std::ops::Range;

use cosmic_text::Weight;

use crate::{
    app::Key,
    sheet::{Frame, Sheet},
    spring::{Glider, Spring},
    text::{Align, Style, Text},
    theme::theme,
    widgets::{holds, outline, style},
};

const INSET: f32 = 10.0;
const RADIUS: f32 = 8.0;
const SPARE: f32 = 4.0;
const LONGEST: usize = 255;

pub struct Field {
    words: String,
    caret: usize,
    other: usize,
    shown: Spring,
    from: Spring,
    to: Spring,
    slide: Spring,
    card: Glider,
    frame: Frame,
    click: Option<f32>,
    placed: bool,
    refused: Option<char>,
}

fn look() -> Style {
    style(13.0, Weight::MEDIUM, theme().text, Align::Start)
}

impl Field {
    pub fn new(words: String, chosen: usize) -> Self {
        let mut field = Self {
            caret: words.floor_char_boundary(chosen),
            other: 0,
            words,
            shown: Spring::default(),
            from: Spring::default(),
            to: Spring::default(),
            slide: Spring::default(),
            card: Glider::default(),
            frame: [0.0; 4],
            click: None,
            placed: false,
            refused: Some('/'),
        };
        field.shown.set_target(1.0);
        field
    }

    pub fn for_any_words(self) -> Self {
        Self {
            refused: None,
            ..self
        }
    }

    pub fn words(&self) -> &str {
        &self.words
    }

    pub fn is_open(&self) -> bool {
        self.shown.target() == 1.0
    }

    pub fn close(&mut self) {
        self.shown.set_target(0.0);
    }

    pub fn closed(&self) -> bool {
        self.shown.rests_at(false)
    }

    pub fn shown(&self) -> f32 {
        self.shown.value.clamp(0.0, 1.0)
    }

    pub fn frame(&self) -> Frame {
        self.frame
    }

    pub fn holds(&self, at: (f32, f32)) -> bool {
        holds(self.frame, at)
    }

    pub fn press(&mut self, (x, _): (f32, f32)) {
        self.click = Some(x);
    }

    fn chosen(&self) -> Range<usize> {
        self.caret.min(self.other)..self.caret.max(self.other)
    }

    fn stand(&mut self, at: usize) {
        (self.caret, self.other) = (at, at);
    }

    fn beside(&self, right: bool) -> usize {
        if right {
            let next = self.words[self.caret..].chars().next();
            self.caret + next.map_or(0, char::len_utf8)
        } else {
            let last = self.words[..self.caret].chars().next_back();
            self.caret - last.map_or(0, char::len_utf8)
        }
    }

    pub fn write(&mut self, words: &str) {
        let chosen = self.chosen();
        let words: String = words
            .chars()
            .filter(|letter| !letter.is_control() && Some(*letter) != self.refused)
            .collect();
        if self.words.len() - chosen.len() + words.len() <= LONGEST {
            self.words.replace_range(chosen.clone(), &words);
            self.stand(chosen.start + words.len());
        }
    }

    fn erase(&mut self, right: bool) {
        if self.chosen().is_empty() {
            self.other = self.beside(right);
        }
        self.write("");
    }

    pub fn key(&mut self, key: Key) {
        let chosen = self.chosen();
        match key {
            Key::Letter(letter) => self.write(letter.encode_utf8(&mut [0; 4])),
            Key::Space => self.write(" "),
            Key::Erase => self.erase(false),
            Key::Delete => self.erase(true),
            Key::Left if !chosen.is_empty() => self.stand(chosen.start),
            Key::Right if !chosen.is_empty() => self.stand(chosen.end),
            Key::Left => self.stand(self.beside(false)),
            Key::Right => self.stand(self.beside(true)),
            Key::First | Key::Up => self.stand(0),
            Key::Last | Key::Down => self.stand(self.words.len()),
            Key::Control('a') => (self.other, self.caret) = (0, self.words.len()),
            _ => {}
        }
    }

    pub fn needs(&self, text: &mut Text) -> f32 {
        (text.width(&self.words, look()) + INSET * 2.0 + SPARE).ceil()
    }

    pub fn arrange(&mut self, text: &mut Text, frame: Frame) {
        if self.placed && frame[1] == self.frame[1] {
            self.card.head_to(frame);
        } else {
            self.card.jump(frame);
        }
        self.frame = frame;
        let look = look();
        let room = (frame[2] - INSET * 2.0).max(1.0);
        if let Some(x) = self.click.take() {
            let x = x - frame[0] - INSET + self.slide.value;
            let ends = self.words.char_indices().map(|(at, _)| at);
            let ends = ends.chain([self.words.len()]);
            let mut far = |at: &usize| (text.width(&self.words[..*at], look) - x).abs();
            let near = ends.map(|at| (far(&at), at));
            let near = near.min_by(|(one, _), (other, _)| one.total_cmp(other));
            self.stand(near.map_or(0, |(_, at)| at));
        }
        let mut place = |at: usize| text.width(&self.words[..at], look);
        let (from, to) = (place(self.other), place(self.caret));
        let whole = place(self.words.len());
        let slide = self.slide.target();
        let slide = slide
            .clamp((to - room).max(0.0), to)
            .min((whole - room).max(0.0));
        let springs = [&mut self.from, &mut self.to, &mut self.slide];
        for (spring, value) in springs.into_iter().zip([from, to, slide]) {
            if self.placed {
                spring.set_target(value);
            } else {
                spring.jump(value);
            }
        }
        self.placed = true;
    }

    pub fn step(&mut self, elapsed: f32) {
        self.shown.step(elapsed);
        for spring in [&mut self.from, &mut self.to, &mut self.slide] {
            spring.step_pixels(elapsed);
        }
        self.card.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        let springs = [&self.shown, &self.from, &self.to, &self.slide];
        self.card.settled() && springs.into_iter().all(Spring::settled)
    }

    pub fn draw(&self, sheet: &mut Sheet) {
        let theme = theme();
        let shown = self.shown.value.clamp(0.0, 1.0);
        let [x, y, width, height] = self.card.frame();
        let near = 0.85 + 0.15 * shown;
        let across = width * near;
        let frame = [x + (width - across) / 2.0, y, across, height];
        sheet.panel(frame, RADIUS, theme.card, shown);
        let edge = outline(frame, RADIUS);
        sheet.path(edge, Some(1.5), theme.accent, shown);
        let inside = [frame[0] + 4.0, y, (across - 8.0).max(1.0), height];
        sheet.within(inside, |sheet| {
            let left = x + INSET - self.slide.value;
            let middle = y + height / 2.0;
            let (from, to) = (self.from.value, self.to.value);
            let chosen = [left + from.min(to), middle - 9.0, (to - from).abs(), 18.0];
            if chosen[2] > 0.5 {
                sheet.panel(chosen, 3.0, theme.accent, 0.35 * shown);
            }
            sheet.text(&self.words, (left, middle), look(), shown);
            let caret = [left + to - 1.0, middle - 8.0, 2.0, 16.0];
            sheet.panel(caret, 1.0, theme.accent, shown);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(field: &mut Field, keys: &[Key]) -> String {
        for key in keys {
            field.key(*key);
        }
        field.words().to_owned()
    }

    #[test]
    fn typing_replaces_what_is_chosen() {
        let mut field = Field::new("notes.txt".into(), 5);
        assert_eq!(typed(&mut field, &[Key::Letter('é')]), "é.txt");
        let keys = [
            Key::Space,
            Key::Letter('b'),
            Key::Left,
            Key::Left,
            Key::Delete,
        ];
        assert_eq!(typed(&mut field, &keys), "éb.txt");
        assert_eq!(typed(&mut field, &[Key::Erase, Key::Erase]), "b.txt");
        assert_eq!(typed(&mut field, &[Key::Last, Key::Erase]), "b.tx");
        assert_eq!(typed(&mut field, &[Key::Control('a'), Key::Delete]), "");
        assert_eq!(typed(&mut field, &[Key::Erase, Key::Right]), "");
        field.write("one\n/two");
        assert_eq!(field.words(), "onetwo");
        field.write(&"x".repeat(LONGEST));
        assert_eq!(field.words(), "onetwo");
    }

    #[test]
    fn arrows_leave_the_choice_at_its_edge() {
        let mut field = Field::new("notes.txt".into(), 5);
        typed(&mut field, &[Key::Right, Key::Letter('!')]);
        assert_eq!(field.words(), "notes!.txt");
        typed(
            &mut field,
            &[Key::Control('a'), Key::Left, Key::Letter('!')],
        );
        assert_eq!(field.words(), "!notes!.txt");
    }

    #[test]
    fn a_click_puts_the_caret_between_two_letters() {
        let mut text = Text::new().unwrap();
        let mut field = Field::new("mmmmmmmm".into(), 8);
        let frame = [100.0, 0.0, 300.0, 28.0];
        field.arrange(&mut text, frame);
        let letter = text.width("m", look());
        field.press((100.0 + INSET + letter * 3.2, 14.0));
        field.arrange(&mut text, frame);
        assert_eq!(typed(&mut field, &[Key::Letter('i')]), "mmmimmmmm");
        field.press((0.0, 14.0));
        field.arrange(&mut text, frame);
        assert_eq!(typed(&mut field, &[Key::Letter('i')]), "immmimmmmm");
    }
}
