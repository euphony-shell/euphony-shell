use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy)]
pub struct Layout {
    pub swapped: bool,
    pub opaque: bool,
}

#[derive(Clone)]
pub struct Image {
    pub pixels: Vec<[u8; 4]>,
    pub width: usize,
    pub height: usize,
}

#[derive(Clone)]
pub struct Picture {
    pub id: u64,
    pub image: Image,
}

pub struct Shrinker {
    from: (usize, usize),
    size: (usize, usize),
    layout: Layout,
    columns: Vec<(usize, usize)>,
    sums: Vec<[u32; 4]>,
    added: usize,
    pixels: Vec<[u8; 4]>,
}

impl Picture {
    pub fn new(image: Image) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            image,
        }
    }
}

impl Shrinker {
    pub fn new(size: (u32, u32), layout: Layout, limit: (f32, f32)) -> Option<Self> {
        let from = (size.0 as usize, size.1 as usize);
        if from.0 == 0 || from.1 == 0 {
            return None;
        }
        let scale = (limit.0 / size.0 as f32)
            .min(limit.1 / size.1 as f32)
            .min(1.0);
        let fit = |length: usize| ((length as f32 * scale).round() as usize).clamp(1, length);
        let (width, height) = (fit(from.0), fit(from.1));
        let edge = |x: usize| x * from.0 / width;
        Some(Self {
            from,
            size: (width, height),
            layout,
            columns: (0..width).map(|x| (edge(x), edge(x + 1))).collect(),
            sums: vec![[0; 4]; width],
            added: 0,
            pixels: Vec::with_capacity(width * height),
        })
    }

    pub fn add(&mut self, row: &[[u8; 4]]) {
        let (width, height) = self.size;
        let y = self.pixels.len() / width;
        if y == height || row.len() < self.from.0 {
            return;
        }
        for (sum, (left, right)) in self.sums.iter_mut().zip(&self.columns) {
            for pixel in &row[*left..*right] {
                for (total, channel) in sum.iter_mut().zip(pixel) {
                    *total += u32::from(*channel);
                }
            }
        }
        self.added += 1;
        let (top, bottom) = (y * self.from.1 / height, (y + 1) * self.from.1 / height);
        if self.added < bottom {
            return;
        }
        let layout = self.layout;
        let sums = self.sums.iter().zip(&self.columns);
        self.pixels.extend(sums.map(|(sum, (left, right))| {
            let count = ((right - left) * (bottom - top)) as u32;
            let [mut b, g, mut r, a] = sum.map(|total| ((total + count / 2) / count) as u8);
            if layout.swapped {
                std::mem::swap(&mut b, &mut r);
            }
            [b, g, r, if layout.opaque { 255 } else { a }]
        }));
        self.sums.fill([0; 4]);
    }

    pub fn done(self) -> Option<Image> {
        let (width, height) = self.size;
        (self.pixels.len() == width * height).then_some(Image {
            pixels: self.pixels,
            width,
            height,
        })
    }
}

impl Image {
    pub fn shrink(
        source: &[u8],
        size: (u32, u32),
        layout: &Layout,
        limit: (f32, f32),
    ) -> Option<Self> {
        let mut shrinker = Shrinker::new(size, *layout, limit)?;
        for row in source.as_chunks::<4>().0.chunks_exact(size.0 as usize) {
            shrinker.add(row);
        }
        shrinker.done()
    }

    pub fn columns(&self, count: usize, offset: f32, step: f32) -> Vec<Between> {
        (0..count)
            .map(|index| Between::new(index as f32 * step + offset, self.width))
            .collect()
    }

    pub fn line(&self, row: usize) -> &[[u8; 4]] {
        &self.pixels[row * self.width..(row + 1) * self.width]
    }

    pub fn row(&self, position: f32) -> (Between, &[[u8; 4]], &[[u8; 4]]) {
        let between = Between::new(position, self.height);
        (between, self.line(between.first), self.line(between.second))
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
