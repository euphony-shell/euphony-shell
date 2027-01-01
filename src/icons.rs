use std::{
    ffi::c_int,
    fs::OpenOptions,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{Group, ImageHrefResolver, Node, Options, Resolvers, Tree},
};

use crate::{
    apps::{App, data_folders},
    config::{
        ICON_CONTRAST, ICON_FILE_BYTES, ICON_PIXELS, ICON_SETS, ICON_SOURCE_SIDE, NO_ICON,
        OWN_ICONS,
    },
    image::{Image, Layout},
    pngs,
    theme::{Rgb, code, readable, theme},
};

const NEVER_WAIT: c_int = 0o4000;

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
    if name.starts_with('/') {
        return read(Path::new(name));
    }
    load_from(&data_folders(), name)
}

fn load_from(shared: &[PathBuf], name: &str) -> Option<Image> {
    let from = |places: &[&str]| read(&find(shared, places, name)?);
    from(&ICON_SETS).or_else(|| from(&FOLDERS))
}

pub fn of_app(app: &App) -> Option<Image> {
    let folders = data_folders();
    let drawn = |name: &str| read(&find(&folders, &ICON_SETS, name)?);
    let spoken = app.name.to_lowercase().replace(' ', "-");
    [&app.icon, &app.id, &spoken]
        .into_iter()
        .find_map(|name| drawn(name))
        .or_else(|| load(&app.icon))
        .or_else(|| drawn(NO_ICON))
}

fn read(path: &Path) -> Option<Image> {
    let kind = path.extension()?.to_str()?;
    if kind != "svg" && kind != "png" {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(NEVER_WAIT)
        .open(path)
        .ok()?;
    let facts = file.metadata().ok()?;
    if !facts.is_file() || facts.len() > ICON_FILE_BYTES {
        return None;
    }
    if kind == "png" {
        let source = pngs::read(file)?;
        let (width, height) = (source.info().width, source.info().height);
        let fits = width <= ICON_SOURCE_SIDE && height <= ICON_SOURCE_SIDE;
        return fits
            .then(|| pngs::shrink(source, (ICON_PIXELS as f32, ICON_PIXELS as f32)))
            .flatten();
    }
    let mut source = Vec::new();
    file.take(ICON_FILE_BYTES).read_to_end(&mut source).ok()?;
    if is_own(path) {
        draw(dyed(std::str::from_utf8(&source).ok()?, tint()).as_bytes())
    } else {
        draw(&source)
    }
}

fn is_own(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| name.starts_with(OWN_ICONS))
}

fn tint() -> Rgb {
    let theme = theme();
    let [accent, ground] = [theme.accent, theme.space].map(|[r, g, b, _]| [r, g, b]);
    readable(accent, ground, ICON_CONTRAST)
}

fn dyed(source: &str, color: Rgb) -> String {
    source.replace("currentColor", &code(color))
}

fn find(shared: &[PathBuf], places: &[&str], name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains('/') {
        return None;
    }
    places
        .iter()
        .flat_map(|folder| shared.iter().map(move |data| data.join(folder)))
        .flat_map(|folder| ["svg", "png"].map(|kind| folder.join(format!("{name}.{kind}"))))
        .find(|path| path.is_file())
}

fn content(group: &Group) -> (usize, usize) {
    let parts = group.children().iter().map(|node| match node {
        Node::Group(group) => content(group),
        Node::Image(_) => (0, 1),
        _ => (1, 0),
    });
    parts.fold((0, 0), |one, other| (one.0 + other.0, one.1 + other.1))
}

fn inside_only() -> Resolvers<'static> {
    Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _, _| None),
        },
    }
}

