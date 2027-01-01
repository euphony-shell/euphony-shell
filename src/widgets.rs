use std::f32::consts::{PI, TAU};

use cosmic_text::Weight;
use tiny_skia::{Path, PathBuilder, Transform};

use crate::{
    config::{INK_CHOSEN, INK_LINE, INK_REST, Rgba},
    image::Image,
    sheet::{Frame, Sheet},
    text::{Align, Style},
    theme::{shade, theme},
};

const TRACK: f32 = 6.0;
const COLOR_TRACK: f32 = 10.0;
const KNOB: f32 = 8.0;
const RING_GAP: f32 = 3.0;
const RING_WIDTH: f32 = 2.0;
pub const INSET: f32 = 8.0;
pub const MARK: (f32, f32) = (9.0, 12.0);
const HALF_MARK: [(f32, f32); 17] = [
    (2.5, 0.0),
    (4.0, 0.0),
    (4.0, 1.0),
    (3.0, 1.0),
    (3.0, 2.0),
    (2.0, 2.0),
    (2.0, 10.0),
    (3.0, 10.0),
    (3.0, 11.0),
    (4.0, 11.0),
    (4.0, 12.0),
    (2.0, 12.0),
    (2.0, 11.0),
    (1.0, 11.0),
    (1.0, 10.0),
    (0.0, 10.0),
    (0.0, 2.0),
];
const CAST: (f32, f32) = (4.0, 24.0);
const CAST_INK: (f32, f32) = (0.1, 0.3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Screens,
    Person,
    Moon,
    Mouse,
    Planet,
    Tiles,
    Drop,
    Corner,
    Home,
    Desk,
    Page,
    Arrival,
    Note,
    Picture,
    Film,
    Code,
    Pack,
    Trash,
    Disk,
    Folder,
    Rows,
    Before,
    After,
    Find,
    Halt,
    Panel,
    Grow,
    Plus,
    Undo,
    Keys,
    TurnLeft,
    TurnRight,
    Mirror,
    Crop,
    Waves,
    Rune,
    Ears,
    Glass,
}

pub fn style(size: f32, weight: Weight, color: Rgba, align: Align) -> Style {
    Style {
        size,
        weight,
        color,
        align,
        floating: false,
    }
}

pub fn holds([x, y, width, height]: Frame, (px, py): (f32, f32)) -> bool {
    (x..x + width).contains(&px) && (y..y + height).contains(&py)
}

pub fn fit([x, y, width, height]: Frame, picture: &Image, most: f32) -> Frame {
    let (across, down) = (picture.width as f32, picture.height as f32);
    let (room, tall) = (width.max(1.0), height.max(1.0));
    let scale = (room / across).min(tall / down).min(most);
    let (across, down) = (across * scale, down * scale);
    let (left, top) = (x + (width - across) / 2.0, y + (tall - down) / 2.0);
    if scale == 1.0 {
        return [left.round(), top.round(), across, down];
    }
    [left, top, across, down]
}

pub fn rounded(corners: f32) -> f32 {
    (corners - INSET).max(corners.min(8.0))
}

pub fn float(sheet: &mut Sheet, frame: Frame, ground: Rgba) {
    let theme = theme();
    let radius = rounded(theme.corners);
    let line = shade(ground, theme.text, INK_LINE);
    let opacity = theme.glass.plate();
    sheet.panel(frame, radius, line, opacity);
    let [x, y, width, height] = frame;
    let inside = [
        x + 1.0,
        y + 1.0,
        (width - 2.0).max(0.0),
        (height - 2.0).max(0.0),
    ];
    sheet.panel(inside, (radius - 1.0).max(0.0), theme.plate, opacity);
}

pub fn lift(sheet: &mut Sheet, frame: Frame, radius: f32, opacity: f32) {
    let theme = theme();
    let [x, y, width, height] = frame;
    let light = f32::from(theme.text[1]) / 255.0;
    let strength = CAST_INK.0 + (CAST_INK.1 - CAST_INK.0) * light;
    sheet.cast(frame, radius, CAST, strength * opacity);
    let ground = theme.card;
    let edge = shade(ground, theme.text, INK_CHOSEN);
    sheet.panel(frame, radius, edge, opacity);
    let inside = [x + 1.0, y + 1.0, width - 2.0, height - 2.0];
    sheet.panel(inside, radius - 1.0, ground, opacity);
}

