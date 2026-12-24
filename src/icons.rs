use std::{
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
};

use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Options, Resolvers, Tree},
};

use crate::{
    apps::data_folders,
    config::ICON_PIXELS,
    image::{Image, Layout},
};

const FOLDERS: [&str; 9] = [
    "icons/hicolor/scalable/apps",
    "icons/hicolor/128x128/apps",
    "icons/hicolor/256x256/apps",
    "icons/hicolor/96x96/apps",
    "icons/hicolor/512x512/apps",
    "icons/hicolor/64x64/apps",
    "icons/hicolor/48x48/apps",
    "icons/hicolor/32x32/apps",
    "pixmaps",
];

pub fn load(name: &str) -> Option<Image> {
    let path = locate(name)?;
    match path.extension()?.to_str()? {
        "svg" => draw(&fs::read(path).ok()?),
        "png" => decode(&path),
        _ => None,
    }
}

fn locate(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.starts_with('/') {
        return Some(PathBuf::from(name)).filter(|path| path.is_file());
    }
    let shared = data_folders();
    FOLDERS
        .iter()
        .flat_map(|folder| shared.iter().map(move |data| data.join(folder)))
        .flat_map(|folder| ["svg", "png"].map(|kind| folder.join(format!("{name}.{kind}"))))
        .find(|path| path.is_file())
}

fn draw(source: &[u8]) -> Option<Image> {
    let tree = Tree::from_data(source, &Options::default(), &Resolvers::default()).ok()?;
    let side = ICON_PIXELS as f32;
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = side / width.max(height);
    let place = Transform::from_scale(scale, scale)
        .post_translate((side - width * scale) / 2.0, (side - height * scale) / 2.0);
    let mut picture = Pixmap::new(ICON_PIXELS, ICON_PIXELS)?;
    resvg::render(&tree, place, &mut picture.as_mut());
    let layout = Layout {
        swapped: true,
        opaque: false,
    };
    let limit = (side, side);
    Image::shrink(picture.data(), (ICON_PIXELS, ICON_PIXELS), &layout, limit)
}

fn decode(path: &Path) -> Option<Image> {
    let mut decoder = png::Decoder::new(BufReader::new(File::open(path).ok()?));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    data.truncate(info.buffer_size());
    let pixels: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(premultiply)
            .collect(),
        png::ColorType::GrayscaleAlpha => data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|[gray, alpha]| premultiply(&[*gray, *gray, *gray, *alpha]))
            .collect(),
        _ => return None,
    };
    let layout = Layout {
        swapped: true,
        opaque: false,
    };
    let side = ICON_PIXELS as f32;
    Image::shrink(&pixels, (info.width, info.height), &layout, (side, side))
}

pub fn premultiply(&[r, g, b, a]: &[u8; 4]) -> [u8; 4] {
    let shade = |channel: u8| ((u16::from(channel) * u16::from(a) + 127) / 255) as u8;
    [shade(r), shade(g), shade(b), a]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_fills_the_icon_and_keeps_its_colors() {
        let source = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20">
            <rect width="10" height="20" fill="#ff0000"/></svg>"##;
        let icon = draw(source).unwrap();
        let side = ICON_PIXELS as usize;
        assert_eq!((icon.width, icon.height), (side, side));
        assert_eq!(icon.pixels[side * side / 2 + side / 2], [0, 0, 255, 255]);
        assert_eq!(icon.pixels[0], [0; 4]);
    }

    #[test]
    fn broken_and_missing_icons_are_skipped() {
        assert!(draw(b"not a drawing").is_none());
        assert!(load("").is_none());
        assert!(load("euphony-no-such-icon").is_none());
        assert!(load("/no/such/icon.png").is_none());
    }
}
