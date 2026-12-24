use std::f32::consts::{FRAC_PI_2, PI};

use tiny_skia::{FillRule, Paint, Path, PathBuilder, PixmapMut, Stroke, Transform};

use crate::{
    config::Rgba,
    genie::Funnel,
    image::{Image, mix},
};

const POUR_BAND: i32 = 48;

pub type Area = [i32; 4];

pub struct Canvas<'a> {
    pixmap: PixmapMut<'a>,
    clip: Area,
    touched: &'a mut Vec<Area>,
    changed: Vec<Area>,
    pub still: bool,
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
        let mut path = PathBuilder::new();
        for point in 0..10 {
            let reach = if point % 2 == 0 {
                radius
            } else {
                radius * 0.45
            };
            let angle = point as f32 * PI / 5.0 - FRAC_PI_2;
            let (px, py) = (x + angle.cos() * reach, y + angle.sin() * reach);
            if point == 0 {
                path.move_to(px, py);
            } else {
                path.line_to(px, py);
            }
        }
        path.close();
        let Some(path) = path.finish() else { return };
        if filled {
            self.fill(&path, color, opacity);
        } else {
            self.stroke(&path, 1.4, color, opacity);
        }
    }

    fn stroke(&mut self, path: &Path, width: f32, color: Rgba, opacity: f32) {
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

    pub fn image(&mut self, image: &Image, frame: [f32; 4], radius: f32, opacity: f32) {
        let area = self.visible(frame);
        if area[0] >= area[2] || image.pixels.is_empty() {
            return;
        }
        let [x, _, width, height] = frame;
        let (across, down) = (image.width as f32 / width, image.height as f32 / height);
        let offset = (area[0] as f32 + 0.5 - x) * across - 0.5;
        let columns = image.columns((area[2] - area[0]) as usize, offset, across);
        self.tile(frame, area, radius, opacity, |dy| {
            let (between, upper, lower) = image.row(dy * down - 0.5);
            let columns = &columns;
            move |index| {
                let column = columns[index];
                let at = |line: &[[u8; 4]]| {
                    let first = u32::from_le_bytes(line[column.first]);
                    let second = u32::from_le_bytes(line[column.second]);
                    mix(first, second, column.weight)
                };
                mix(at(upper), at(lower), between.weight)
            }
        });
    }

    pub fn pour(
        &mut self,
        source: &[[u8; 4]],
        (width, height): (usize, usize),
        funnel: &Funnel,
        opacity: f32,
    ) {
        if width == 0 || source.len() < width * height {
            return;
        }
        let (top, bottom) = (funnel.top.round() as i32, funnel.bottom.round() as i32);
        let screen = [self.pixmap.width() as i32, self.pixmap.height() as i32];
        let stride = screen[0] as usize;
        let strength = (opacity.clamp(0.0, 1.0) * 256.0) as u32;
        let down = height as f32 / (bottom - top).max(1) as f32;
        let mut band = [i32::MAX, 0, 0, 0];
        for row in top.max(0)..bottom.min(screen[1]) {
            let (left, right) = funnel.sides(row as f32 + 0.5);
            let (start, end) = (left.round() as i32, right.round() as i32);
            let (from, to) = (start.max(0), end.min(screen[0]));
            if from >= to {
                continue;
            }
            if band[0] == i32::MAX {
                band = [from, row, to, row + 1];
            }
            band = [band[0].min(from), band[1], band[2].max(to), row + 1];
            if band[3] - band[1] >= POUR_BAND {
                self.touch(band);
                band[0] = i32::MAX;
            }
            let line = ((row - top) as f32 + 0.5) * down;
            let line = (line as usize).min(height - 1) * width;
            let texels = &source[line..line + width];
            let step = ((width as u64) << 32) / (end - start) as u64;
            let mut position = step * (from - start) as u64 + step / 2;
            let first = row as usize * stride;
            let pixels =
                &mut self.pixmap.data_mut()[(first + from as usize) * 4..(first + to as usize) * 4];
            for pixel in pixels.as_chunks_mut::<4>().0 {
                let color = texels[(position >> 32) as usize];
                position += step;
                *pixel = if strength == 256 {
                    color
                } else {
                    mix(0, u32::from_le_bytes(color), strength).to_le_bytes()
                };
            }
        }
        if band[0] != i32::MAX {
            self.touch(band);
        }
    }

    pub fn panel(&mut self, frame: [f32; 4], radius: f32, [r, g, b, a]: Rgba, opacity: f32) {
        let shade = |channel: u8| (u32::from(channel) * u32::from(a) / 255) as u8;
        let color = u32::from_le_bytes([shade(b), shade(g), shade(r), a]);
        self.tile(frame, self.visible(frame), radius, opacity, |_| {
            move |_| color
        });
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

    fn tile<Line: Fn(usize) -> u32>(
        &mut self,
        [x, y, width, height]: [f32; 4],
        area: Area,
        radius: f32,
        opacity: f32,
        line_at: impl Fn(f32) -> Line,
    ) {
        let [left, top, right, bottom] = area;
        if left >= right || top >= bottom {
            return;
        }
        self.touch(area);
        let stride = self.pixmap.width() as usize;
        for row in top..bottom {
            let dy = row as f32 + 0.5 - y;
            let color_at = line_at(dy);
            let outside_y = radius - dy.min(height - dy);
            let first = row as usize * stride;
            let pixels = &mut self.pixmap.data_mut()
                [(first + left as usize) * 4..(first + right as usize) * 4];
            for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let dx = (left + index as i32) as f32 + 0.5 - x;
                let outside_x = radius - dx.min(width - dx);
                let coverage = if outside_x <= 0.0 && outside_y <= 0.0 {
                    1.0
                } else if outside_x > 0.0 && outside_y > 0.0 {
                    (radius + 0.5 - outside_x.hypot(outside_y)).clamp(0.0, 1.0)
                } else {
                    (radius + 0.5 - outside_x.max(outside_y)).clamp(0.0, 1.0)
                };
                let strength = (coverage * opacity * 256.0) as u32;
                let source = mix(0, color_at(index), strength);
                let alpha = source >> 24;
                *pixel = if alpha == 255 {
                    source.to_le_bytes()
                } else {
                    let kept = mix(0, u32::from_le_bytes(*pixel), 256 - alpha - (alpha >> 7));
                    source.saturating_add(kept).to_le_bytes()
                };
            }
        }
    }

    pub fn blend(&mut self, x: i32, y: i32, [r, g, b]: [u8; 3], alpha: f32) {
        let [left, top, right, bottom] = self.clip;
        if x < left || y < top || x >= right || y >= bottom || alpha <= 0.0 {
            return;
        }
        let index = (y as usize * self.pixmap.width() as usize + x as usize) * 4;
        let pixel = &mut self.pixmap.data_mut()[index..index + 4];
        for (channel, source) in pixel.iter_mut().zip([b, g, r, 255]) {
            *channel =
                (f32::from(source) * alpha + f32::from(*channel) * (1.0 - alpha)).round() as u8;
        }
    }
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
    fn panels_respect_the_clip() {
        let (mut pixels, mut touched) = (vec![0; 32 * 32 * 4], Vec::new());
        let mut canvas = Canvas::new(&mut pixels, 32, 32, &mut touched).unwrap();
        canvas.clip([0.0, 0.0, 32.0, 10.0]);
        canvas.panel([4.0, 4.0, 20.0, 20.0], 5.0, [10, 20, 30, 255], 1.0);
        assert_eq!(pixels[(9 * 32 + 14) * 4..][..4], [30, 20, 10, 255]);
        assert!(pixels[10 * 32 * 4..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn poured_images_match_the_window_and_are_erased_later() {
        let window = crate::genie::centered((64.0, 64.0), (32.0, 20.0));
        let mouth = [28.0, 0.0, 8.0, 4.0];
        let image = Image {
            pixels: (0..640)
                .map(|index| [(index % 251) as u8, 7, 9, 255])
                .collect(),
            width: 32,
            height: 20,
        };
        let (mut pixels, mut touched) = (vec![0; 64 * 64 * 4], Vec::new());
        let mut canvas = Canvas::new(&mut pixels, 64, 64, &mut touched).unwrap();
        canvas.pour(
            &image.pixels,
            (32, 20),
            &Funnel::at(0.0, window, mouth),
            1.0,
        );
        let at = |x: usize, y: usize| pixels[(y * 64 + x) * 4..][..4].to_vec();
        assert_eq!(at(16, 22), image.pixels[0]);
        assert_eq!(at(47, 41), image.pixels[639]);
        assert_eq!(at(15, 22), [0; 4]);
        for step in 1..=20 {
            let mut canvas = Canvas::new(&mut pixels, 64, 64, &mut touched).unwrap();
            canvas.pour(
                &image.pixels,
                (32, 20),
                &Funnel::at(step as f32 / 20.0, window, mouth),
                0.5,
            );
        }
        Canvas::new(&mut pixels, 64, 64, &mut touched).unwrap();
        assert!(pixels.iter().all(|&byte| byte == 0));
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