pub fn mark((x, y): (f32, f32), unit: f32) -> Option<Path> {
    let mut path = PathBuilder::new();
    for side in [-1.0, 1.0] {
        for (index, (across, down)) in HALF_MARK.into_iter().enumerate() {
            let across = x + side * (MARK.0 / 2.0 - across) * unit;
            let down = y + (down - MARK.1 / 2.0) * unit;
            if index == 0 {
                path.move_to(across, down);
            } else {
                path.line_to(across, down);
            }
        }
        path.close();
    }
    path.finish()
}

pub fn circle((x, y): (f32, f32), radius: f32) -> Option<Path> {
    PathBuilder::from_circle(x, y, radius)
}

pub fn switch(sheet: &mut Sheet, frame: Frame, turn: f32, heat: f32) {
    let theme = theme();
    let [x, y, width, height] = frame;
    let turn = turn.clamp(0.0, 1.0);
    sheet.panel(frame, height / 2.0, theme.text, 0.14 + 0.06 * heat);
    sheet.panel(frame, height / 2.0, theme.accent, turn);
    let reach = height / 2.0;
    let center = (x + reach + (width - height) * turn, y + reach);
    let color = shade(theme.muted, theme.on_accent, turn);
    sheet.path(circle(center, reach - 4.5 + heat), None, color, 1.0);
}

pub fn slider(sheet: &mut Sheet, frame: Frame, share: f32, heat: f32, ground: Rgba) {
    let theme = theme();
    let [x, y, width, height] = frame;
    let middle = y + height / 2.0;
    let at = x + KNOB + (width - KNOB * 2.0) * share.clamp(0.0, 1.0);
    let track = [x, middle - TRACK / 2.0, width, TRACK];
    sheet.panel(track, TRACK / 2.0, theme.text, 0.14);
    let filled = [x, track[1], at - x, TRACK];
    sheet.panel(filled, TRACK / 2.0, theme.accent, 1.0);
    let radius = KNOB + 1.5 * heat;
    sheet.path(circle((at, middle), radius + 3.0), None, ground, 1.0);
    sheet.path(circle((at, middle), radius), None, theme.accent, 1.0);
}

pub fn color_slider(
    sheet: &mut Sheet,
    frame: Frame,
    share: f32,
    heat: f32,
    (ground, color): (Rgba, Rgba),
    stops: &[Rgba],
) {
    let [x, y, width, height] = frame;
    let middle = y + height / 2.0;
    let at = x + KNOB + (width - KNOB * 2.0) * share.clamp(0.0, 1.0);
    let track = [x, middle - COLOR_TRACK / 2.0, width, COLOR_TRACK];
    sheet.strip(track, COLOR_TRACK / 2.0, KNOB, stops);
    let radius = KNOB + 1.0 + 1.5 * heat;
    sheet.path(circle((at, middle), radius + 3.0), None, ground, 1.0);
    sheet.path(circle((at, middle), radius), None, theme().text, 1.0);
    sheet.path(circle((at, middle), radius - 2.0), None, color, 1.0);
}

pub fn slider_share([x, _, width, _]: Frame, at: f32) -> f32 {
    ((at - x - KNOB) / (width - KNOB * 2.0)).clamp(0.0, 1.0)
}

pub fn slider_grip([x, _, width, _]: Frame, share: f32, at: f32) -> f32 {
    let knob = x + KNOB + (width - KNOB * 2.0) * share;
    let grip = knob - at;
    if grip.abs() <= KNOB + 2.0 { grip } else { 0.0 }
}

pub fn choice(sheet: &mut Sheet, frame: Frame, options: &[&str], at: f32) {
    let theme = theme();
    let [x, y, width, height] = frame;
    let radius = height / 2.0;
    sheet.panel(frame, radius, theme.text, INK_REST);
    let step = width / options.len() as f32;
    sheet.within(frame, |sheet| {
        let mark = [x + step * at + 3.0, y + 3.0, step - 6.0, height - 6.0];
        sheet.panel(mark, radius - 3.0, theme.text, INK_CHOSEN);
    });
    for (index, option) in options.iter().enumerate() {
        let near = (1.0 - (index as f32 - at).abs()).clamp(0.0, 1.0);
        let color = shade(theme.muted, theme.text, near);
        let look = style(13.0, Weight::SEMIBOLD, color, Align::Center);
        let place = (x + step * (index as f32 + 0.5), y + radius);
        sheet.text(option, place, look, 1.0);
    }
}

