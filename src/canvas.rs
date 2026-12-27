use std::{f32::consts::FRAC_PI_2, ops::Range, sync::Mutex, thread};

use tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, PixmapMut, Stroke, Transform};

use crate::{
    config::Rgba,
    image::{Between, Image, mix},
    theme::shade,
};

const WORTH_SHARING: usize = 150_000;
const THREADS: usize = 4;
const FINE: u32 = 24;
const STAR_GROWTH: f32 = 1.18;
const STAR_EDGE: [[(f32, f32); 3]; 2] = [
    [(0.08, -0.62), (0.16, -0.42), (0.28, -0.28)],
    [(0.42, -0.16), (0.62, -0.08), (1.0, 0.0)],
];

pub const STAR_TURN: f32 = FRAC_PI_2;

pub type Area = [i32; 4];

pub struct Canvas<'a> {
    pixmap: PixmapMut<'a>,
    clip: Area,
    touched: &'a mut Vec<Area>,
    changed: Vec<Area>,
    pub still: bool,
}

struct Plate {
    frame: [f32; 4],
    area: Area,
    radius: f32,
    opacity: f32,
    bent: Range<usize>,
    straight: Range<usize>,
}

enum Ink<'a> {
    One(u32),
    Many(&'a [[u8; 4]]),
}

impl<'a> Canvas<'a> {
    pub fn new(
        pixels: &'a mut [u8],
        width: u32,
        height: u32,
        touched: &'a mut Vec<Area>,
    ) -> Option<Self> {
        let stride = width as usize * 4;
        for [left, top, right, bottom] in touched.drain(..) {
            for row in top as usize..bottom as usize {
                let start = row * stride;
                pixels[start + left as usize * 4..start + right as usize * 4].fill(0);
            }
        }
        Some(Self {
            pixmap: PixmapMut::from_bytes(pixels, width, height)?,
            clip: [0, 0, width as i32, height as i32],
            touched,
            changed: Vec::new(),
            still: false,
        })
    }

    pub fn touch(&mut self, [left, top, right, bottom]: Area) {
        let area = [
            left.max(0),
            top.max(0),
            right.min(self.pixmap.width() as i32),
            bottom.min(self.pixmap.height() as i32),
        ];
        if area[0] < area[2] && area[1] < area[3] {
            self.touched.push(area);
            if !self.still {
                self.changed.push(area);
            }
        }
    }

    pub fn into_changed(self) -> Vec<Area> {
        self.changed
    }

    pub fn clip(&mut self, [left, top, right, bottom]: [f32; 4]) {
        self.clip = [
            (left as i32).max(0),
            (top as i32).max(0),
            (right as i32).min(self.pixmap.width() as i32),
            (bottom as i32).min(self.pixmap.height() as i32),
        ];
    }

    pub fn wipe(&mut self) {
        let area = self.clip;
        let stride = self.stride();
        let columns = area[0] as usize * 4..area[2] as usize * 4;
        for line in self.lines(area).chunks_exact_mut(stride) {
            line[columns.clone()].fill(0);
        }
    }

    pub fn clip_area(&self) -> [f32; 4] {
        self.clip.map(|edge| edge as f32)
    }

