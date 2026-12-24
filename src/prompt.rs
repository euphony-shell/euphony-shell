use cosmic_text::Weight;

use crate::{
    agent::Ask,
    canvas::Canvas,
    caret,
    config::{
        CARET_GAP, PROMPT_DOTS, PROMPT_FIELD, PROMPT_LINES, PROMPT_TITLE, PROMPT_WIDTH, WRONG,
    },
    text::{Align, Style, Text},
    theme::theme,
};

const EDGE: f32 = 28.0;
const TITLE: f32 = 30.0;
const FIRST_LINE: f32 = 54.0;
const LINE: f32 = 18.0;
const FIELD_GAP: f32 = 4.0;
const FIELD_RADIUS: f32 = 12.0;
const HINT_ROOM: f32 = 44.0;
const DOT: f32 = 3.5;
const DOT_STEP: f32 = 14.0;

const READY: &str = "Enter to allow, Esc to cancel";
const CHECKING: &str = "Checking";
const REFUSED: &str = "That did not work, try again";

pub struct Prompt {
    lines: Vec<String>,
    field: String,
    hint: String,
    wrong: bool,
}

impl Prompt {
    pub fn new(text: &mut Text, ask: &Ask) -> Self {
        let room = PROMPT_WIDTH - EDGE * 2.0;
        Self {
            lines: text.wrap(&ask.message, body(), room, PROMPT_LINES),
            field: format!("Password for {}", ask.user),
            hint: READY.into(),
            wrong: false,
        }
    }

    pub fn check(&mut self) {
        self.hint = CHECKING.into();
        self.wrong = false;
    }

    pub fn refuse(&mut self, text: &mut Text, word: Option<String>) {
        let word = word.unwrap_or_else(|| REFUSED.into());
        let room = PROMPT_WIDTH - EDGE * 2.0;
        self.hint = text.wrap(&word, hint(WRONG), room, 1).concat();
        self.wrong = true;
    }

    pub fn size(&self) -> (f32, f32) {
        let field = self.field_top();
        (PROMPT_WIDTH, field + PROMPT_FIELD + HINT_ROOM)
    }

    fn field_top(&self) -> f32 {
        FIRST_LINE + LINE * self.lines.len() as f32 + FIELD_GAP
    }

    pub fn draw(
        &self,
        canvas: &mut Canvas,
        text: &mut Text,
        (center, top): (f32, f32),
        (letters, caret): (f32, f32),
        opacity: f32,
    ) {
        let left = center - PROMPT_WIDTH / 2.0 + EDGE;
        text.draw(canvas, PROMPT_TITLE, (left, top + TITLE), title(), opacity);
        for (index, line) in self.lines.iter().enumerate() {
            let middle = top + FIRST_LINE + LINE * index as f32;
            text.draw(canvas, line, (left, middle), body(), opacity);
        }
        let field = top + self.field_top();
        let width = PROMPT_WIDTH - EDGE * 2.0;
        let frame = [left, field, width, PROMPT_FIELD];
        canvas.rounded(frame, FIELD_RADIUS, theme().raised, opacity);
        let middle = field + PROMPT_FIELD / 2.0;
        let empty = (1.0 - letters).clamp(0.0, 1.0);
        if empty > 0.0 {
            let at = (left + 14.0, middle);
            text.draw(canvas, &self.field, at, body(), opacity * empty);
        }
        for dot in 0..PROMPT_DOTS {
            let shown = (letters - dot as f32).clamp(0.0, 1.0);
            if shown > 0.0 {
                let place = (left + 18.0 + dot as f32 * DOT_STEP, middle);
                canvas.circle(place, DOT * shown, theme().text, opacity * shown);
            }
        }
        let end = left + 14.0 - CARET_GAP + letters.max(0.0) * DOT_STEP;
        caret::draw(canvas, (end, middle), 13.0, opacity * caret);
        let color = if self.wrong { WRONG } else { theme().muted };
        let at = (left, field + PROMPT_FIELD + HINT_ROOM / 2.0 - 2.0);
        text.draw(canvas, &self.hint, at, hint(color), opacity);
    }
}

fn title() -> Style {
    style(15.0, Weight::SEMIBOLD, theme().text)
}

fn body() -> Style {
    style(13.0, Weight::MEDIUM, theme().muted)
}

fn hint(color: crate::config::Rgba) -> Style {
    style(12.0, Weight::MEDIUM, color)
}

fn style(size: f32, weight: Weight, color: crate::config::Rgba) -> Style {
    Style {
        size,
        weight,
        color,
        align: Align::Start,
        floating: false,
    }
}