pub fn choice_at([x, _, width, _]: Frame, count: usize, at: f32) -> usize {
    (((at - x) / width * count as f32).max(0.0) as usize).min(count - 1)
}

pub fn button(sheet: &mut Sheet, frame: Frame, label: &str, heat: f32, opacity: f32) {
    let theme = theme();
    let [x, y, width, height] = frame;
    sheet.panel(
        frame,
        height / 2.0,
        theme.text,
        (0.1 + 0.08 * heat) * opacity,
    );
    let look = style(13.0, Weight::SEMIBOLD, theme.text, Align::Center);
    sheet.text(label, (x + width / 2.0, y + height / 2.0), look, opacity);
}

pub fn outline([x, y, width, height]: Frame, radius: f32) -> Option<Path> {
    let radius = radius.min(width / 2.0).min(height / 2.0).max(0.0);
    let (right, bottom) = (x + width, y + height);
    let mut path = PathBuilder::new();
    let bend = radius * 0.447_715;
    path.move_to(x + radius, y);
    path.line_to(right - radius, y);
    path.cubic_to(right - bend, y, right, y + bend, right, y + radius);
    path.line_to(right, bottom - radius);
    path.cubic_to(
        right,
        bottom - bend,
        right - bend,
        bottom,
        right - radius,
        bottom,
    );
    path.line_to(x + radius, bottom);
    path.cubic_to(x + bend, bottom, x, bottom - bend, x, bottom - radius);
    path.line_to(x, y + radius);
    path.cubic_to(x, y + bend, x + bend, y, x + radius, y);
    path.close();
    path.finish()
}

pub fn focus_ring(sheet: &mut Sheet, [x, y, width, height]: Frame, radius: f32, opacity: f32) {
    let frame = [
        x - RING_GAP,
        y - RING_GAP,
        width + RING_GAP * 2.0,
        height + RING_GAP * 2.0,
    ];
    let path = outline(frame, radius + RING_GAP);
    sheet.path(path, Some(RING_WIDTH), theme().accent, opacity);
}

fn arc(path: &mut PathBuilder, (x, y): (f32, f32), radius: f32, from: f32, to: f32, joined: bool) {
    const PIECES: usize = 24;
    for piece in 0..=PIECES {
        let angle = from + (to - from) * piece as f32 / PIECES as f32;
        let point = (x + angle.cos() * radius, y + angle.sin() * radius);
        if piece == 0 && !joined {
            path.move_to(point.0, point.1);
        } else {
            path.line_to(point.0, point.1);
        }
    }
}

