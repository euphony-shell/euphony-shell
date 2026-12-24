use cosmic_text::Weight;
use tiny_skia::{Path, PathBuilder};

use crate::{
    canvas::Canvas,
    clock::LocalTime,
    config::{
        ACCENT, BACKGROUND, BUTTON_EDGE, BUTTON_GAP, BUTTON_RADIUS, COLLAPSED, DOT_RADIUS,
        DOTS_VISIBLE, EXPANDED, FOREGROUND, MUTED, ON_ACCENT, Rgba, SWELL, Shape, TITLE_LEFT,
    },
    text::{Align, Style, Text},
};

const CELL_WIDTH: f32 = 31.0;
const CELL_HEIGHT: f32 = 23.0;
const CALENDAR_RIGHT: f32 = 26.0;
const CONTENT_LEFT: f32 = 32.0;
const GLYPH: f32 = 4.5;
const HIDING: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Minimize,
    Resize,
    Close,
}

pub const BUTTONS: [Button; 3] = [Button::Minimize, Button::Resize, Button::Close];

pub struct Look<'a> {
    pub width: f32,
    pub open: f32,
    pub wide: f32,
    pub away: f32,
    pub hover: [f32; 3],
    pub swell: f32,
    pub stars: f32,
    pub title: &'a str,
}

pub fn shape_at(progress: f32) -> Shape {
    let mix = |from: f32, to: f32| from + (to - from) * progress;
    Shape {
        width: mix(COLLAPSED.width, EXPANDED.width),
        height: mix(COLLAPSED.height, EXPANDED.height),
        radius: mix(COLLAPSED.radius, EXPANDED.radius),
        ear: mix(COLLAPSED.ear, EXPANDED.ear),
    }
}

fn button_center(button: Button, width: f32) -> (f32, f32) {
    let from_right = match button {
        Button::Close => BUTTON_EDGE,
        Button::Resize => BUTTON_EDGE + BUTTON_GAP,
        Button::Minimize => BUTTON_EDGE + BUTTON_GAP * 2.0,
    };
    (width - from_right, COLLAPSED.height / 2.0)
}

pub fn button_at((x, y): (f32, f32), width: f32) -> Option<Button> {
    BUTTONS.into_iter().find(|&button| {
        let center = button_center(button, width);
        (center.0 - x).abs() <= BUTTON_GAP / 2.0 && (0.0..COLLAPSED.height).contains(&y)
    })
}

pub fn draw(canvas: &mut Canvas, text: &mut Text, now: &LocalTime, look: &Look) {
    let top = -look.away * (COLLAPSED.height + HIDING);
    let center = look.width / 2.0;
    let mut panel = shape_at(look.open);
    panel.width += SWELL.0 * look.swell;
    panel.height += SWELL.1 * look.swell;
    let narrow = COLLAPSED.width + SWELL.0 * look.swell * (1.0 - look.wide);
    let bar = Shape {
        width: narrow + (look.width - narrow) * look.wide,
        height: COLLAPSED.height + SWELL.1 * look.swell * (1.0 - look.wide),
        radius: COLLAPSED.radius * (1.0 - look.wide).max(0.0),
        ear: COLLAPSED.ear * (1.0 - look.wide).max(0.0),
    };
    if let Some(path) = outline(&bar, &panel, center, top) {
        canvas.fill(&path, BACKGROUND, 1.0);
    }

    let shown = ((look.wide - 0.6) / 0.4).clamp(0.0, 1.0);
    if shown > 0.0 {
        draw_bar(canvas, text, look, center - panel.width / 2.0, top, shown);
    }
    let (left, right) = (center - panel.width / 2.0, center + panel.width / 2.0);
    canvas.clip([left, 0.0, right, top + panel.height]);
    let collapsed = (1.0 - look.open * 3.0).clamp(0.0, 1.0);
    if collapsed > 0.0 {
        let style = style(14.0, Weight::SEMIBOLD, FOREGROUND, Align::Center);
        let position = (center, top + panel.height / 2.0);
        text.draw(canvas, &now.time_label(), position, style, collapsed);
        for dot in 0..DOTS_VISIBLE {
            let shown = (look.stars - dot as f32).clamp(0.0, 1.0);
            if shown > 0.0 {
                let place = (center + 32.0 + dot as f32 * 9.0, position.1);
                canvas.circle(place, DOT_RADIUS * shown, ACCENT, collapsed * shown);
            }
        }
    }
    let expanded = ((look.open - 0.45) / 0.5).clamp(0.0, 1.0);
    if expanded > 0.0 {
        let half = EXPANDED.width / 2.0;
        draw_clock(canvas, text, now, center - half + CONTENT_LEFT, expanded);
        let calendar = center + half - CALENDAR_RIGHT - CELL_WIDTH * 7.0;
        draw_calendar(canvas, text, now, calendar, expanded);
    }
}