    pub fn fill(&mut self, path: &Path, color: Rgba, opacity: f32) {
        self.touch(around(path, 0.0));
        self.pixmap.fill_path(
            path,
            &paint(color, opacity),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    pub fn circle(&mut self, (x, y): (f32, f32), radius: f32, [r, g, b, a]: Rgba, opacity: f32) {
        let alpha = f32::from(a) / 255.0 * opacity;
        self.touch([
            (x - radius).floor() as i32,
            (y - radius).floor() as i32,
            (x + radius).ceil() as i32 + 1,
            (y + radius).ceil() as i32 + 1,
        ]);
        for row in (y - radius).floor() as i32..=(y + radius).ceil() as i32 {
            for column in (x - radius).floor() as i32..=(x + radius).ceil() as i32 {
                let distance = (column as f32 + 0.5 - x).hypot(row as f32 + 0.5 - y);
                let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0);
                self.blend(column, row, [r, g, b], alpha * coverage);
            }
        }
    }

    pub fn ring(&mut self, center: (f32, f32), radius: f32, width: f32, color: Rgba, opacity: f32) {
        if let Some(path) = PathBuilder::from_circle(center.0, center.1, radius) {
            self.stroke(&path, width, color, opacity);
        }
    }

    pub fn rounded(
        &mut self,
        [x, y, width, height]: [f32; 4],
        radius: f32,
        color: Rgba,
        opacity: f32,
    ) {
        let (right, bottom) = (x + width, y + height);
        let mut path = PathBuilder::new();
        path.move_to(x + radius, y);
        path.line_to(right - radius, y);
        path.quad_to(right, y, right, y + radius);
        path.line_to(right, bottom - radius);
        path.quad_to(right, bottom, right - radius, bottom);
        path.line_to(x + radius, bottom);
        path.quad_to(x, bottom, x, bottom - radius);
        path.line_to(x, y + radius);
        path.quad_to(x, y, x + radius, y);
        path.close();
        if let Some(path) = path.finish() {
            self.fill(&path, color, opacity);
        }
    }

    pub fn star(
        &mut self,
        (x, y): (f32, f32),
        radius: f32,
        filled: bool,
        color: Rgba,
        opacity: f32,
    ) {
        let Some(path) = star((x, y), radius, 0.0) else {
            return;
        };
        if filled {
            self.fill(&path, color, opacity);
        } else {
            self.stroke(&path, 1.4, color, opacity);
        }
    }

    pub fn stroke(&mut self, path: &Path, width: f32, color: Rgba, opacity: f32) {
        self.touch(around(path, width));
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        self.pixmap.stroke_path(
            path,
            &paint(color, opacity),
            &stroke,
            Transform::identity(),
            None,
        );
    }

    pub fn path_inside(&mut self, path: &Path, width: Option<f32>, color: Rgba, opacity: f32) {
        let area = path_area(path, width);
        let seen = overlap(area, self.clip);
        if is_empty(seen) {
            return;
        }
        if seen == area {
            match width {
                Some(width) => self.stroke(path, width, color, opacity),
                None => self.fill(path, color, opacity),
            }
            return;
        }
        let [across, down] = [seen[2] - seen[0], seen[3] - seen[1]];
        let Some(mut picture) = Pixmap::new(across as u32, down as u32) else {
            return;
        };
        let place = Transform::from_translate(-seen[0] as f32, -seen[1] as f32);
        let paint = paint(color, opacity);
        match width {
            Some(width) => {
                let stroke = Stroke {
                    width,
                    ..Stroke::default()
                };
                picture.stroke_path(path, &paint, &stroke, place, None);
            }
            None => picture.fill_path(path, &paint, FillRule::Winding, place, None),
        }
        let pixels = picture.data().as_chunks::<4>().0;
        let frame = [seen[0], seen[1], across, down].map(|edge| edge as f32);
        self.tile(frame, seen, 0.0, 1.0, |row| {
            Ink::Many(&pixels[((row - seen[1]) * across) as usize..])
        });
    }

    pub fn image(&mut self, image: &Image, frame: [f32; 4], radius: f32, opacity: f32) {
        let area = self.visible(frame);
        if is_empty(area) || image.pixels.is_empty() {
            return;
        }
        let [x, y, width, height] = frame;
        let whole = (image.width as f32, image.height as f32);
        if (width, height) == whole && x.fract() == 0.0 && y.fract() == 0.0 {
            let skipped = (area[0] - x as i32) as usize;
            return self.tile(frame, area, radius, opacity, |row| {
                Ink::Many(&image.line((row - y as i32) as usize)[skipped..])
            });
        }
        let (across, down) = (whole.0 / width, whole.1 / height);
        let offset = (area[0] as f32 + 0.5 - x) * across - 0.5;
        let columns = image.columns((area[2] - area[0]) as usize, offset, across);
        let used = columns[0].first..columns[columns.len() - 1].second + 1;
        self.touch(area);
        let plate = Plate::new(frame, area, radius, opacity);
        let stride = self.stride();
        let paint = |(first, lines): (usize, &mut [u8])| {
            let mut between = vec![[0; 4]; used.len()];
            let mut colors = vec![[0; 4]; columns.len()];
            for (row, line) in (area[1] + first as i32..).zip(lines.chunks_exact_mut(stride)) {
                let dy = row as f32 + 0.5 - y;
                let (Between { weight, .. }, upper, lower) = image.row(dy * down - 0.5);
                let upper = upper[used.clone()].as_flattened();
                let lower = lower[used.clone()].as_flattened();
                let mixed = between.as_flattened_mut().iter_mut();
                for (mixed, (upper, lower)) in mixed.zip(upper.iter().zip(lower)) {
                    *mixed = weigh([*upper, *lower].map(u16::from), weight);
                }
                for (color, column) in colors.iter_mut().zip(&columns) {
                    let ends = [column.first, column.second];
                    let ends = ends.map(|at| between[at - used.start]);
                    *color = weigh_color(ends, column.weight);
                }
                plate.lay(line, row, &Ink::Many(&colors));
            }
        };
        share(self.lines(area), stride, columns.len(), paint);
    }

    pub fn image_turned(
        &mut self,
        image: &Image,
        frame: [f32; 4],
        (radius, turn): (f32, f32),
        opacity: f32,
    ) {
        let area = self.visible(turned_bounds(frame, turn));
        if is_empty(area) || image.pixels.is_empty() {
            return;
        }
        self.touch(area);
        let [x, y, width, height] = frame;
        let (middle_x, middle_y) = (x + width / 2.0, y + height / 2.0);
        let (sin, cos) = turn.sin_cos();
        let across = image.width as f32 / width;
        let down = image.height as f32 / height;
        let last = (image.width as i32 - 1, image.height as i32 - 1);
        let stride = self.stride();
        let texel = |x: i32, y: i32| {
            let color = image.pixels[y as usize * image.width + x as usize];
            u32::from_le_bytes(color)
        };
        let deep = (radius + 1.0).max(1.0 / across).max(1.0 / down);
        let whole = (opacity * 256.0) as u32;
        let paint = |(first, lines): (usize, &mut [u8])| {
            for (row, line) in (area[1] + first as i32..).zip(lines.chunks_exact_mut(stride)) {
                let line = &mut line.as_chunks_mut::<4>().0[area[0] as usize..area[2] as usize];
                let far_y = row as f32 + 0.5 - middle_y;
                let near_x = area[0] as f32 + 0.5 - middle_x;
                let start = (
                    near_x * cos + far_y * sin + width / 2.0,
                    far_y * cos - near_x * sin + height / 2.0,
                );
                let inside = within((start.0, cos), (deep, width - deep));
                let other = within((start.1, -sin), (deep, height - deep));
                let from = (inside.0.max(other.0).max(0.0).ceil() as usize).min(line.len());
                let to = inside.1.min(other.1).max(0.0).floor() as usize;
                let to = to.clamp(from, line.len());
                let place = |column: usize| {
                    let along = column as f32;
                    (start.0 + along * cos, start.1 - along * sin)
                };
                for column in (0..from).chain(to..line.len()) {
                    let (dx, dy) = place(column);
                    let out = outside(radius - dx.min(width - dx), radius - dy.min(height - dy));
                    let strength = (radius + 0.5 - out).clamp(0.0, 1.0) * opacity;
                    if strength > 0.0 {
                        let from = (dx * across - 0.5, dy * down - 0.5);
                        let color =
                            blend(from, |x, y| texel(x.clamp(0, last.0), y.clamp(0, last.1)));
                        lay(&mut line[column], mix(0, color, (strength * 256.0) as u32));
                    }
                }
                let (dx, dy) = place(from);
                let mut source = [dx * across - 0.5, dy * down - 0.5].map(fixed);
                let step = [cos * across, -sin * down].map(fixed);
                for pixel in &mut line[from..to] {
                    let [left, top] = source.map(|at| (at >> FINE) as usize);
                    let [beside, below] = source.map(|at| (at >> (FINE - 8)) as u32 & 255);
                    let at = top * image.width + left;
                    let pair = |at: usize| {
                        let pair = &image.pixels[at..at + 2];
                        mix(
                            u32::from_le_bytes(pair[0]),
                            u32::from_le_bytes(pair[1]),
                            beside,
                        )
                    };
                    let color = mix(pair(at), pair(at + image.width), below);
                    lay(
                        pixel,
                        if whole == 256 {
                            color
                        } else {
                            mix(0, color, whole)
                        },
                    );
                    source = [source[0] + step[0], source[1] + step[1]];
                }
            }
        };
        let columns = (area[2] - area[0]) as usize;
        share(self.lines(area), stride, columns, paint);
    }

    pub fn cast(&mut self, card: [f32; 4], radius: f32, (down, reach): (f32, f32), strength: f32) {
        let [x, y, width, height] = card;
        let around = [x - reach, y + down - reach];
        let area = self.visible([
            around[0],
            around[1],
            width + reach * 2.0,
            height + reach * 2.0,
        ]);
        if is_empty(area) {
            return;
        }
        self.touch(area);
        let covering = Plate::new(card, area, radius, 1.0);
        let stride = self.stride();
        for (row, line) in (area[1]..).zip(self.lines(area).chunks_exact_mut(stride)) {
            let dy = row as f32 + 0.5 - y;
            let covered = if dy < 1.0 || dy > height - 1.0 {
                0..0
            } else {
                covering.inner(dy)
            };
            let dy = dy - down;
            let outside_y = radius - dy.min(height - dy);
            let line = &mut line.as_chunks_mut::<4>().0[area[0] as usize..area[2] as usize];
            for index in (0..covered.start).chain(covered.end..line.len()) {
                let dx = (area[0] + index as i32) as f32 + 0.5 - x;
                let far = outside(radius - dx.min(width - dx), outside_y) - radius;
                let share = (1.0 - far / reach).clamp(0.0, 1.0);
                let alpha = strength * share * share * 255.0;
                lay(&mut line[index], (alpha as u32) << 24);
            }
        }
    }

    pub fn panel(&mut self, frame: [f32; 4], radius: f32, [r, g, b, a]: Rgba, opacity: f32) {
        let shade = |channel: u8| (u32::from(channel) * u32::from(a) / 255) as u8;
        let color = u32::from_le_bytes([shade(b), shade(g), shade(r), a]);
        self.tile(frame, self.visible(frame), radius, opacity, |_| {
            Ink::One(color)
        });
    }

    pub fn strip(&mut self, frame: [f32; 4], radius: f32, inset: f32, stops: &[Rgba]) {
        let area = self.visible(frame);
        let Some(last) = stops.len().checked_sub(1).filter(|last| *last > 0) else {
            return;
        };
        let start = frame[0] + inset;
        let length = (frame[2] - inset * 2.0).max(1.0);
        let colors: Vec<[u8; 4]> = (area[0]..area[2])
            .map(|column| {
                let share = ((column as f32 + 0.5 - start) / length).clamp(0.0, 1.0);
                let place = share * last as f32;
                let first = (place as usize).min(last - 1);
                let [r, g, b, _] = shade(stops[first], stops[first + 1], place - first as f32);
                [b, g, r, 255]
            })
            .collect();
        self.tile(frame, area, radius, 1.0, |_| Ink::Many(&colors));
    }

    fn visible(&self, [x, y, width, height]: [f32; 4]) -> Area {
        let [left, top, right, bottom] = self.clip;
        [
            (x.floor() as i32).max(left),
            (y.floor() as i32).max(top),
            ((x + width).ceil() as i32).min(right),
            ((y + height).ceil() as i32).min(bottom),
        ]
    }

    fn stride(&self) -> usize {
        self.pixmap.width() as usize * 4
    }

    fn lines(&mut self, [_, top, _, bottom]: Area) -> &mut [u8] {
        let stride = self.stride();
        &mut self.pixmap.data_mut()[top as usize * stride..bottom as usize * stride]
    }

    fn tile<'b>(
        &mut self,
        frame: [f32; 4],
        area: Area,
        radius: f32,
        opacity: f32,
        ink: impl Fn(i32) -> Ink<'b>,
    ) {
        if is_empty(area) {
            return;
        }
        self.touch(area);
        let plate = Plate::new(frame, area, radius, opacity);
        let stride = self.stride();
        for (row, line) in (area[1]..).zip(self.lines(area).chunks_exact_mut(stride)) {
            plate.lay(line, row, &ink(row));
        }
    }

