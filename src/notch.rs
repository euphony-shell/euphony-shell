use cosmic_text::Weight;
use tiny_skia::{Path, PathBuilder, Transform};

use crate::{
    canvas::Canvas,
    clock::LocalTime,
    config::{
        CHOOSING_WIDTH, COLLAPSED, DOT_RADIUS, DOT_STEP, DOTS_AWAY, DOTS_AWAY_FROM_HALF,
        DOTS_VISIBLE, EXPANDED, FILM_COLOR, GREETING_WIDTH, LEVEL_SIZE, NOTE_ICON, NOTE_LINES,
        NOTE_RADIUS, NOTE_WIDTH, PAGE_SLIDE, Rgba, SWELL, Shape, TITLE_LEFT,
    },
    controls::{self, Lights},
    gate,
    glass::{Pane, pane},
    image::Image,
    knobs::{self, Dial},
    level::Level,
    live::Live,
    notes::Note,
    power,
    prompt::Prompt,
    style::seat,
    text::{Align, Style, Text},
    theme::theme,
};

const CELL_WIDTH: f32 = 31.0;
const CELL_HEIGHT: f32 = 23.0;
const CALENDAR_RIGHT: f32 = 26.0;
const CONTENT_LEFT: f32 = 32.0;
const HIDING: f32 = 12.0;
const CURVE: f32 = 0.85;
const NOTE_TOP: f32 = 25.0;
const NOTE_LINE: f32 = 18.0;
const NOTE_EDGE: f32 = 24.0;
const NOTE_TEXT: f32 = 76.0;
const FILM_EDGE: f32 = 20.0;
const FILM_DOT: f32 = 4.0;
const FILM_TEXT: f32 = 10.0;
const FILM_STOP: f32 = 10.0;

pub struct Look<'a> {
    pub width: f32,
    pub side: f32,
    pub open: f32,
    pub wide: f32,
    pub away: f32,
    pub hover: [f32; 3],
    pub swell: f32,
    pub stars: f32,
    pub title: &'a str,
    pub choosing: f32,
    pub controls: f32,
    pub desk: f32,
    pub desks: f32,
    pub vitals: (&'a str, f32),
    pub dials: [Dial<'a>; 4],
    pub card: Option<&'a Card>,
    pub noted: f32,
    pub prompt: Option<&'a Prompt>,
    pub asking: f32,
    pub letters: f32,
    pub caret: f32,
    pub heat: [f32; 4],
    pub level: Option<Level>,
    pub measuring: f32,
    pub share: f32,
    pub film: Film<'a>,
    pub live: Live<'a>,
    pub lock: [f32; 3],
}

pub struct Film<'a> {
    pub shown: f32,
    pub time: &'a str,
    pub hover: f32,
}

pub struct Card {
    pub icon: Option<Image>,
    pub title: String,
    pub lines: Vec<String>,
}

impl Card {
    pub fn new(text: &mut Text, note: Note) -> Self {
        let room = NOTE_WIDTH - NOTE_TEXT - NOTE_EDGE;
        let mut wrap = |words: &str, style: Style, most: usize| text.wrap(words, style, room, most);
        Self {
            title: wrap(&note.title, title_style(), 1).concat(),
            lines: wrap(&note.body, body_style(), NOTE_LINES),
            icon: note.icon,
        }
    }

    pub fn size(&self) -> (f32, f32) {
        let height = NOTE_TOP * 2.0 + self.lines.len() as f32 * NOTE_LINE;
        (NOTE_WIDTH, height.max(NOTE_ICON + 24.0))
    }
}

fn title_style() -> Style {
    style(14.0, Weight::SEMIBOLD, theme().text, Align::Start)
}