fn draw_bar(canvas: &mut Canvas, text: &mut Text, look: &Look, limit: f32, top: f32, opacity: f32) {
    canvas.clip([TITLE_LEFT, 0.0, limit - TITLE_LEFT, COLLAPSED.height]);
    let title = style(13.0, Weight::MEDIUM, FOREGROUND, Align::Start);
    let position = (TITLE_LEFT, top + COLLAPSED.height / 2.0);
    text.draw(canvas, look.title, position, title, opacity);
    canvas.clip([0.0, 0.0, look.width, COLLAPSED.height]);
    for (button, hover) in BUTTONS.into_iter().zip(look.hover) {
        let (x, y) = button_center(button, look.width);
        let y = y + top;
        let glow = hover.clamp(0.0, 1.0);
        if glow > 0.0 {
            canvas.circle((x, y), BUTTON_RADIUS, FOREGROUND, 0.16 * glow * opacity);
        }
        let strength = (0.7 + 0.3 * glow) * opacity;
        let mut path = PathBuilder::new();
        match button {
            Button::Minimize => {
                path.move_to(x - GLYPH, y);
                path.line_to(x + GLYPH, y);
            }
            Button::Close => {
                path.move_to(x - GLYPH, y - GLYPH);
                path.line_to(x + GLYPH, y + GLYPH);
                path.move_to(x + GLYPH, y - GLYPH);
                path.line_to(x - GLYPH, y + GLYPH);
            }
            Button::Resize => {
                path.move_to(x - GLYPH, y - GLYPH);
                path.line_to(x + GLYPH, y - GLYPH);
                path.line_to(x + GLYPH, y + GLYPH);
                path.line_to(x - GLYPH, y + GLYPH);
                path.close();
            }
        }
        if let Some(path) = path.finish() {
            canvas.stroke(&path, 1.5, FOREGROUND, strength);
        }
    }
}

fn draw_clock(canvas: &mut Canvas, text: &mut Text, now: &LocalTime, left: f32, opacity: f32) {
    let accent = style(14.0, Weight::SEMIBOLD, ACCENT, Align::Start);
    let time = style(68.0, Weight::SEMIBOLD, FOREGROUND, Align::Start);
    let muted = style(15.0, Weight::MEDIUM, MUTED, Align::Start);
    let date = format!("{} {} {}", now.day, now.month_name(), now.year);
    text.draw(canvas, now.weekday_name(), (left, 62.0), accent, opacity);
    text.draw(
        canvas,
        &now.time_label(),
        (left - 4.0, 108.0),
        time,
        opacity,
    );
    text.draw(canvas, &date, (left, 156.0), muted, opacity);
}

fn draw_calendar(canvas: &mut Canvas, text: &mut Text, now: &LocalTime, left: f32, opacity: f32) {
    let column = |index: u32| left + CELL_WIDTH * (index as f32 + 0.5);
    let title = style(14.0, Weight::SEMIBOLD, FOREGROUND, Align::Center);
    let middle = left + CELL_WIDTH * 3.5;
    text.draw(canvas, now.month_name(), (middle, 24.0), title, opacity);

    let header = style(11.0, Weight::SEMIBOLD, MUTED, Align::Center);
    for (index, label) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
        text.draw(canvas, label, (column(index as u32), 48.0), header, opacity);
    }

    let first = now.first_weekday();
    for day in 1..=now.days_in_month() {
        let slot = first + day - 1;
        let position = (column(slot % 7), 70.0 + (slot / 7) as f32 * CELL_HEIGHT);
        let color = if day == now.day {
            canvas.circle(position, 11.0, ACCENT, opacity);
            ON_ACCENT
        } else if slot % 7 >= 5 {
            MUTED
        } else {
            FOREGROUND
        };
        let day_style = style(12.0, Weight::MEDIUM, color, Align::Center);
        text.draw(canvas, &day.to_string(), position, day_style, opacity);
    }
}

fn style(size: f32, weight: Weight, color: Rgba, align: Align) -> Style {
    Style {
        size,
        weight,
        color,
        align,
        floating: false,
    }
}