    pub fn mask(
        &mut self,
        mask: &[u8],
        (x, y, width, height): (i32, i32, i32, i32),
        [r, g, b]: [u8; 3],
        opacity: f32,
    ) {
        let area = overlap([x, y, x + width, y + height], self.clip);
        if is_empty(area) || mask.len() < (width * height) as usize {
            return;
        }
        let color = u32::from_le_bytes([b, g, r, 255]);
        let strength = (opacity.clamp(0.0, 1.0) * 257.0) as u32;
        let stride = self.stride();
        let skipped = (area[0] - x) as usize;
        for (row, line) in (area[1]..).zip(self.lines(area).chunks_exact_mut(stride)) {
            let line = &mut line.as_chunks_mut::<4>().0[area[0] as usize..area[2] as usize];
            let start = ((row - y) * width) as usize + skipped;
            for (pixel, covered) in line.iter_mut().zip(&mask[start..]) {
                match (u32::from(*covered) * strength) >> 8 {
                    0 => {}
                    255.. => *pixel = color.to_le_bytes(),
                    covered => {
                        let weight = covered + (covered >> 7);
                        *pixel = mix(u32::from_le_bytes(*pixel), color, weight).to_le_bytes();
                    }
                }
            }
        }
        self.touch(area);
    }

    pub fn blend(&mut self, x: i32, y: i32, [r, g, b]: [u8; 3], alpha: f32) {
        let [left, top, right, bottom] = self.clip;
        if x < left || y < top || x >= right || y >= bottom || alpha <= 0.0 {
            return;
        }
        let index = y as usize * self.pixmap.width() as usize + x as usize;
        let pixel = &mut self.pixmap.data_mut().as_chunks_mut::<4>().0[index];
        let color = u32::from_le_bytes([b, g, r, 255]);
        *pixel = mix(u32::from_le_bytes(*pixel), color, (alpha * 256.0) as u32).to_le_bytes();
    }
}