fn draw(source: &[u8]) -> Option<Image> {
    let tree = Tree::from_data(source, &Options::default(), &inside_only()).ok()?;
    let (shapes, pictures) = content(tree.root());
    if shapes <= usize::from(pictures > 0) {
        return None;
    }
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

pub fn sketch(source: &[u8], scale: f32) -> Option<Image> {
    let tree = Tree::from_data(source, &Options::default(), &inside_only()).ok()?;
    let fit = |length: f32| (length * scale).round().max(1.0) as u32;
    let size = (fit(tree.size().width()), fit(tree.size().height()));
    let mut picture = Pixmap::new(size.0, size.1)?;
    let place = Transform::from_scale(scale, scale);
    resvg::render(&tree, place, &mut picture.as_mut());
    let layout = Layout {
        swapped: true,
        opaque: false,
    };
    Image::shrink(
        picture.data(),
        size,
        &layout,
        (size.0 as f32, size.1 as f32),
    )
}

#[cfg(test)]
mod tests {
    use std::{fs, fs::File, process::Command};

    use super::*;
    use crate::image::Image;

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
    fn own_marks_wear_the_theme_and_have_no_ground() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("wm/apps");
        for name in ["canvas", "core", "index", "symmetry"] {
            let path = folder.join(format!("euphony-{name}.svg"));
            assert!(is_own(&path));
            let source = fs::read_to_string(&path).unwrap();
            let icon = draw(dyed(&source, [10, 200, 90]).as_bytes()).unwrap();
            assert!(icon.pixels.contains(&[90, 200, 10, 255]), "{name}");
            assert_eq!(icon.pixels[0], [0; 4], "{name}");
            let clear = icon.pixels.iter().filter(|pixel| pixel[3] == 0).count();
            assert!(clear * 2 > icon.pixels.len(), "{name}");
        }
        assert!(!is_own(Path::new("/icons/firefox.svg")));
    }

    #[test]
    fn a_frame_around_a_picture_that_cannot_be_drawn_is_no_icon() {
        let icon = |shapes: usize| {
            let shape = r#"<rect width="4" height="4"/>"#.repeat(shapes);
            let picture = r#"<g><image width="8" height="8" href="data:image/png;base64,iVBOR
                w0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJ
                RU5ErkJggg=="/></g>"#;
            let start = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">"#;
            draw(format!("{start}{shape}{picture}</svg>").as_bytes())
        };
        assert!(icon(0).is_none());
        assert!(icon(1).is_none());
        assert!(icon(2).is_some());
    }

    #[test]
    fn an_icon_of_a_set_that_cannot_be_drawn_gives_way_to_the_original() {
        let data = std::env::temp_dir().join(format!("euphony-spare-{}", std::process::id()));
        let original = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
            <rect width="8" height="8"/></svg>"#;
        for (folder, drawing) in [(ICON_SETS[1], "broken"), (FOLDERS[0], original)] {
            fs::create_dir_all(data.join(folder)).unwrap();
            fs::write(data.join(folder).join("farm.svg"), drawing).unwrap();
        }
        assert!(load_from(std::slice::from_ref(&data), "farm").is_some());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_set_comes_before_the_icon_of_the_application() {
        let data = std::env::temp_dir().join(format!("euphony-icons-{}", std::process::id()));
        for (folder, name) in [
            (ICON_SETS[1], "player"),
            (ICON_SETS[1], "paint"),
            (ICON_SETS[0], "paint"),
            (FOLDERS[0], "player"),
            (FOLDERS[0], "rare"),
        ] {
            fs::create_dir_all(data.join(folder)).unwrap();
            fs::write(data.join(folder).join(format!("{name}.svg")), "").unwrap();
        }
        let shared = [data.clone()];
        let place = |name: &str| {
            find(&shared, &ICON_SETS, name)
                .or_else(|| find(&shared, &FOLDERS, name))
                .and_then(|path| Some(path.strip_prefix(&data).ok()?.parent()?.to_owned()))
        };
        assert_eq!(place("player"), Some(ICON_SETS[1].into()));
        assert_eq!(place("paint"), Some(ICON_SETS[0].into()));
        assert_eq!(place("rare"), Some(FOLDERS[0].into()));
        assert_eq!(place("../rare"), None);
        assert_eq!(place(""), None);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn icons_are_only_read_from_small_ordinary_files() {
        let folder = std::env::temp_dir().join(format!("euphony-odd-{}", std::process::id()));
        fs::create_dir_all(folder.join("folder.svg")).unwrap();
        let pipe = folder.join("pipe.png");
        let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
        assert!(made.success());
        let large = folder.join("large.svg");
        File::create(&large)
            .unwrap()
            .set_len(ICON_FILE_BYTES + 1)
            .unwrap();
        for odd in [pipe, large, folder.join("folder.svg")] {
            assert!(load(odd.to_str().unwrap()).is_none(), "{odd:?}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_drawing_cannot_bring_in_other_files() {
        let folder = std::env::temp_dir().join(format!("euphony-inside-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let picture = folder.join("picture.png");
        let image = Image {
            pixels: vec![[0, 0, 255, 255]; 4],
            width: 2,
            height: 2,
        };
        pngs::write(File::create(&picture).unwrap(), &image, &[]).unwrap();
        let source = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
            <rect width="4" height="4"/><rect width="2" height="2"/>
            <image width="8" height="8" href="{}"/></svg>"#,
            picture.display()
        );
        let pictures = |resolvers: &Resolvers| {
            let tree = Tree::from_data(source.as_bytes(), &Options::default(), resolvers).unwrap();
            content(tree.root()).1
        };
        assert_eq!(pictures(&Resolvers::default()), 1);
        assert_eq!(pictures(&inside_only()), 0);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn broken_and_missing_icons_are_skipped() {
        assert!(draw(b"not a drawing").is_none());
        assert!(load("").is_none());
        assert!(load("euphony-no-such-icon").is_none());
        assert!(load("/no/such/icon.png").is_none());
    }
}