fn outline(bar: &Shape, panel: &Shape, center: f32, top: f32) -> Option<Path> {
    let drop = panel.height - bar.height;
    let joint = panel.ear.min(drop / 2.0);
    let roomy = bar.width >= panel.width + 2.0 * (joint + bar.radius);
    if drop > 1.0 && roomy {
        return hanging(bar, panel, joint, center, top);
    }
    let shape = if bar.width > panel.width { bar } else { panel };
    let (left, right) = (center - shape.width / 2.0, center + shape.width / 2.0);
    let (ear, radius) = (shape.ear, shape.radius);
    let bottom = top + shape.height;
    let mut path = PathBuilder::new();
    path.move_to(left - ear, top);
    path.quad_to(left, top, left, top + ear);
    path.line_to(left, bottom - radius);
    path.quad_to(left, bottom, left + radius, bottom);
    path.line_to(right - radius, bottom);
    path.quad_to(right, bottom, right, bottom - radius);
    path.line_to(right, top + ear);
    path.quad_to(right, top, right + ear, top);
    path.close();
    path.finish()
}

fn hanging(bar: &Shape, panel: &Shape, joint: f32, center: f32, top: f32) -> Option<Path> {
    let (left, right) = (center - bar.width / 2.0, center + bar.width / 2.0);
    let (inner, outer) = (center - panel.width / 2.0, center + panel.width / 2.0);
    let (edge, bottom) = (top + bar.height, top + panel.height);
    let round = panel.radius.min(panel.height - bar.height - joint);
    let (ear, radius) = (bar.ear, bar.radius);
    let mut path = PathBuilder::new();
    path.move_to(left - ear, top);
    path.quad_to(left, top, left, top + ear);
    path.line_to(left, edge - radius);
    path.quad_to(left, edge, left + radius, edge);
    path.line_to(inner - joint, edge);
    path.quad_to(inner, edge, inner, edge + joint);
    path.line_to(inner, bottom - round);
    path.quad_to(inner, bottom, inner + round, bottom);
    path.line_to(outer - round, bottom);
    path.quad_to(outer, bottom, outer, bottom - round);
    path.line_to(outer, edge + joint);
    path.quad_to(outer, edge, outer + joint, edge);
    path.line_to(right - radius, edge);
    path.quad_to(right, edge, right, edge - radius);
    path.line_to(right, top + ear);
    path.quad_to(right, top, right + ear, top);
    path.close();
    path.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: f32 = 1920.0;

    fn bounds(open: f32, wide: f32, away: f32) -> [f32; 4] {
        let panel = shape_at(open);
        let bar = Shape {
            width: COLLAPSED.width + (WIDTH - COLLAPSED.width) * wide,
            height: COLLAPSED.height,
            radius: COLLAPSED.radius * (1.0 - wide),
            ear: COLLAPSED.ear * (1.0 - wide),
        };
        let top = -away * (COLLAPSED.height + HIDING);
        let bounds = outline(&bar, &panel, WIDTH / 2.0, top).unwrap().bounds();
        [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
    }

    #[test]
    fn the_notch_grows_into_a_bar_across_the_screen() {
        assert_eq!(bounds(0.0, 1.0, 0.0), [0.0, 0.0, WIDTH, COLLAPSED.height]);
        assert_eq!(bounds(1.0, 1.0, 0.0), [0.0, 0.0, WIDTH, EXPANDED.height]);
        assert!(bounds(0.0, 0.0, 0.0)[2] < WIDTH / 2.0 + COLLAPSED.width);
    }

    #[test]
    fn nothing_is_left_on_screen_while_hidden() {
        assert!(bounds(0.0, 1.0, 1.0)[3] < 0.0);
    }

    #[test]
    fn widening_never_jumps() {
        let mut last = bounds(0.0, 0.0, 0.0)[2];
        for step in 1..=200 {
            let edge = bounds(0.0, step as f32 / 200.0, 0.0)[2];
            assert!((edge - last).abs() < 8.0);
            last = edge;
        }
    }

    #[test]
    fn buttons_sit_at_the_right_end() {
        assert_eq!(
            button_at((WIDTH - BUTTON_EDGE, 16.0), WIDTH),
            Some(Button::Close)
        );
        let resize = WIDTH - BUTTON_EDGE - BUTTON_GAP;
        assert_eq!(button_at((resize, 16.0), WIDTH), Some(Button::Resize));
        assert_eq!(button_at((WIDTH / 2.0, 16.0), WIDTH), None);
        assert_eq!(button_at((WIDTH - BUTTON_EDGE, 90.0), WIDTH), None);
    }
}