impl Plate {
    fn new(frame: [f32; 4], area: Area, radius: f32, opacity: f32) -> Self {
        let [left, _, right, _] = area;
        let [x, _, width, _] = frame;
        let column = |edge: f32| ((edge as i32).clamp(left, right) - left) as usize;
        let covered = |inset: f32| {
            let start = column((x + inset - 0.5).ceil());
            start..column((x + width - inset + 0.5).floor()).max(start)
        };
        Self {
            frame,
            area,
            radius,
            opacity,
            bent: covered(radius),
            straight: covered(radius.min(0.5)),
        }
    }

    fn inner(&self, dy: f32) -> Range<usize> {
        if dy.min(self.frame[3] - dy) < self.radius {
            self.bent.clone()
        } else {
            self.straight.clone()
        }
    }

    fn lay(&self, line: &mut [u8], row: i32, ink: &Ink) {
        let ([left, _, right, _], radius) = (self.area, self.radius);
        let [x, y, width, height] = self.frame;
        let pixels = &mut line.as_chunks_mut::<4>().0[left as usize..right as usize];
        let strength = |outside| (coverage(outside, radius) * self.opacity * 256.0) as u32;
        let dy = row as f32 + 0.5 - y;
        let outside_y = radius - dy.min(height - dy);
        let inner = self.inner(dy);
        ink.lay(pixels, inner.clone(), strength(outside_y));
        for index in (0..inner.start).chain(inner.end..pixels.len()) {
            let dx = (left + index as i32) as f32 + 0.5 - x;
            let outside = outside(radius - dx.min(width - dx), outside_y);
            ink.lay(pixels, index..index + 1, strength(outside));
        }
    }
}

fn outside(across: f32, down: f32) -> f32 {
    if across > 0.0 && down > 0.0 {
        across.hypot(down)
    } else {
        across.max(down)
    }
}

fn coverage(outside: f32, radius: f32) -> f32 {
    if outside <= 0.0 {
        1.0
    } else {
        (radius + 0.5 - outside).clamp(0.0, 1.0)
    }
}

fn weigh([from, to]: [u16; 2], weight: u32) -> u16 {
    let weight = weight as u16;
    (from * (256 - weight) + to * weight) >> 8
}