fn body_style() -> Style {
    style(13.0, Weight::MEDIUM, theme().muted, Align::Start)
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

pub fn padlock((x, y): (f32, f32), shackle: f32) -> ([f32; 4], Option<Path>) {
    let mut path = PathBuilder::new();
    path.move_to(x - 4.0, y - 0.5);
    path.line_to(x - 4.0, y - 4.0);
    path.cubic_to(x - 4.0, y - 9.3, x + 4.0, y - 9.3, x + 4.0, y - 4.0);
    path.line_to(x + 4.0, y - 0.5);
    let ring = path
        .finish()
        .and_then(|path| {
            path.transform(Transform::from_rotate_at(28.0 * shackle, x + 4.0, y - 1.0))
        })
        .and_then(|path| path.transform(Transform::from_translate(0.0, -1.6 * shackle)));
    ([x - 6.0, y - 1.0, 12.0, 8.5], ring)
}

pub fn draw(canvas: &mut Canvas, text: &mut Text, now: &LocalTime, look: &Look) -> Vec<Pane> {
    let top = -look.away * (COLLAPSED.height + HIDING);
    let lean = look.side * (1.0 - look.wide.clamp(0.0, 1.0));
    let at = |across: f32| seat(lean, look.width, across);
    let mut panel = shape_at(look.open);
    let narrowed = (1.0 - look.open).max(0.0) * (1.0 - look.choosing).max(0.0);
    panel.width += look.live.spread * 2.0 * narrowed;
    panel.width += SWELL.0 * look.swell + (CHOOSING_WIDTH - COLLAPSED.width) * look.choosing;
    panel.height += SWELL.1 * look.swell;
    let noted = look.noted * (1.0 - look.open.clamp(0.0, 1.0));
    if let Some(card) = look.card {
        let (width, height) = card.size();
        panel.width += (width - panel.width) * noted;
        panel.height += (height - panel.height) * noted;
        panel.radius += (NOTE_RADIUS - panel.radius) * noted;
    }
    let tiled = look.live.tiles.iter().sum::<f32>() * (1.0 - look.open.clamp(0.0, 1.0));
    let (across, down) = look.live.tile_size();
    panel.width += (across - panel.width) * tiled;
    panel.height += (down - panel.height) * tiled;
    panel.radius += (NOTE_RADIUS - panel.radius) * tiled;
    let [pad, greet, shackle] = look.lock;
    let closed_now = 1.0 - (look.open + tiled + noted).clamp(0.0, 1.0);
    panel.width += (GREETING_WIDTH - panel.width) * greet * closed_now;
    let measuring = look.measuring * (1.0 - look.open.clamp(0.0, 1.0));
    if look.level.is_some() {
        let (width, height) = LEVEL_SIZE;
        panel.width += (width - panel.width) * measuring;
        panel.height += (height - panel.height) * measuring;
        panel.radius += (height / 2.0 - 4.0 - panel.radius) * measuring;
    }
    if let Some(prompt) = look.prompt {
        let (width, height) = prompt.size();
        panel.width += (width - panel.width) * look.asking;
        panel.height += (height - panel.height) * look.asking;
        panel.radius += (NOTE_RADIUS - panel.radius) * look.asking;
    }
    let unasked = 1.0 - (look.asking * 3.0).clamp(0.0, 1.0);
    let calm = unasked * (1.0 - (measuring * 3.0).clamp(0.0, 1.0));
    let narrow = COLLAPSED.width + SWELL.0 * look.swell * (1.0 - look.wide);
    let bar = Shape {
        width: narrow + (look.width - narrow) * look.wide,
        height: COLLAPSED.height + SWELL.1 * look.swell * (1.0 - look.wide),
        radius: COLLAPSED.radius * (1.0 - look.wide).max(0.0),
        ear: COLLAPSED.ear * (1.0 - look.wide).max(0.0),
    };
    let center = at(panel.width);
    let closed = |shown: f32| (1.0 - shown).clamp(0.0, 1.0);
    let room =
        narrowed.min(1.0) * closed(noted) * closed(tiled) * closed(measuring) * closed(look.asking);
    let ground = (center, panel.width, top);
    look.live.draw_ground(canvas, ground, lean, room);
    let mut panes = Vec::new();
    if theme().glass.share > 0.0 {
        let ears = ears(&bar, &panel, (at(bar.width), center));
        let shapes = [(&panel, center), (&bar, at(bar.width))];
        for ((shape, middle), (ear, joint)) in shapes.into_iter().zip(ears) {
            let radius = shape.radius * CURVE;
            let left = middle - shape.width / 2.0;
            let frame = [left, top - radius, shape.width, shape.height + radius];
            panes.push(pane(frame, radius).eared(ear * CURVE, top + joint));
        }
        panes.extend(look.live.panes(ground, lean, room));
    }
    if let Some(path) = outline(&bar, &panel, (at(bar.width), center), top) {
        canvas.fill(&path, theme().panel, 1.0);
    }

    let shown = ((look.wide - 0.6) / 0.4).clamp(0.0, 1.0);
    if shown > 0.0 {
        draw_bar(canvas, text, look, center - panel.width / 2.0, top, shown);
    }
    look.live.draw_pods(canvas, ground, lean, room);
    let (left, right) = (center - panel.width / 2.0, center + panel.width / 2.0);
    canvas.clip([left, 0.0, right, top + panel.height]);
    let choosing = look.choosing.clamp(0.0, 1.0) * calm;
    if choosing > 0.0 {
        let style = style(14.0, Weight::SEMIBOLD, theme().text, Align::Center);
        let position = (center, top + COLLAPSED.height / 2.0);
        text.draw(canvas, look.title, position, style, choosing);
    }
    let bare = (1.0 - look.open * 3.0).clamp(0.0, 1.0)
        * (1.0 - choosing)
        * (1.0 - noted * 3.0).clamp(0.0, 1.0)
        * calm;
    let unlocked = (1.0 - pad * 1.6).clamp(0.0, 1.0);
    let quiet = (1.0 - tiled * 3.0).clamp(0.0, 1.0);
    let collapsed = bare * unlocked * quiet;
    let locked = (pad * 1.4 - 0.3).clamp(0.0, 1.0) * bare * quiet;
    if locked > 0.0 {
        let x = center + (left + 27.0 - center) * greet;
        let middle = top + COLLAPSED.height / 2.0;
        let ink = theme().text;
        let (body, ring) = padlock((x, middle), shackle);
        canvas.panel(body, 2.2, ink, locked);
        if let Some(ring) = ring {
            canvas.stroke(&ring, 1.8, ink, locked);
        }
        let style = style(14.0, Weight::SEMIBOLD, ink, Align::Start);
        let place = (left + 46.0 + 12.0 * (1.0 - greet), middle);
        let shown = (greet * 2.5 - 1.5).clamp(0.0, 1.0) * locked;
        text.draw(canvas, "Welcome back", place, style, shown);
    }
    if collapsed > 0.0 {
        let style = style(14.0, Weight::SEMIBOLD, theme().text, Align::Center);
        let position = (center, top + panel.height / 2.0);
        text.draw(canvas, &now.time_label(), position, style, collapsed);
        let away = match now.time_parts().1 {
            "" => DOTS_AWAY,
            _ => DOTS_AWAY_FROM_HALF,
        };
        draw_desks(canvas, look, (center - away, position.1), collapsed);
        for dot in 0..DOTS_VISIBLE {
            let shown = (look.stars - dot as f32).clamp(0.0, 1.0);
            if shown > 0.0 {
                let place = (center + away + dot as f32 * DOT_STEP, position.1);
                canvas.circle(place, DOT_RADIUS * shown, theme().accent, collapsed * shown);
            }
        }
        let shown = ((look.film.shown - 0.4) / 0.6).clamp(0.0, 1.0) * collapsed;
        draw_film(canvas, text, &look.film, (left, right, position.1), shown);
        let place = (center, left, position.1);
        look.live.draw_spies(canvas, center, position.1, collapsed);
        look.live.draw_signs(canvas, text, place, collapsed);
    }
    let shown = calm * (1.0 - look.open * 3.0).clamp(0.0, 1.0);
    look.live.draw_tiles(canvas, text, (center, top), shown);
    let place = (center, left, top);
    let idle = bare * unlocked;
    look.live.draw_music(canvas, text, place, idle, shown);
    let paged = tiled
        .min(1.0)
        .max(((look.open - 0.45) / 0.5).clamp(0.0, 1.0))
        * calm;
    let bottom = top + panel.height;
    look.live.draw_marks(canvas, (center, bottom), paged);
    if let Some(card) = look.card {
        let shown = ((noted - 0.45) / 0.5).clamp(0.0, 1.0) * calm;
        draw_card(canvas, text, card, (left, top), shown);
    }
    if let Some(level) = look.level {
        let shown = ((measuring - 0.45) / 0.5).clamp(0.0, 1.0) * unasked;
        if shown > 0.0 {
            level.draw(canvas, text, (at(LEVEL_SIZE.0), top), look.share, shown);
        }
    }
    if let Some(prompt) = look.prompt {
        let shown = ((look.asking - 0.45) / 0.5).clamp(0.0, 1.0);
        if shown > 0.0 {
            prompt.draw(
                canvas,
                text,
                (at(prompt.size().0), top),
                (look.letters, look.caret),
                shown,
            );
        }
    }
    let expanded = ((look.open - 0.45) / 0.5).clamp(0.0, 1.0) * calm;
    if expanded > 0.0 {
        let half = EXPANDED.width / 2.0;
        let day = -look.live.page.clamp(0.0, 1.0) * PAGE_SLIDE;
        let center = at(EXPANDED.width) + day;
        let left = center - half + CONTENT_LEFT;
        draw_clock(canvas, text, now, left, expanded);
        let (summary, known) = look.vitals;
        let vitals = style(12.0, Weight::MEDIUM, theme().muted, Align::Start);
        let known = expanded * known.clamp(0.0, 1.0);
        text.draw(canvas, summary, (left, 184.0), vitals, known);
        knobs::draw(canvas, text, &look.dials, center, known);
        power::draw(canvas, text, look.heat, center, expanded);
        gate::draw(canvas, text, center, expanded);
        let calendar = center + half - CALENDAR_RIGHT - CELL_WIDTH * 7.0;
        draw_calendar(canvas, text, now, calendar, expanded);
    }
    panes
}

fn draw_bar(canvas: &mut Canvas, text: &mut Text, look: &Look, limit: f32, top: f32, opacity: f32) {
    canvas.clip([TITLE_LEFT, 0.0, limit - TITLE_LEFT, COLLAPSED.height]);
    let middle = top + COLLAPSED.height / 2.0;
    controls::draw_title(
        canvas,
        text,
        look.title,
        (TITLE_LEFT, middle),
        theme().text,
        opacity,
    );
    canvas.clip([0.0, 0.0, look.width, COLLAPSED.height]);
    let lights = Lights {
        hover: look.hover,
        awake: 1.0,
    };
    let shown = opacity * look.controls.clamp(0.0, 1.0);
    controls::draw_buttons(canvas, look.width, middle, &lights, shown);
}

fn draw_card(
    canvas: &mut Canvas,
    text: &mut Text,
    card: &Card,
    (left, top): (f32, f32),
    opacity: f32,
) {
    if opacity <= 0.0 {
        return;
    }
    let (_, height) = card.size();
    let x = match &card.icon {
        Some(icon) => {
            let (width, tall) = (icon.width as f32, icon.height as f32);
            let scale = NOTE_ICON / width.max(tall);
            let (width, tall) = (width * scale, tall * scale);
            let center = (left + NOTE_EDGE - 4.0 + NOTE_ICON / 2.0, top + height / 2.0);
            let frame = [center.0 - width / 2.0, center.1 - tall / 2.0, width, tall];
            canvas.image(icon, frame, 9.0, opacity);
            left + NOTE_TEXT
        }
        None => left + NOTE_EDGE,
    };
    let block = NOTE_LINE * card.lines.len() as f32;
    let first = top + (height - block) / 2.0;
    text.draw(canvas, &card.title, (x, first), title_style(), opacity);
    for (index, line) in card.lines.iter().enumerate() {
        let middle = first + 2.0 + NOTE_LINE * (index + 1) as f32;
        text.draw(canvas, line, (x, middle), body_style(), opacity);
    }
}

fn draw_film(
    canvas: &mut Canvas,
    text: &mut Text,
    film: &Film,
    (left, right, y): (f32, f32, f32),
    opacity: f32,
) {
    if opacity <= 0.0 {
        return;
    }
    let dot = left + FILM_EDGE;
    canvas.circle((dot, y), FILM_DOT, FILM_COLOR, opacity);
    let style = style(13.0, Weight::SEMIBOLD, theme().text, Align::Start);
    text.draw(canvas, film.time, (dot + FILM_TEXT, y), style, opacity);
    let hover = film.hover.clamp(0.0, 1.0);
    let size = FILM_STOP + 2.0 * hover;
    let frame = [right - FILM_EDGE - size / 2.0, y - size / 2.0, size, size];
    canvas.panel(frame, 2.5, FILM_COLOR, opacity * (0.75 + 0.25 * hover));
}

fn draw_desks(canvas: &mut Canvas, look: &Look, (right, y): (f32, f32), opacity: f32) {
    let shown = (look.desks - 1.0).clamp(0.0, 1.0) * opacity;
    if shown <= 0.0 {
        return;
    }
    let first = right - (look.desks - 1.0) * DOT_STEP;
    for dot in 0..look.desks.ceil() as usize {
        let there = (look.desks - dot as f32).clamp(0.0, 1.0);
        let place = (first + dot as f32 * DOT_STEP, y);
        canvas.circle(
            place,
            DOT_RADIUS * there,
            theme().muted,
            0.4 * there * shown,
        );
    }
    let place = (first + look.desk * DOT_STEP, y);
    canvas.circle(place, DOT_RADIUS, theme().text, shown);
}

fn draw_clock(canvas: &mut Canvas, text: &mut Text, now: &LocalTime, left: f32, opacity: f32) {
    let accent = style(14.0, Weight::SEMIBOLD, theme().accent, Align::Start);
    let time = style(68.0, Weight::SEMIBOLD, theme().text, Align::Start);
    let small = style(20.0, Weight::SEMIBOLD, theme().muted, Align::Start);
    let muted = style(15.0, Weight::MEDIUM, theme().muted, Align::Start);
    let date = format!("{} {} {}", now.day, now.month_name(), now.year);
    text.draw(canvas, now.weekday_name(), (left, 62.0), accent, opacity);
    let (hours, half) = now.time_parts();
    text.draw(canvas, &hours, (left - 4.0, 108.0), time, opacity);
    let beside = left + text.width(&hours, time) + 4.0;
    text.draw(canvas, half, (beside, 124.0), small, opacity);
    text.draw(canvas, &date, (left, 156.0), muted, opacity);
}

fn draw_calendar(canvas: &mut Canvas, text: &mut Text, now: &LocalTime, left: f32, opacity: f32) {
    let column = |index: u32| left + CELL_WIDTH * (index as f32 + 0.5);
    let title = style(14.0, Weight::SEMIBOLD, theme().text, Align::Center);
    let middle = left + CELL_WIDTH * 3.5;
    text.draw(canvas, now.month_name(), (middle, 24.0), title, opacity);

    let header = style(11.0, Weight::SEMIBOLD, theme().muted, Align::Center);
    for (index, label) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
        text.draw(canvas, label, (column(index as u32), 48.0), header, opacity);
    }

    let first = now.first_weekday();
    for day in 1..=now.days_in_month() {
        let slot = first + day - 1;
        let position = (column(slot % 7), 70.0 + (slot / 7) as f32 * CELL_HEIGHT);
        let color = if day == now.day {
            canvas.circle(position, 11.0, theme().accent, opacity);
            theme().on_accent
        } else if slot % 7 >= 5 {
            theme().muted
        } else {
            theme().text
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

pub fn resting(center: f32) -> Option<Path> {
    outline(&COLLAPSED, &COLLAPSED, (center, center), 0.0)
}

fn joint(bar: &Shape, panel: &Shape, centers: (f32, f32)) -> Option<f32> {
    let drop = panel.height - bar.height;
    let joint = panel.ear.min(drop / 2.0);
    let beside = (bar.width - panel.width) / 2.0 - (centers.0 - centers.1).abs();
    (drop > 1.0 && beside >= joint + bar.radius).then_some(joint)
}

fn ears(bar: &Shape, panel: &Shape, centers: (f32, f32)) -> [(f32, f32); 2] {
    match joint(bar, panel, centers) {
        Some(joint) => [(joint, bar.height), (bar.ear, 0.0)],
        None if bar.width > panel.width => [(0.0, 0.0), (bar.ear, 0.0)],
        None => [(panel.ear, 0.0), (0.0, 0.0)],
    }
}

fn outline(bar: &Shape, panel: &Shape, centers: (f32, f32), top: f32) -> Option<Path> {
    if let Some(joint) = joint(bar, panel, centers) {
        return hanging(bar, panel, joint, centers, top);
    }
    let (shape, center) = if bar.width > panel.width {
        (bar, centers.0)
    } else {
        (panel, centers.1)
    };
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

fn hanging(
    bar: &Shape,
    panel: &Shape,
    joint: f32,
    (middle, center): (f32, f32),
    top: f32,
) -> Option<Path> {
    let (left, right) = (middle - bar.width / 2.0, middle + bar.width / 2.0);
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
        let bounds = outline(&bar, &panel, (WIDTH / 2.0, WIDTH / 2.0), top)
            .unwrap()
            .bounds();
        [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
    }

    #[test]
    fn the_notch_grows_into_a_bar_across_the_screen() {
        assert_eq!(bounds(0.0, 1.0, 0.0), [0.0, 0.0, WIDTH, COLLAPSED.height]);
        assert_eq!(bounds(1.0, 1.0, 0.0), [0.0, 0.0, WIDTH, EXPANDED.height]);
        assert!(bounds(0.0, 0.0, 0.0)[2] < WIDTH / 2.0 + COLLAPSED.width);
    }

    #[test]
    fn glass_bends_where_the_drawn_notch_does() {
        let centers = (WIDTH / 2.0, WIDTH / 2.0);
        let wide = Shape {
            width: WIDTH,
            radius: 0.0,
            ear: 0.0,
            ..COLLAPSED
        };
        let hanging = [(EXPANDED.ear, COLLAPSED.height), (0.0, 0.0)];
        assert_eq!(ears(&wide, &EXPANDED, centers), hanging);
        let alone = [(COLLAPSED.ear, 0.0), (0.0, 0.0)];
        assert_eq!(ears(&COLLAPSED, &COLLAPSED, centers), alone);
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
}
