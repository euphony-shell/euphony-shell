use cosmic_text::Weight;
use tiny_skia::PathBuilder;

use crate::{
    canvas::Canvas,
    config::{BUTTON_EDGE, BUTTON_GAP, BUTTON_RADIUS, Rgba},
    text::{Align, Style, Text},
    theme::{ink_on, theme},
};

const GLYPH: f32 = 3.0;
const TITLE_SIZE: f32 = 13.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Minimize,
    Resize,
    Close,
}

pub const BUTTONS: [Button; 3] = [Button::Minimize, Button::Resize, Button::Close];
pub const BUTTONS_WIDTH: f32 = BUTTON_EDGE * 2.0 + BUTTON_GAP * 2.0;

fn from_right(button: Button) -> f32 {
    match button {
        Button::Close => BUTTON_EDGE,
        Button::Resize => BUTTON_EDGE + BUTTON_GAP,
        Button::Minimize => BUTTON_EDGE + BUTTON_GAP * 2.0,
    }
}

pub fn button_at((x, y): (f32, f32), (width, height): (f32, f32)) -> Option<Button> {
    BUTTONS.into_iter().find(|&button| {
        let center = width - from_right(button);
        (center - x).abs() <= BUTTON_GAP / 2.0 && (0.0..height).contains(&y)
    })
}

pub struct Lights {
    pub hover: [f32; 3],
    pub awake: f32,
}

pub fn draw_buttons(canvas: &mut Canvas, right: f32, middle: f32, lights: &Lights, opacity: f32) {
    let hover = lights.hover.map(|hover| hover.clamp(0.0, 1.0));
    let near = hover.into_iter().fold(0.0, f32::max);
    let colors = theme().buttons(lights.awake.max(near));
    for ((button, hover), color) in BUTTONS.into_iter().zip(hover).zip(colors) {
        let (x, y) = (right - from_right(button), middle);
        canvas.circle((x, y), BUTTON_RADIUS + hover, color, opacity);
        let shown = near * (0.55 + 0.45 * hover) * opacity;
        if shown <= 0.0 {
            continue;
        }
        let mut path = PathBuilder::new();
        match button {
            Button::Minimize => {
                path.move_to(x - GLYPH, y);
                path.line_to(x + GLYPH, y);
            }
            Button::Resize => {
                let half = GLYPH * 0.8;
                path.move_to(x - half, y - half);
                path.line_to(x + half, y - half);
                path.line_to(x + half, y + half);
                path.line_to(x - half, y + half);
                path.close();
            }
            Button::Close => {
                let half = GLYPH * 0.8;
                path.move_to(x - half, y - half);
                path.line_to(x + half, y + half);
                path.move_to(x + half, y - half);
                path.line_to(x - half, y + half);
            }
        }
        if let Some(path) = path.finish() {
            canvas.stroke(&path, 1.4, ink_on(color), shown);
        }
    }
}

pub fn draw_title(
    canvas: &mut Canvas,
    text: &mut Text,
    title: &str,
    position: (f32, f32),
    color: Rgba,
    opacity: f32,
) {
    let style = Style {
        size: TITLE_SIZE,
        weight: Weight::MEDIUM,
        color,
        align: Align::Start,
        floating: false,
    };
    text.draw(canvas, title, position, style, opacity);
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: (f32, f32) = (1920.0, 32.0);

    #[test]
    fn buttons_sit_at_the_right_end() {
        let at = |from_right: f32, y: f32| button_at((BAR.0 - from_right, y), BAR);
        assert_eq!(at(BUTTON_EDGE, 16.0), Some(Button::Close));
        assert_eq!(at(BUTTON_EDGE + BUTTON_GAP, 16.0), Some(Button::Resize));
        assert_eq!(
            at(BUTTON_EDGE + BUTTON_GAP * 2.0, 16.0),
            Some(Button::Minimize)
        );
        assert_eq!(at(960.0, 16.0), None);
        assert_eq!(at(BUTTON_EDGE, 90.0), None);
    }
}