fn weigh_color(ends: [[u16; 4]; 2], weight: u32) -> [u8; 4] {
    let [from, to] = ends.map(|[b, g, r, a]| {
        u64::from(b) | u64::from(g) << 16 | u64::from(r) << 32 | u64::from(a) << 48
    });
    let weight = u64::from(weight);
    let [b, _, g, _, r, _, a, _] = ((from * (256 - weight) + to * weight) >> 8).to_le_bytes();
    [b, g, r, a]
}

impl Ink<'_> {
    fn lay(&self, pixels: &mut [[u8; 4]], range: Range<usize>, strength: u32) {
        let pixels = &mut pixels[range.clone()];
        let colors = match self {
            Self::One(color) => {
                let source = mix(0, *color, strength);
                return pixels.iter_mut().for_each(|pixel| lay(pixel, source));
            }
            Self::Many(colors) => &colors[range],
        };
        if !colors.iter().all(|[.., alpha]| *alpha == 255) {
            for (pixel, color) in pixels.iter_mut().zip(colors) {
                lay(pixel, mix(0, u32::from_le_bytes(*color), strength));
            }
        } else if strength == 256 {
            pixels.copy_from_slice(colors);
        } else {
            let alpha = (255 * strength) >> 8;
            let kept = 256 - alpha - (alpha >> 7);
            let pixels = pixels.as_flattened_mut().iter_mut();
            for (pixel, color) in pixels.zip(colors.as_flattened()) {
                let color = weigh([0, u16::from(*color)], strength);
                *pixel = (color + weigh([0, u16::from(*pixel)], kept)) as u8;
            }
        }
    }
}

fn lay(pixel: &mut [u8; 4], source: u32) {
    let alpha = source >> 24;
    *pixel = if alpha == 255 {
        source.to_le_bytes()
    } else {
        let kept = mix(0, u32::from_le_bytes(*pixel), 256 - alpha - (alpha >> 7));
        source.saturating_add(kept).to_le_bytes()
    };
}

fn fixed(value: f32) -> i64 {
    (f64::from(value) * (1_i64 << FINE) as f64) as i64
}

fn blend((x, y): (f32, f32), at: impl Fn(i32, i32) -> u32) -> u32 {
    let (left, top) = (x.floor(), y.floor());
    let weigh = |share: f32| (share * 256.0) as u32;
    let (beside, below) = (weigh(x - left), weigh(y - top));
    let (left, top) = (left as i32, top as i32);
    let upper = mix(at(left, top), at(left + 1, top), beside);
    let lower = mix(at(left, top + 1), at(left + 1, top + 1), beside);
    mix(upper, lower, below)
}

fn within((start, step): (f32, f32), (least, most): (f32, f32)) -> (f32, f32) {
    if least >= most {
        return (0.0, 0.0);
    }
    if step.abs() < 1e-6 {
        let fits = (least..most).contains(&start);
        return if fits { (0.0, f32::MAX) } else { (0.0, 0.0) };
    }
    let (one, other) = ((least - start) / step, (most - start) / step);
    (one.min(other), one.max(other))
}

fn share(
    lines: &mut [u8],
    stride: usize,
    columns: usize,
    paint: impl Fn((usize, &mut [u8])) + Sync,
) {
    let rows = lines.len() / stride;
    if rows * columns < WORTH_SHARING {
        return paint((0, lines));
    }
    let band = rows.div_ceil(THREADS * 2);
    let bands = Mutex::new((0..).step_by(band).zip(lines.chunks_mut(band * stride)));
    let work = || {
        while let Some(band) = bands.lock().ok().and_then(|mut bands| bands.next()) {
            paint(band);
        }
    };
    thread::scope(|scope| {
        for _ in 1..THREADS {
            let _ = thread::Builder::new().spawn_scoped(scope, work);
        }
        work();
    });
}

pub fn overlap(one: Area, other: Area) -> Area {
    [
        one[0].max(other[0]),
        one[1].max(other[1]),
        one[2].min(other[2]),
        one[3].min(other[3]),
    ]
}

pub fn turned_bounds([x, y, width, height]: [f32; 4], turn: f32) -> [f32; 4] {
    let (sin, cos) = (turn.sin().abs(), turn.cos().abs());
    let across = width * cos + height * sin + 2.0;
    let down = height * cos + width * sin + 2.0;
    [
        x + (width - across) / 2.0,
        y + (height - down) / 2.0,
        across,
        down,
    ]
}

pub fn is_empty(area: Area) -> bool {
    area[0] >= area[2] || area[1] >= area[3]
}

pub fn path_area(path: &Path, width: Option<f32>) -> Area {
    around(path, width.unwrap_or(0.0))
}

pub fn star((x, y): (f32, f32), radius: f32, turn: f32) -> Option<Path> {
    let reach = radius * STAR_GROWTH;
    let mut path = PathBuilder::new();
    path.move_to(0.0, -1.0);
    for quarter in 0..4 {
        let around = |(px, py): (f32, f32)| match quarter {
            0 => (px, py),
            1 => (-py, px),
            2 => (-px, -py),
            _ => (py, -px),
        };
        for curve in STAR_EDGE {
            let [near, far, end] = curve.map(around);
            path.cubic_to(near.0, near.1, far.0, far.1, end.0, end.1);
        }
    }
    path.close();
    let (sin, cos) = turn.sin_cos();
    let (sin, cos) = (sin * reach, cos * reach);
    path.finish()?
        .transform(Transform::from_row(cos, sin, -sin, cos, x, y))
}

