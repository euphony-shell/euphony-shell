use cosmic_text::Weight;
use tiny_skia::{Path, PathBuilder};

use crate::{
    canvas::Canvas,
    clock::LocalTime,
    config::{
        ACCENT, BACKGROUND, BADGE_RADIUS, COLLAPSED, EXPANDED, FOREGROUND, MUTED, ON_ACCENT, Rgba,
        SURFACE_WIDTH, SWELL, Shape,
    },
    text::{Align, Style, Text},
};

const CELL_WIDTH: f32 = 31.0;
const CELL_HEIGHT: f32 = 23.0;
const CALENDAR_RIGHT: f32 = 26.0;
const CONTENT_LEFT: f32 = 32.0;

pub fn shape_at(progress: f32) -> Shape {
    let mix = |from: f32, to: f32| from + (to - from) * progress;
    Shape {
        width: mix(COLLAPSED.width, EXPANDED.width),
        height: mix(COLLAPSED.height, EXPANDED.height),
        radius: mix(COLLAPSED.radius, EXPANDED.radius),
        ear: mix(COLLAPSED.ear, EXPANDED.ear),
    }
}

pub struct Look {
    pub progress: f32,
    pub swell: f32,
    pub badge: f32,
}

pub fn draw(canvas: &mut Canvas, text: &mut Text, now: &LocalTime, look: &Look) {
    let progress = look.progress;
    let mut shape = shape_at(progress);
    shape.width += SWELL.0 * look.swell;
    shape.height += SWELL.1 * look.swell;
    let center = SURFACE_WIDTH as f32 / 2.0;
    let (left, right) = (center - shape.width / 2.0, center + shape.width / 2.0);
    if let Some(path) = outline(&shape, left, right) {
        canvas.fill(&path, BACKGROUND, 1.0);
    }
    canvas.clip([left, 0.0, right, shape.height]);

    let collapsed = (1.0 - progress * 3.0).clamp(0.0, 1.0);
    if collapsed > 0.0 {
        let style = style(14.0, Weight::SEMIBOLD, FOREGROUND, Align::Center);
        let position = (center, shape.height / 2.0);
        text.draw(canvas, &now.time_label(), position, style, collapsed);
        let badge = look.badge.clamp(0.0, 1.0);
        if badge > 0.0 {
            let place = (right - 18.0, shape.height / 2.0);
            canvas.circle(place, BADGE_RADIUS * badge, ACCENT, collapsed * badge);
        }
    }
    let expanded = ((progress - 0.45) / 0.5).clamp(0.0, 1.0);
    if expanded > 0.0 {
        let half = EXPANDED.width / 2.0;
        draw_clock(canvas, text, now, center - half + CONTENT_LEFT, expanded);
        let calendar = center + half - CALENDAR_RIGHT - CELL_WIDTH * 7.0;
        draw_calendar(canvas, text, now, calendar, expanded);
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

fn outline(shape: &Shape, left: f32, right: f32) -> Option<Path> {
    let Shape {
        height,
        radius,
        ear,
        ..
    } = *shape;
    let mut path = PathBuilder::new();
    path.move_to(left - ear, 0.0);
    path.quad_to(left, 0.0, left, ear);
    path.line_to(left, height - radius);
    path.quad_to(left, height, left + radius, height);
    path.line_to(right - radius, height);
    path.quad_to(right, height, right, height - radius);
    path.line_to(right, ear);
    path.quad_to(right, 0.0, right + ear, 0.0);
    path.close();
    path.finish()
}
