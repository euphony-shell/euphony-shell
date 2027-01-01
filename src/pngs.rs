use std::{
    fs::File,
    io::{BufReader, BufWriter, Write},
    path::Path,
};

use png::{BitDepth, ColorType, Decoder, Encoder, EncodingError, Reader, Transformations};

use crate::image::{Image, Layout, Shrinker};

const MOST_BYTES: usize = 64 << 20;

pub type Source = Reader<BufReader<File>>;

pub fn open(path: &Path) -> Option<Source> {
    read(File::open(path).ok()?)
}

pub fn read(file: File) -> Option<Source> {
    let mut decoder = Decoder::new(BufReader::new(file));
    decoder.set_transformations(Transformations::normalize_to_color8() | Transformations::ALPHA);
    decoder.read_info().ok()
}

pub fn note<'a>(source: &'a Source, name: &str) -> Option<&'a str> {
    let notes = &source.info().uncompressed_latin1_text;
    let note = notes.iter().find(|note| note.keyword == name)?;
    Some(&note.text)
}

pub fn shrink(mut source: Source, limit: (f32, f32)) -> Option<Image> {
    let info = source.info();
    let (size, interlaced) = ((info.width, info.height), info.interlaced);
    let (color, _) = source.output_color_type();
    let layout = Layout {
        swapped: true,
        opaque: false,
    };
    let mut shrinker = Shrinker::new(size, layout, limit)?;
    let mut line = Vec::with_capacity(size.0 as usize);
    let mut add = |data: &[u8]| {
        line.clear();
        match color {
            ColorType::Rgba => line.extend(data.as_chunks::<4>().0.iter().map(premultiply)),
            ColorType::GrayscaleAlpha => {
                let pairs = data.as_chunks::<2>().0.iter();
                line.extend(pairs.map(|[gray, alpha]| premultiply(&[*gray, *gray, *gray, *alpha])));
            }
            _ => return,
        }
        shrinker.add(&line);
    };
    if interlaced {
        let bytes = source.output_buffer_size()?;
        if bytes > MOST_BYTES {
            return None;
        }
        let mut data = vec![0; bytes];
        let frame = source.next_frame(&mut data).ok()?;
        data.chunks_exact(frame.line_size).for_each(&mut add);
    } else {
        while let Some(row) = source.next_row().ok()? {
            add(row.data());
        }
    }
    shrinker.done()
}

pub fn write(file: impl Write, image: &Image, notes: &[(&str, &str)]) -> Result<(), EncodingError> {
    let (width, height) = (image.width as u32, image.height as u32);
    let mut encoder = Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(ColorType::Rgba);
    encoder.set_depth(BitDepth::Eight);
    for (name, note) in notes {
        encoder.add_text_chunk((*name).into(), (*note).into())?;
    }
    let mut writer = encoder.write_header()?;
    let colors: Vec<u8> = image.pixels.iter().flat_map(plain).collect();
    writer.write_image_data(&colors)?;
    writer.finish()
}

pub fn premultiply(&[r, g, b, a]: &[u8; 4]) -> [u8; 4] {
    let shade = |channel: u8| ((u16::from(channel) * u16::from(a) + 127) / 255) as u8;
    [shade(r), shade(g), shade(b), a]
}

fn plain(&[b, g, r, a]: &[u8; 4]) -> [u8; 4] {
    let shade = |channel: u8| {
        let whole = u16::from(a.max(1));
        ((u16::from(channel) * 255 + whole / 2) / whole).min(255) as u8
    };
    [shade(r), shade(g), shade(b), a]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: usize, height: usize) -> Image {
        let pixel = |index: usize| {
            let (x, y) = (index % width, index / width);
            let a = if (x / 3 + y / 5) % 4 == 0 { 0 } else { 255 };
            [x as u8, y as u8, (x + y) as u8, a].map(|channel| channel.min(a))
        };
        Image {
            pixels: (0..width * height).map(pixel).collect(),
            width,
            height,
        }
    }

    #[test]
    fn a_picture_survives_the_file_with_its_notes() {
        let path = std::env::temp_dir().join(format!("euphony-png-{}.png", std::process::id()));
        let image = picture(90, 40);
        let notes = [("Thumb::MTime", "17"), ("Thumb::URI", "file:///a%20b")];
        write(File::create(&path).unwrap(), &image, &notes).unwrap();
        let source = open(&path).unwrap();
        assert_eq!(note(&source, "Thumb::URI"), Some("file:///a%20b"));
        assert_eq!(note(&source, "Thumb::Size"), None);
        let whole = shrink(source, (500.0, 500.0)).unwrap();
        assert_eq!((whole.width, whole.height), (90, 40));
        assert_eq!(whole.pixels, image.pixels);
        let small = shrink(open(&path).unwrap(), (30.0, 30.0)).unwrap();
        assert_eq!((small.width, small.height), (30, 13));
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        let cut = open(&path).and_then(|source| shrink(source, (30.0, 30.0)));
        assert!(cut.is_none());
        std::fs::write(&path, "no picture").unwrap();
        assert!(open(&path).is_none());
        std::fs::remove_file(path).unwrap();
    }
}
