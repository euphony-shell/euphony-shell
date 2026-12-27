use crate::image::Image;

const PASSES: usize = 3;

fn smear(line: &mut [[u8; 4]], spare: &mut Vec<[u8; 4]>, reach: usize) {
    spare.clear();
    spare.extend_from_slice(line);
    let last = line.len() - 1;
    let count = (reach * 2 + 1) as u32;
    let mut sums = [0_u32; 4];
    let at = |index: isize| spare[index.clamp(0, last as isize) as usize];
    let reach = reach as isize;
    for index in -reach..=reach {
        for (sum, part) in sums.iter_mut().zip(at(index)) {
            *sum += u32::from(part);
        }
    }
    for (index, pixel) in line.iter_mut().enumerate() {
        *pixel = sums.map(|sum| ((sum + count / 2) / count) as u8);
        let (enters, leaves) = (at(index as isize + reach + 1), at(index as isize - reach));
        for (sum, (enters, leaves)) in sums.iter_mut().zip(enters.into_iter().zip(leaves)) {
            *sum = *sum + u32::from(enters) - u32::from(leaves);
        }
    }
}

pub fn blur(image: &mut Image, reach: usize) {
    let (width, height) = (image.width, image.height);
    if width == 0 || height == 0 || reach == 0 {
        return;
    }
    let mut spare = Vec::with_capacity(width.max(height));
    let mut column = Vec::with_capacity(height);
    for _ in 0..PASSES {
        for line in image.pixels.chunks_exact_mut(width) {
            smear(line, &mut spare, reach);
        }
        for x in 0..width {
            column.clear();
            column.extend((0..height).map(|y| image.pixels[y * width + x]));
            smear(&mut column, &mut spare, reach);
            for (y, pixel) in column.iter().enumerate() {
                image.pixels[y * width + x] = *pixel;
            }
        }
    }
}

pub fn cover(
    pixels: &[[u8; 4]],
    (width, height): (usize, usize),
    (across, down): (usize, usize),
) -> Option<Image> {
    if pixels.len() < width * height || width * height * across * down == 0 {
        return None;
    }
    let scale = (across as f32 / width as f32).max(down as f32 / height as f32);
    let (seen, tall) = (across as f32 / scale, down as f32 / scale);
    let corner = ((width as f32 - seen) / 2.0, (height as f32 - tall) / 2.0);
    let edge = |index: usize, start: f32, most: usize| {
        ((start + index as f32 / scale).round() as usize).min(most)
    };
    let span = |index: usize, start: f32, most: usize| {
        let first = edge(index, start, most - 1);
        first..edge(index + 1, start, most).max(first + 1)
    };
    let mut made = Vec::with_capacity(across * down);
    for row in 0..down {
        let rows = span(row, corner.1, height);
        for column in 0..across {
            let columns = span(column, corner.0, width);
            let count = (rows.len() * columns.len()) as u32;
            let mut sums = [0_u32; 3];
            for y in rows.clone() {
                for pixel in &pixels[y * width + columns.start..y * width + columns.end] {
                    for (sum, part) in sums.iter_mut().zip(pixel) {
                        *sum += u32::from(*part);
                    }
                }
            }
            let [b, g, r] = sums.map(|sum| ((sum + count / 2) / count) as u8);
            made.push([b, g, r, 255]);
        }
    }
    Some(Image {
        pixels: made,
        width: across,
        height: down,
    })
}

pub fn crop(image: &Image, [x, y, width, height]: [f32; 4]) -> Option<Image> {
    let edge = |at: f32, most: usize| (at.round().max(0.0) as usize).min(most);
    let (left, top) = (edge(x, image.width), edge(y, image.height));
    let right = edge(x + width, image.width);
    let bottom = edge(y + height, image.height);
    if right <= left || bottom <= top {
        return None;
    }
    let lines = (top..bottom).map(|row| &image.line(row)[left..right]);
    Some(Image {
        pixels: lines.flatten().copied().collect(),
        width: right - left,
        height: bottom - top,
    })
}

pub fn blend(from: &Image, to: &Image, share: f32) -> Image {
    let mix = |(from, to): (&[u8; 4], &[u8; 4])| {
        std::array::from_fn(|part| {
            let (from, to) = (f32::from(from[part]), f32::from(to[part]));
            (from + (to - from) * share).round() as u8
        })
    };
    Image {
        pixels: from.pixels.iter().zip(&to.pixels).map(mix).collect(),
        ..*to
    }
}

pub fn dim(image: &mut Image, light: f32) {
    for pixel in &mut image.pixels {
        for part in &mut pixel[..3] {
            *part = (f32::from(*part) * light).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blur_keeps_the_light_and_spreads_it() {
        let mut image = Image {
            pixels: vec![[0, 0, 0, 255]; 31 * 21],
            width: 31,
            height: 21,
        };
        image.pixels[10 * 31 + 15] = [255, 255, 255, 255];
        blur(&mut image, 1);
        let middle = image.pixels[10 * 31 + 15][0];
        assert!(middle > image.pixels[10 * 31 + 17][0]);
        assert!(image.pixels[10 * 31 + 17][0] > 0);
        assert_eq!(image.pixels[0], [0, 0, 0, 255]);
        let mut plain = Image {
            pixels: vec![[9, 80, 200, 255]; 12],
            width: 4,
            height: 3,
        };
        blur(&mut plain, 5);
        assert!(plain.pixels.iter().all(|pixel| *pixel == [9, 80, 200, 255]));
    }

    #[test]
    fn a_picture_covers_and_is_cut_in_the_middle() {
        let line = [[1, 1, 1, 0], [50, 50, 50, 0], [90, 90, 90, 0], [1, 1, 1, 0]];
        let pixels = [line, line].concat();
        let image = cover(&pixels, (4, 2), (2, 2)).unwrap();
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(image.pixels[0], [50, 50, 50, 255]);
        assert_eq!(image.pixels[3], [90, 90, 90, 255]);
        assert!(cover(&pixels, (4, 2), (400, 300)).is_some());
        assert!(cover(&[], (4, 2), (2, 2)).is_none());
        let part = crop(&image, [1.0, 0.0, 9.0, 1.0]).unwrap();
        assert_eq!((part.width, part.height, part.pixels[0][0]), (1, 1, 90));
        assert!(crop(&image, [5.0, 0.0, 1.0, 1.0]).is_none());
    }
}