fn around(path: &Path, margin: f32) -> Area {
    let bounds = path.bounds();
    [
        (bounds.left() - margin).floor() as i32 - 1,
        (bounds.top() - margin).floor() as i32 - 1,
        (bounds.right() + margin).ceil() as i32 + 1,
        (bounds.bottom() + margin).ceil() as i32 + 1,
    ]
}

fn paint([r, g, b, a]: Rgba, opacity: f32) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(b, g, r, (f32::from(a) * opacity) as u8);
    paint
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_at_rest_looks_the_same_after_every_turn() {
        let draw = |turn: f32| {
            let (mut pixels, mut touched) = (vec![0; 48 * 48 * 4], Vec::new());
            let mut canvas = Canvas::new(&mut pixels, 48, 48, &mut touched).unwrap();
            let path = star((24.0, 24.0), 16.0, turn).unwrap();
            canvas.fill(&path, [255; 4], 1.0);
            drop(canvas);
            pixels
        };
        let still = draw(0.0);
        for turns in 1..4 {
            let turned = draw(STAR_TURN * turns as f32);
            let close = |(a, b): (&u8, &u8)| a.abs_diff(*b) < 48;
            assert!(still.iter().zip(&turned).all(close), "{turns}");
        }
        let leaning = draw(STAR_TURN / 2.0);
        assert_ne!(still, leaning);
    }

    #[test]
    fn blend_writes_bgra() {
        let (mut pixels, mut touched) = ([0; 4], Vec::new());
        Canvas::new(&mut pixels, 1, 1, &mut touched)
            .unwrap()
            .blend(0, 0, [10, 20, 30], 1.0);
        assert_eq!(pixels, [30, 20, 10, 255]);
    }

    #[test]
    fn circle_stays_inside_the_clip() {
        let (mut pixels, mut touched) = ([0; 16 * 16 * 4], Vec::new());
        let mut canvas = Canvas::new(&mut pixels, 16, 16, &mut touched).unwrap();
        canvas.clip([0.0, 0.0, 16.0, 8.0]);
        canvas.circle((8.0, 8.0), 5.0, [255; 4], 1.0);
        assert_eq!(pixels[(7 * 16 + 8) * 4 + 3], 255);
        assert!(pixels[8 * 16 * 4..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn blend_ignores_pixels_outside_the_clip() {
        let (mut pixels, mut touched) = ([0; 8], Vec::new());
        let mut canvas = Canvas::new(&mut pixels, 2, 1, &mut touched).unwrap();
        canvas.clip([0.0, 0.0, 1.0, 1.0]);
        canvas.blend(1, 0, [255; 3], 1.0);
        canvas.blend(-1, 0, [255; 3], 1.0);
        assert_eq!(pixels, [0; 8]);
    }

    #[test]
    fn still_areas_are_erased_but_not_reported() {
        let (mut pixels, mut touched) = (vec![0; 32 * 32 * 4], Vec::new());
        let mut canvas = Canvas::new(&mut pixels, 32, 32, &mut touched).unwrap();
        canvas.still = true;
        canvas.circle((8.0, 8.0), 3.0, [255; 4], 1.0);
        canvas.still = false;
        canvas.circle((20.0, 20.0), 3.0, [255; 4], 1.0);
        assert_eq!(canvas.into_changed().len(), 1);
        assert_eq!(touched.len(), 2);
    }

    #[test]
    fn images_are_exact_at_full_size_with_rounded_corners() {
        let image = Image {
            pixels: (0..400)
                .map(|index| [(index % 251) as u8, 7, 9, 255])
                .collect(),
            width: 20,
            height: 20,
        };
        let (mut pixels, mut touched) = (vec![0; 32 * 32 * 4], Vec::new());
        let mut canvas = Canvas::new(&mut pixels, 32, 32, &mut touched).unwrap();
        canvas.image(&image, [4.0, 4.0, 20.0, 20.0], 6.0, 1.0);
        let at = |x: usize, y: usize| pixels[(y * 32 + x) * 4..][..4].to_vec();
        assert_eq!(at(14, 14), image.pixels[10 * 20 + 10]);
        assert_eq!(at(4, 14), image.pixels[10 * 20]);
        assert_eq!(at(4, 4), [0; 4]);
        assert_eq!(at(24, 14), [0; 4]);
    }

    #[test]
    fn a_thin_turned_image_paints_only_itself() {
        let image = Image {
            pixels: vec![[200, 200, 200, 255]; 400],
            width: 20,
            height: 20,
        };
        for step in 0..40 {
            let (mut pixels, mut touched) = (vec![0; 64 * 64 * 4], Vec::new());
            let mut canvas = Canvas::new(&mut pixels, 64, 64, &mut touched).unwrap();
            let turn = step as f32 * 0.17;
            canvas.image_turned(&image, [31.0, 12.0, 2.0, 40.0], (0.5, turn), 1.0);
            let painted = pixels.iter().skip(3).step_by(4).filter(|it| **it > 0);
            let painted = painted.count();
            assert!((60..180).contains(&painted), "{turn}: {painted}");
        }
    }

    #[test]
    fn a_turned_image_keeps_its_middle_and_its_bounds() {
        let image = Image {
            pixels: (0..400)
                .map(|index| [if index % 20 < 10 { 200 } else { 40 }, 7, 9, 255])
                .collect(),
            width: 20,
            height: 20,
        };
        let draw = |turn: f32| {
            let (mut pixels, mut touched) = (vec![0; 32 * 32 * 4], Vec::new());
            let mut canvas = Canvas::new(&mut pixels, 32, 32, &mut touched).unwrap();
            canvas.image_turned(&image, [6.0, 6.0, 20.0, 20.0], (0.5, turn), 1.0);
            pixels
        };
        let color = |pixels: &[u8], x: usize, y: usize| pixels[(y * 32 + x) * 4];
        let straight = draw(0.0);
        assert_eq!(
            (color(&straight, 10, 16), color(&straight, 22, 16)),
            (200, 40)
        );
        let quarter = draw(FRAC_PI_2);
        assert_eq!(
            (color(&quarter, 16, 10), color(&quarter, 16, 22)),
            (200, 40)
        );
        let tilted = draw(0.2);
        let [x, y, width, height] = turned_bounds([6.0, 6.0, 20.0, 20.0], 0.2);
        for (index, pixel) in tilted.as_chunks::<4>().0.iter().enumerate() {
            let (across, down) = ((index % 32) as f32 + 0.5, (index / 32) as f32 + 0.5);
            let inside = across > x && across < x + width && down > y && down < y + height;
            assert!(inside || pixel[3] == 0, "{across} {down}");
        }
        assert_eq!(tilted[(16 * 32 + 16) * 4 + 3], 255);
    }

    #[test]
    fn a_mask_is_painted_in_its_color_and_inside_the_clip() {
        let (mut pixels, mut touched) = (vec![0; 8 * 4 * 4], Vec::new());
        let mut canvas = Canvas::new(&mut pixels, 8, 4, &mut touched).unwrap();
        canvas.panel([0.0, 0.0, 8.0, 4.0], 0.0, [0, 0, 0, 255], 1.0);
        canvas.clip([0.0, 0.0, 8.0, 2.0]);
        let mask = [255, 128, 0, 255, 255, 255];
        canvas.mask(&mask, (-1, 1, 3, 2), [200, 100, 50], 1.0);
        let at = |x: usize, y: usize| pixels[(y * 8 + x) * 4..][..4].to_vec();
        assert_eq!(at(0, 1)[3], 255);
        assert!((95..=105).contains(&at(0, 1)[2]));
        assert_eq!(at(1, 1), [0, 0, 0, 255]);
        assert_eq!(at(0, 2), [0, 0, 0, 255]);
        let mut canvas = Canvas::new(&mut pixels, 8, 4, &mut touched).unwrap();
        canvas.mask(&[255], (3, 3, 1, 1), [200, 100, 50], 1.0);
        assert_eq!(pixels[(3 * 8 + 3) * 4..][..4], [50, 100, 200, 255]);
    }

    #[test]
    fn panels_respect_the_clip() {
        let (mut pixels, mut touched) = (vec![0; 32 * 32 * 4], Vec::new());
        let mut canvas = Canvas::new(&mut pixels, 32, 32, &mut touched).unwrap();
        canvas.clip([0.0, 0.0, 32.0, 10.0]);
        canvas.panel([4.0, 4.0, 20.0, 20.0], 5.0, [10, 20, 30, 255], 1.0);
        assert_eq!(pixels[(9 * 32 + 14) * 4..][..4], [30, 20, 10, 255]);
        assert!(pixels[10 * 32 * 4..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn whole_rows_look_like_single_pixels() {
        let color = [200, 120, 40, 230];
        for case in 0..400_u32 {
            let part = |salt: u32, most: f32| {
                (case.wrapping_mul(salt).wrapping_mul(2_654_435_761) >> 20) as f32 / 4096.0 * most
            };
            let frame = [
                part(3, 20.0) - 4.0,
                part(5, 20.0) - 4.0,
                2.0 + part(7, 30.0),
                2.0 + part(11, 30.0),
            ];
            let [x, y, width, height] = frame;
            let radius = part(13, width.min(height) / 2.0);
            let opacity = if case % 3 == 0 { 1.0 } else { part(17, 1.0) };
            let (mut pixels, mut touched) = (vec![90; 32 * 32 * 4], Vec::new());
            let mut canvas = Canvas::new(&mut pixels, 32, 32, &mut touched).unwrap();
            canvas.panel(frame, radius, color, opacity);
            let area = canvas.visible(frame);
            for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let (column, row) = (index as i32 % 32, index as i32 / 32);
                let mut expected = [90; 4];
                if column >= area[0] && column < area[2] && row >= area[1] && row < area[3] {
                    let (dx, dy) = (column as f32 + 0.5 - x, row as f32 + 0.5 - y);
                    let across = radius - dx.min(width - dx);
                    let down = radius - dy.min(height - dy);
                    let outside = if across > 0.0 && down > 0.0 {
                        across.hypot(down)
                    } else {
                        across.max(down)
                    };
                    let strength = (coverage(outside, radius) * opacity * 256.0) as u32;
                    let shade = |channel: u32| (channel * 230 / 255) as u8;
                    let source = u32::from_le_bytes([shade(40), shade(120), shade(200), 230]);
                    lay(&mut expected, mix(0, source, strength));
                }
                assert_eq!(*pixel, expected, "case {case} at {column},{row}");
            }
        }
    }

    #[test]
    fn a_big_picture_looks_the_same_when_several_threads_draw_it() {
        let (wide, tall) = (640_usize, 400_usize);
        let color = |at: usize| [(at % 249) as u8, (at / 7 % 251) as u8, (at % 83) as u8, 255];
        let image = Image {
            pixels: (0..500 * 300).map(color).collect(),
            width: 500,
            height: 300,
        };
        let draw = |parts: &[[f32; 4]]| {
            let (mut pixels, mut touched) = (vec![90; wide * tall * 4], Vec::new());
            let size = (wide as u32, tall as u32);
            let mut canvas = Canvas::new(&mut pixels, size.0, size.1, &mut touched).unwrap();
            for part in parts {
                canvas.clip(*part);
                canvas.image(&image, [10.3, 5.6, 617.2, 370.3], 12.0, 0.6);
            }
            pixels
        };
        let shared = draw(&[[0.0, 0.0, 640.0, 400.0]]);
        let parts = [0, 1, 2, 3].map(|part| {
            let top = part as f32 * 100.0;
            [0.0, top, 640.0, top + 100.0]
        });
        const { assert!(617 * 370 > WORTH_SHARING && 640 * 100 < WORTH_SHARING) };
        assert!(shared == draw(&parts) && shared[(200 * wide + 320) * 4..][..4] != [90; 4]);
    }

    #[test]
    fn a_shadow_lies_around_its_card_and_fades_away() {
        let (mut pixels, mut touched) = (vec![0; 120 * 120 * 4], Vec::new());
        let mut canvas = Canvas::new(&mut pixels, 120, 120, &mut touched).unwrap();
        canvas.cast([30.0, 30.0, 60.0, 50.0], 8.0, (4.0, 20.0), 0.4);
        let depth = |x: usize, y: usize| pixels[(y * 120 + x) * 4 + 3];
        assert_eq!((depth(60, 55), depth(31, 55), depth(60, 33)), (0, 0, 0));
        assert!(depth(60, 81) > 80 && depth(60, 81) > depth(60, 28));
        let below: Vec<u8> = (84..106).map(|y| depth(60, y)).collect();
        assert!(below.is_sorted_by(|near, far| near >= far) && below[20] == 0);
        assert_eq!(depth(27, 60), depth(92, 60));
        assert_eq!((depth(5, 55), depth(115, 55), depth(60, 5)), (0, 0, 0));
    }

    #[test]
    fn a_strip_goes_through_its_colors_evenly() {
        let (mut pixels, mut touched) = (vec![0; 101 * 3 * 4], Vec::new());
        let stops = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
        let mut canvas = Canvas::new(&mut pixels, 101, 3, &mut touched).unwrap();
        canvas.strip([0.0, 0.0, 101.0, 3.0], 0.0, 10.0, &stops);
        let at = |column: usize| <[u8; 4]>::try_from(&pixels[column * 4..][..4]).unwrap();
        assert_eq!((at(0), at(9)), ([0, 0, 255, 255], [0, 0, 255, 255]));
        assert_eq!(at(50), [0, 255, 0, 255]);
        assert_eq!((at(91), at(100)), ([255, 0, 0, 255], [255, 0, 0, 255]));
        let [b, g, r, _] = at(30);
        assert!(b == 0 && g.abs_diff(r) < 8, "{g} {r}");
    }

    #[test]
    fn a_cut_path_looks_like_the_whole_one() {
        let draw = |parts: &[[f32; 4]]| {
            let (mut pixels, mut touched) = (vec![40; 32 * 32 * 4], Vec::new());
            let mut canvas = Canvas::new(&mut pixels, 32, 32, &mut touched).unwrap();
            let path = star((15.3, 16.2), 11.0, 0.4).unwrap();
            for part in parts {
                canvas.clip(*part);
                canvas.path_inside(&path, None, [200, 90, 30, 255], 0.8);
                canvas.path_inside(&path, Some(2.0), [20, 190, 230, 255], 1.0);
            }
            pixels
        };
        let whole = draw(&[[0.0, 0.0, 32.0, 32.0]]);
        let halves = draw(&[[0.0, 0.0, 13.0, 32.0], [13.0, 0.0, 32.0, 32.0]]);
        let near = |(one, other): (&u8, &u8)| one.abs_diff(*other) <= 16;
        assert!(whole.iter().zip(&halves).all(near) && whole.iter().any(|&byte| byte > 150));
    }

    #[test]
    fn next_frame_erases_everything_touched() {
        let (mut pixels, mut touched) = (vec![0; 64 * 64 * 4], Vec::new());
        let mut canvas = Canvas::new(&mut pixels, 64, 64, &mut touched).unwrap();
        canvas.circle((60.0, 60.0), 9.3, [255; 4], 1.0);
        canvas.ring((20.4, 20.7), 9.3, 2.5, [255; 4], 1.0);
        canvas.rounded([3.5, 40.5, 20.0, 12.0], 4.0, [255; 4], 1.0);
        assert!(pixels.iter().any(|&byte| byte != 0));
        Canvas::new(&mut pixels, 64, 64, &mut touched).unwrap();
        assert!(pixels.iter().all(|&byte| byte == 0) && touched.is_empty());
    }
}
