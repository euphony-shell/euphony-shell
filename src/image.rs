pub struct Layout {
    pub swapped: bool,
    pub opaque: bool,
}

impl Layout {
    pub fn normalize(&self, pixels: &mut [[u8; 4]]) {
        if !self.swapped && !self.opaque {
            return;
        }
        for pixel in pixels {
            if self.swapped {
                pixel.swap(0, 2);
            }
            if self.opaque {
                pixel[3] = 255;
            }
        }
    }
}

pub struct Image {
    pub pixels: Vec<[u8; 4]>,
    pub width: usize,
    pub height: usize,
}

impl Image {
    pub fn shrink(
        source: &[u8],
        size: (u32, u32),
        layout: &Layout,
        limit: (f32, f32),
    ) -> Option<Self> {
        let (from_width, from_height) = (size.0 as usize, size.1 as usize);
        let (rows, _) = source.as_chunks::<4>();
        if from_width == 0 || from_height == 0 || rows.len() < from_width * from_height {
            return None;
        }
        let scale = (limit.0 / size.0 as f32)
            .min(limit.1 / size.1 as f32)
            .min(1.0);
        let fit = |length: usize| ((length as f32 * scale).round() as usize).clamp(1, length);
        let (width, height) = (fit(from_width), fit(from_height));

        let mut pixels = Vec::with_capacity(width * height);
        let mut sums = vec![[0_u32; 4]; width];
        for y in 0..height {
            let (top, bottom) = (y * from_height / height, (y + 1) * from_height / height);
            sums.fill([0; 4]);
            for row in rows[top * from_width..bottom * from_width].chunks_exact(from_width) {
                for (x, sum) in sums.iter_mut().enumerate() {
                    let (left, right) = (x * from_width / width, (x + 1) * from_width / width);
                    for pixel in &row[left..right] {
                        for (total, channel) in sum.iter_mut().zip(pixel) {
                            *total += u32::from(*channel);
                        }
                    }
                }
            }
            pixels.extend(sums.iter().enumerate().map(|(x, sum)| {
                let columns = (x + 1) * from_width / width - x * from_width / width;
                let count = (columns * (bottom - top)) as u32;
                let [mut b, g, mut r, a] = sum.map(|total| ((total + count / 2) / count) as u8);
                if layout.swapped {
                    std::mem::swap(&mut b, &mut r);
                }
                [b, g, r, if layout.opaque { 255 } else { a }]
            }));
        }
        Some(Self {
            pixels,
            width,
            height,
        })
    }

    pub fn columns(&self, count: usize, offset: f32, step: f32) -> Vec<Between> {
        (0..count)
            .map(|index| Between::new(index as f32 * step + offset, self.width))
            .collect()
    }

    pub fn row(&self, position: f32) -> (Between, &[[u8; 4]], &[[u8; 4]]) {
        let between = Between::new(position, self.height);
        let line = |row: usize| &self.pixels[row * self.width..(row + 1) * self.width];
        (between, line(between.first), line(between.second))
    }
}

#[derive(Clone, Copy)]
pub struct Between {
    pub first: usize,
    pub second: usize,
    pub weight: u32,
}

impl Between {
    fn new(position: f32, length: usize) -> Self {
        let position = position.clamp(0.0, (length - 1) as f32);
        let first = position as usize;
        Self {
            first,
            second: (first + 1).min(length - 1),
            weight: ((position - first as f32) * 256.0) as u32,
        }
    }
}

const PAIR: u32 = 0x00ff_00ff;

pub fn mix(from: u32, to: u32, weight: u32) -> u32 {
    let keep = 256 - weight;
    let low = (((from & PAIR) * keep + (to & PAIR) * weight) >> 8) & PAIR;
    let high = ((from >> 8 & PAIR) * keep + (to >> 8 & PAIR) * weight) & !PAIR;
    low | high
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PREVIEW_LIMIT;

    const PLAIN: Layout = Layout {
        swapped: false,
        opaque: false,
    };

    #[test]
    fn shrinking_keeps_the_aspect_ratio_and_color() {
        let source = [10, 20, 30, 255].repeat(1920 * 1080);
        let image = Image::shrink(&source, (1920, 1080), &PLAIN, PREVIEW_LIMIT).unwrap();
        assert!(image.width as f32 <= PREVIEW_LIMIT.0 && image.height as f32 <= PREVIEW_LIMIT.1);
        assert!((image.width as f32 / image.height as f32 - 16.0 / 9.0).abs() < 0.02);
        assert_eq!(image.pixels.len(), image.width * image.height);
        assert!(image.pixels.iter().all(|pixel| *pixel == [10, 20, 30, 255]));
    }

    #[test]
    fn small_windows_are_not_enlarged() {
        let image = Image::shrink(&[1; 12 * 5 * 4], (12, 5), &PLAIN, PREVIEW_LIMIT).unwrap();
        assert_eq!((image.width, image.height), (12, 5));
    }

    #[test]
    fn layouts_are_converted() {
        let layout = Layout {
            swapped: true,
            opaque: true,
        };
        let image = Image::shrink(&[1, 2, 3, 0], (1, 1), &layout, PREVIEW_LIMIT).unwrap();
        assert_eq!(image.pixels, [[3, 2, 1, 255]]);
        let mut pixels = [[1, 2, 3, 0]];
        layout.normalize(&mut pixels);
        assert_eq!(pixels, [[3, 2, 1, 255]]);
    }

    #[test]
    fn mixing_moves_between_both_colors() {
        let (from, to) = (0x00ff_1020, 0xff00_3040);
        assert_eq!(mix(from, to, 0), from);
        assert_eq!(mix(from, to, 256), to);
        assert_eq!(mix(from, to, 128), 0x7f7f_2030);
    }

    #[test]
    fn incomplete_sources_are_rejected() {
        assert!(Image::shrink(&[0; 4], (2, 2), &PLAIN, PREVIEW_LIMIT).is_none());
        assert!(Image::shrink(&[], (0, 0), &PLAIN, PREVIEW_LIMIT).is_none());
    }
}