fn screens((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let mut stand = PathBuilder::new();
    stand.move_to(x - 5.5, y + 7.5);
    stand.line_to(x - 0.5, y + 7.5);
    vec![
        outline([x - 9.0, y - 7.0, 12.0, 10.0], 2.0),
        outline([x + 5.0, y - 2.0, 5.0, 9.5], 1.5),
        stand.finish(),
    ]
}

fn person((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let mut body = PathBuilder::new();
    body.move_to(x - 6.8, y + 7.4);
    arc(&mut body, (x, y + 7.4), 6.8, PI, PI * 2.0, true);
    body.close();
    vec![circle((x, y - 4.0), 3.6), body.finish()]
}

fn moon((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let mut path = PathBuilder::new();
    let (outer, inner) = (7.6_f32, 6.4_f32);
    let away = 4.6_f32;
    let reach = (outer * outer - inner * inner + away * away) / (2.0 * away);
    let half = (reach / outer).acos();
    let lean = -PI / 4.0;
    arc(
        &mut path,
        (x, y),
        outer,
        lean + half,
        lean + TAU - half,
        false,
    );
    let center = (x + lean.cos() * away, y + lean.sin() * away);
    let turn = ((reach - away) / inner).acos();
    arc(
        &mut path,
        center,
        inner,
        lean - turn,
        lean - TAU + turn,
        true,
    );
    path.close();
    vec![path.finish()]
}

fn mouse((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let mut wheel = PathBuilder::new();
    wheel.move_to(x, y - 4.5);
    wheel.line_to(x, y - 1.5);
    vec![outline([x - 5.5, y - 8.0, 11.0, 16.0], 5.5), wheel.finish()]
}

fn planet((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let mut ring = PathBuilder::new();
    let lean = -0.42_f32;
    let (from, to) = (-0.12 * PI, 1.12 * PI);
    for piece in 0..=28 {
        let angle = from + (to - from) * piece as f32 / 28.0;
        let (along, across) = (angle.cos() * 9.5, angle.sin() * 3.0);
        let point = (
            x + along * lean.cos() - across * lean.sin(),
            y + along * lean.sin() + across * lean.cos(),
        );
        if piece == 0 {
            ring.move_to(point.0, point.1);
        } else {
            ring.line_to(point.0, point.1);
        }
    }
    vec![circle((x, y), 5.4), ring.finish()]
}

fn tiles((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let tile = |left: f32, top: f32| outline([x + left, y + top, 6.5, 6.5], 2.0);
    vec![
        tile(-8.0, -8.0),
        tile(1.5, -8.0),
        tile(-8.0, 1.5),
        tile(1.5, 1.5),
    ]
}

fn drop((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let mut path = PathBuilder::new();
    path.move_to(x, y - 8.5);
    path.cubic_to(x + 2.5, y - 4.5, x + 6.2, y - 1.5, x + 6.2, y + 2.2);
    path.cubic_to(x + 6.2, y + 5.7, x + 3.5, y + 8.2, x, y + 8.2);
    path.cubic_to(x - 3.5, y + 8.2, x - 6.2, y + 5.7, x - 6.2, y + 2.2);
    path.cubic_to(x - 6.2, y - 1.5, x - 2.5, y - 4.5, x, y - 8.5);
    path.close();
    vec![path.finish()]
}

fn corner((x, y): (f32, f32)) -> Vec<Option<Path>> {
    [(0.0, 9.0), (5.0, 5.0)]
        .map(|(inset, radius)| {
            let (left, top) = (x - 7.5 + inset, y - 7.5 + inset);
            let bend = radius * 0.45;
            let mut path = PathBuilder::new();
            path.move_to(left, y + 7.5);
            path.line_to(left, top + radius);
            path.cubic_to(left, top + bend, left + bend, top, left + radius, top);
            path.line_to(x + 7.5, top);
            path.finish()
        })
        .into()
}

pub fn lines((x, y): (f32, f32), lines: &[&[(f32, f32)]]) -> Vec<Option<Path>> {
    let line = |points: &&[(f32, f32)]| {
        let mut path = PathBuilder::new();
        let (first, rest) = points.split_first()?;
        path.move_to(x + first.0, y + first.1);
        for (dx, dy) in rest {
            path.line_to(x + dx, y + dy);
        }
        if rest.last() == Some(first) {
            path.close();
        }
        path.finish()
    };
    lines.iter().map(line).collect()
}

fn joined(mut paths: Vec<Option<Path>>, more: Vec<Option<Path>>) -> Vec<Option<Path>> {
    paths.extend(more);
    paths
}

fn home(at: (f32, f32)) -> Vec<Option<Path>> {
    let roof = &[(-9.0, 0.0), (0.0, -8.0), (9.0, 0.0)][..];
    let walls = &[(-6.2, -2.0), (-6.2, 7.6), (6.2, 7.6), (6.2, -2.0)][..];
    let door = &[(-2.0, 7.6), (-2.0, 2.4), (2.0, 2.4), (2.0, 7.6)][..];
    lines(at, &[roof, walls, door])
}

fn desk((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let stand = lines((x, y), &[&[(-4.0, 7.8), (4.0, 7.8)]]);
    joined(vec![outline([x - 9.0, y - 7.5, 18.0, 12.0], 2.5)], stand)
}

fn page(at: (f32, f32)) -> Vec<Option<Path>> {
    let edge = &[
        (-6.2, -8.2),
        (1.8, -8.2),
        (6.2, -3.8),
        (6.2, 8.2),
        (-6.2, 8.2),
        (-6.2, -8.2),
    ][..];
    let words = [&[(-3.0, 0.4), (3.0, 0.4)][..], &[(-3.0, 4.0), (1.2, 4.0)]];
    lines(at, &[edge, words[0], words[1]])
}

fn arrival(at: (f32, f32)) -> Vec<Option<Path>> {
    let arrow = [
        &[(0.0, -8.0), (0.0, 3.0)][..],
        &[(-4.2, -1.2), (0.0, 3.0), (4.2, -1.2)],
    ];
    let tray = &[(-8.0, 3.4), (-8.0, 7.8), (8.0, 7.8), (8.0, 3.4)][..];
    lines(at, &[arrow[0], arrow[1], tray])
}

fn note((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let beam = &[(-2.6, 5.4), (-2.6, -6.0), (7.4, -8.0), (7.4, 3.4)][..];
    let heads = [(-5.0, 5.4), (5.0, 3.4)].map(|(dx, dy)| circle((x + dx, y + dy), 2.4));
    joined(heads.into(), lines((x, y), &[beam]))
}

fn picture((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let hills = &[
        (-7.6, 4.4),
        (-3.0, -0.4),
        (0.6, 3.2),
        (3.0, 0.8),
        (7.6, 5.0),
    ][..];
    let frame = outline([x - 8.5, y - 7.5, 17.0, 15.0], 3.0);
    let sun = circle((x + 3.4, y - 3.2), 1.5);
    joined(vec![frame, sun], lines((x, y), &[hills]))
}

fn film((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let play = &[(-2.0, -3.2), (3.4, 0.0), (-2.0, 3.2), (-2.0, -3.2)][..];
    let frame = outline([x - 8.5, y - 6.5, 17.0, 13.0], 3.0);
    joined(vec![frame], lines((x, y), &[play]))
}

fn code(at: (f32, f32)) -> Vec<Option<Path>> {
    let left = &[(-3.2, -5.0), (-8.2, 0.0), (-3.2, 5.0)][..];
    let right = &[(3.2, -5.0), (8.2, 0.0), (3.2, 5.0)][..];
    lines(at, &[left, right])
}

fn pack((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let zip = &[(0.0, -7.5), (0.0, -1.4)][..];
    let handle = outline([x - 1.9, y - 1.4, 3.8, 5.0], 1.2);
    let edge = outline([x - 7.5, y - 7.5, 15.0, 15.0], 3.0);
    joined(vec![edge, handle], lines((x, y), &[zip]))
}

fn trash(at: (f32, f32)) -> Vec<Option<Path>> {
    let lid = &[(-7.6, -5.0), (7.6, -5.0)][..];
    let grip = &[(-2.6, -5.0), (-2.6, -7.8), (2.6, -7.8), (2.6, -5.0)][..];
    let body = &[(-5.8, -5.0), (-5.0, 8.0), (5.0, 8.0), (5.8, -5.0)][..];
    lines(at, &[lid, grip, body])
}

fn disk((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let slot = &[(-5.2, 1.8), (0.4, 1.8)][..];
    let frame = outline([x - 8.5, y - 5.8, 17.0, 11.6], 3.0);
    let light = circle((x + 4.8, y + 1.8), 0.7);
    joined(vec![frame, light], lines((x, y), &[slot]))
}

fn folder((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let mut path = PathBuilder::new();
    path.move_to(x - 8.2, y - 4.6);
    path.quad_to(x - 8.2, y - 6.4, x - 6.4, y - 6.4);
    path.line_to(x - 2.6, y - 6.4);
    path.line_to(x - 0.4, y - 4.2);
    path.line_to(x + 6.4, y - 4.2);
    path.quad_to(x + 8.2, y - 4.2, x + 8.2, y - 2.4);
    path.line_to(x + 8.2, y + 5.0);
    path.quad_to(x + 8.2, y + 6.8, x + 6.4, y + 6.8);
    path.line_to(x - 6.4, y + 6.8);
    path.quad_to(x - 8.2, y + 6.8, x - 8.2, y + 5.0);
    path.close();
    vec![path.finish()]
}

fn panel((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let edge = &[(2.8, -6.5), (2.8, 6.5)][..];
    let frame = outline([x - 8.5, y - 6.5, 17.0, 13.0], 3.0);
    joined(vec![frame], lines((x, y), &[edge]))
}

fn grow(at: (f32, f32)) -> Vec<Option<Path>> {
    let up = [
        &[(1.4, -1.4), (5.6, -5.6)][..],
        &[(1.8, -5.6), (5.6, -5.6), (5.6, -1.8)],
    ];
    let down = [
        &[(-1.4, 1.4), (-5.6, 5.6)][..],
        &[(-1.8, 5.6), (-5.6, 5.6), (-5.6, 1.8)],
    ];
    lines(at, &[up, down].concat())
}

fn rows(at: (f32, f32)) -> Vec<Option<Path>> {
    let row = |y: f32| [(-7.0, y), (7.0, y)];
    lines(at, &[&row(-4.8), &row(0.0), &row(4.8)])
}

fn before(at: (f32, f32)) -> Vec<Option<Path>> {
    lines(at, &[&[(2.4, -5.2), (-2.8, 0.0), (2.4, 5.2)]])
}

fn after(at: (f32, f32)) -> Vec<Option<Path>> {
    lines(at, &[&[(-2.4, -5.2), (2.8, 0.0), (-2.4, 5.2)]])
}

fn find((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let handle = lines((x, y), &[&[(2.4, 2.4), (6.4, 6.4)]]);
    joined(vec![circle((x - 1.4, y - 1.4), 5.0)], handle)
}

fn halt(at: (f32, f32)) -> Vec<Option<Path>> {
    let cross = [&[(-3.6, -3.6), (3.6, 3.6)][..], &[(-3.6, 3.6), (3.6, -3.6)]];
    lines(at, &cross)
}

fn plus(at: (f32, f32)) -> Vec<Option<Path>> {
    let cross = [&[(-4.5, 0.0), (4.5, 0.0)][..], &[(0.0, -4.5), (0.0, 4.5)]];
    lines(at, &cross)
}

fn undo((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let mut turn = PathBuilder::new();
    arc(&mut turn, (x, y + 0.5), 5.2, -PI * 0.86, PI * 0.72, false);
    let head = lines((x, y), &[&[(-5.6, -5.8), (-5.0, -1.6), (-0.9, -2.4)]]);
    joined(vec![turn.finish()], head)
}

fn turned(way: f32) -> impl Fn((f32, f32)) -> Vec<Option<Path>> {
    move |(x, y)| {
        let mut turn = PathBuilder::new();
        let ends = if way > 0.0 {
            (PI * 1.08, PI * 1.82)
        } else {
            (PI * 1.92, PI * 1.18)
        };
        arc(&mut turn, (x, y + 1.6), 7.2, ends.0, ends.1, false);
        let tip = (6.2 * way, -2.2);
        let head = [
            (tip.0 - 4.2 * way, tip.1 + 0.2),
            tip,
            (tip.0 + 0.3 * way, tip.1 - 4.2),
        ];
        let sheet = outline([x - 4.4, y - 0.6, 8.8, 8.4], 2.0);
        joined(vec![turn.finish(), sheet], lines((x, y), &[&head]))
    }
}

fn mirror(at: (f32, f32)) -> Vec<Option<Path>> {
    let side = |way: f32| {
        [
            (2.6 * way, -5.6),
            (2.6 * way, 5.6),
            (8.2 * way, 5.6),
            (2.6 * way, -5.6),
        ]
    };
    lines(at, &[&side(-1.0), &side(1.0), &[(0.0, -7.6), (0.0, 7.6)]])
}

fn crop(at: (f32, f32)) -> Vec<Option<Path>> {
    let one = &[(-4.6, -8.2), (-4.6, 4.6), (8.2, 4.6)][..];
    let other = &[(-8.2, -4.6), (4.6, -4.6), (4.6, 8.2)][..];
    lines(at, &[one, other])
}

fn keys((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let dots = [(-5.0, -2.2), (-1.7, -2.2), (1.7, -2.2), (5.0, -2.2)];
    let dots = dots.map(|(across, down)| circle((x + across, y + down), 0.5));
    let mut paths = vec![outline([x - 9.0, y - 6.5, 18.0, 13.0], 3.0)];
    paths.extend(dots);
    joined(paths, lines((x, y), &[&[(-3.6, 2.6), (3.6, 2.6)]]))
}

pub fn waves((x, y): (f32, f32)) -> [Option<Path>; 4] {
    let wave = |radius: f32| {
        let mut path = PathBuilder::new();
        let ends = (PI * 1.25, PI * 1.75);
        arc(&mut path, (x, y + 6.0), radius, ends.0, ends.1, false);
        path.finish()
    };
    [circle((x, y + 5.6), 0.9), wave(4.6), wave(8.6), wave(12.6)]
}

fn rune(at: (f32, f32)) -> Vec<Option<Path>> {
    let line = &[
        (-4.4, -4.2),
        (4.2, 4.0),
        (0.0, 8.0),
        (0.0, -8.0),
        (4.2, -4.0),
        (-4.4, 4.2),
    ][..];
    lines(at, &[line])
}

fn ears((x, y): (f32, f32)) -> Vec<Option<Path>> {
    let mut band = PathBuilder::new();
    band.move_to(x - 7.0, y + 1.4);
    arc(&mut band, (x, y), 7.0, PI, PI * 2.0, true);
    band.line_to(x + 7.0, y + 1.4);
    vec![
        band.finish(),
        outline([x - 8.2, y + 1.4, 4.0, 6.2], 1.6),
        outline([x + 4.2, y + 1.4, 4.0, 6.2], 1.6),
    ]
}

fn glass((x, y): (f32, f32)) -> Vec<Option<Path>> {
    vec![
        outline([x - 8.0, y - 8.0, 11.0, 11.0], 3.2),
        outline([x - 3.0, y - 3.0, 11.0, 11.0], 3.2),
    ]
}

pub fn icon_paths(icon: Icon, center: (f32, f32)) -> Vec<Option<Path>> {
    match icon {
        Icon::Screens => screens(center),
        Icon::Person => person(center),
        Icon::Moon => moon(center),
        Icon::Mouse => mouse(center),
        Icon::Planet => planet(center),
        Icon::Tiles => tiles(center),
        Icon::Drop => drop(center),
        Icon::Glass => glass(center),
        Icon::Corner => corner(center),
        Icon::Home => home(center),
        Icon::Desk => desk(center),
        Icon::Page => page(center),
        Icon::Arrival => arrival(center),
        Icon::Note => note(center),
        Icon::Picture => picture(center),
        Icon::Film => film(center),
        Icon::Code => code(center),
        Icon::Pack => pack(center),
        Icon::Trash => trash(center),
        Icon::Disk => disk(center),
        Icon::Rows => rows(center),
        Icon::Before => before(center),
        Icon::After => after(center),
        Icon::Find => find(center),
        Icon::Halt => halt(center),
        Icon::Folder => folder(center),
        Icon::Panel => panel(center),
        Icon::Grow => grow(center),
        Icon::Plus => plus(center),
        Icon::Undo => undo(center),
        Icon::Keys => keys(center),
        Icon::TurnLeft => turned(-1.0)(center),
        Icon::TurnRight => turned(1.0)(center),
        Icon::Mirror => mirror(center),
        Icon::Crop => crop(center),
        Icon::Waves => waves(center).into(),
        Icon::Rune => rune(center),
        Icon::Ears => ears(center),
    }
}

pub fn icon(sheet: &mut Sheet, icon: Icon, center: (f32, f32), color: Rgba) {
    icon_sized(sheet, icon, center, 1.0, (color, 1.0));
}

pub fn icon_sized(
    sheet: &mut Sheet,
    icon: Icon,
    (x, y): (f32, f32),
    size: f32,
    (color, opacity): (Rgba, f32),
) {
    let place = Transform::from_scale(size, size).post_translate(x, y);
    let width = 1.5 * size.sqrt();
    for path in icon_paths(icon, (0.0, 0.0)) {
        let path = path.and_then(|path| path.transform(place));
        sheet.path(path, Some(width), color, opacity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_and_choices_answer_where_they_are_drawn() {
        let frame = [100.0, 0.0, 216.0, 24.0];
        assert_eq!(slider_share(frame, 50.0), 0.0);
        assert_eq!(slider_share(frame, 208.0), 0.5);
        assert_eq!(slider_share(frame, 900.0), 1.0);
        let place = |at| choice_at([100.0, 0.0, 600.0, 32.0], 6, at);
        assert_eq!(
            [90.0, 101.0, 399.0, 699.0, 999.0].map(place),
            [0, 0, 2, 5, 5]
        );
    }

    #[test]
    fn every_icon_is_drawn_near_its_center() {
        let drawings = [
            screens, moon, mouse, planet, home, desk, page, arrival, note, picture, film, code,
            pack, trash, disk, rows, before, after, find, folder, panel, grow, mirror, crop, rune,
            ears,
        ];
        for drawing in drawings {
            for path in drawing((50.0, 50.0)) {
                let bounds = path.unwrap().bounds();
                assert!(bounds.left() > 38.0 && bounds.right() < 62.0);
                assert!(bounds.top() > 38.0 && bounds.bottom() < 62.0);
            }
        }
    }
}
