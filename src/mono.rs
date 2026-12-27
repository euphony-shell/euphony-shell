use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    rc::Rc,
};

use cosmic_text::{
    Attrs, Buffer, Family as Named, FontSystem, Metrics, Shaping, Style, SwashCache, SwashContent,
    Weight, fontdb,
};

use crate::{
    config::{MONO_FONTS, SPARE_FONTS, SpareFont},
    image::Image,
    text::holds,
};

const MOST: usize = 4096;
const LINE: f32 = 1.3;
const FIXED: [(bool, u16); 4] = [(false, 400), (false, 700), (true, 400), (true, 700)];
const PLAIN: [(bool, u16); 2] = [(false, 500), (false, 600)];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Face {
    pub bold: bool,
    pub italic: bool,
    pub wide: bool,
}

pub enum Ink {
    Mask(Vec<u8>),
    Colors(Image),
}

pub struct Stamp {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub ink: Ink,
}

pub struct Mono {
    fonts: FontSystem,
    glyphs: SwashCache,
    family: String,
    spares: Vec<&'static SpareFont>,
    known: HashMap<(Rc<str>, Face), Rc<[Stamp]>>,
    size: f32,
    pub cell: (i32, i32),
    pub base: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Family {
    pub name: String,
    pub files: Vec<PathBuf>,
}

fn load(files: impl IntoIterator<Item = PathBuf>) -> fontdb::Database {
    let mut db = fontdb::Database::new();
    for file in files {
        let _ = db.load_font_file(file);
    }
    db
}

fn name_of(db: &fontdb::Database) -> Option<String> {
    let fixed = db.faces().find(|face| face.monospaced);
    Some(fixed.or(db.faces().next())?.families.first()?.0.clone())
}

fn usual() -> Option<(fontdb::Database, String)> {
    let home = std::env::home_dir().unwrap_or_default();
    let ready = MONO_FONTS
        .iter()
        .map(|fonts| load(fonts.iter().map(|font| home.join(font))))
        .find(|db| !db.is_empty());
    let db = ready.unwrap_or_else(|| {
        let mut all = fontdb::Database::new();
        all.load_system_fonts();
        all
    });
    let name = name_of(&db)?;
    Some((db, name))
}

pub fn open(family: &Family) -> Option<(fontdb::Database, String)> {
    let db = load(family.files.iter().cloned());
    let has = |face: &fontdb::FaceInfo| face.families.iter().any(|(name, _)| *name == family.name);
    let known = db.faces().any(has);
    known.then(|| (db, family.name.clone()))
}

pub fn usual_name() -> Option<String> {
    usual().map(|(_, name)| name)
}

fn files_of(faces: &[&fontdb::FaceInfo], wanted: &[(bool, u16)]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for &(slanted, weight) in wanted {
        let alike = faces
            .iter()
            .filter(|face| (face.style != fontdb::Style::Normal) == slanted);
        let best = alike.min_by_key(|face| {
            let wide = face.stretch.to_number().abs_diff(5);
            (wide, face.weight.0.abs_diff(weight))
        });
        if let Some(fontdb::Source::File(file)) = best.map(|face| &face.source)
            && !files.contains(file)
        {
            files.push(file.clone());
        }
    }
    files
}

pub fn families() -> Vec<Family> {
    installed(|face| face.monospaced, &FIXED)
}

pub fn all_families() -> Vec<Family> {
    installed(|_| true, &PLAIN)
}

fn installed(fits: impl Fn(&fontdb::FaceInfo) -> bool, wanted: &[(bool, u16)]) -> Vec<Family> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let mut groups: BTreeMap<String, Vec<&fontdb::FaceInfo>> = BTreeMap::new();
    for face in db.faces().filter(|face| fits(face)) {
        if let Some((name, _)) = face.families.first() {
            groups.entry(name.clone()).or_default().push(face);
        }
    }
    let found: Vec<Family> = groups
        .into_iter()
        .map(|(name, faces)| Family {
            name,
            files: files_of(&faces, wanted),
        })
        .collect();
    let mut found: Vec<Family> = found.into_iter().filter(writes_words).collect();
    found.sort_by_key(|family| family.name.to_lowercase());
    found
}

fn writes_words(family: &Family) -> bool {
    let Some((db, _)) = open(family) else {
        return false;
    };
    let Some((id, weight)) = db.faces().next().map(|face| (face.id, face.weight)) else {
        return false;
    };
    let mut fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
    fonts.get_font(id, weight).is_some_and(|font| {
        let letters = font.as_swash().charmap();
        "aZ0~é’".chars().all(|letter| letters.map(letter) != 0)
    })
}

impl Mono {
    pub fn new(size: f32) -> Option<Self> {
        Self::open(None, size)
    }

    pub fn open(wanted: Option<&Family>, size: f32) -> Option<Self> {
        let (db, family) = wanted.and_then(open).or_else(usual)?;
        let mut mono = Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            glyphs: SwashCache::new(),
            family,
            spares: SPARE_FONTS.iter().collect(),
            known: HashMap::new(),
            size,
            cell: (1, 1),
            base: 1,
        };
        mono.resize(size);
        Some(mono)
    }

    pub fn name(&self) -> &str {
        &self.family
    }

    pub fn size(&self) -> f32 {
        self.size
    }

    pub fn resize(&mut self, size: f32) {
        self.size = size;
        self.known.clear();
        let face = Face {
            bold: false,
            italic: false,
            wide: false,
        };
        let buffer = self.shape("0", face, size);
        let run = buffer.layout_runs().next();
        let (across, base) = run.map_or((size * 0.6, size), |run| (run.line_w, run.line_y));
        let height = (size * LINE).round();
        self.cell = ((across.round() as i32).max(1), (height as i32).max(1));
        self.base = (base + (height - size) / 2.0).round() as i32;
    }

    fn shape(&mut self, words: &str, face: Face, size: f32) -> Buffer {
        loop {
            let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, size));
            let weight = if face.bold {
                Weight::BOLD
            } else {
                Weight::NORMAL
            };
            let slant = if face.italic {
                Style::Italic
            } else {
                Style::Normal
            };
            let attrs = Attrs::new()
                .family(Named::Name(&self.family))
                .weight(weight)
                .style(slant);
            buffer.set_size(None, None);
            buffer.set_text(words, &attrs, Shaping::Advanced, None);
            buffer.shape_until_scroll(&mut self.fonts, false);
            let mut glyphs = buffer.layout_runs().flat_map(|run| run.glyphs);
            let missing = glyphs.any(|glyph| glyph.glyph_id == 0);
            let fits = |spare: &&SpareFont| words.chars().any(|letter| holds(spare, letter));
            let spare = self.spares.iter().position(fits);
            let Some(spare) = spare.filter(|_| missing) else {
                return buffer;
            };
            let (file, _) = self.spares.remove(spare);
            let _ = self.fonts.db_mut().load_font_file(file);
        }
    }

    pub fn stamps(&mut self, words: &str, face: Face) -> Rc<[Stamp]> {
        let key = (Rc::from(words), face);
        if let Some(known) = self.known.get(&key) {
            return known.clone();
        }
        if self.known.len() >= MOST {
            self.known.clear();
        }
        let made: Rc<[Stamp]> = self.make(words, face).into();
        self.known.insert(key, made.clone());
        made
    }

    fn make(&mut self, words: &str, face: Face) -> Vec<Stamp> {
        let room = (self.cell.0 * if face.wide { 2 } else { 1 }) as f32;
        let mut size = self.size;
        let mut buffer = self.shape(words, face, size);
        let across = |buffer: &Buffer| buffer.layout_runs().next().map_or(0.0, |run| run.line_w);
        let mut taken = across(&buffer);
        if taken > room + 1.0 {
            size *= room / taken;
            buffer = self.shape(words, face, size);
            taken = across(&buffer);
        }
        let aside = ((room - taken) / 2.0).max(0.0);
        let mut stamps = Vec::new();
        for run in buffer.layout_runs().take(1) {
            for glyph in run.glyphs {
                let placed = glyph.physical((aside, 0.0), 1.0);
                let key = placed.cache_key;
                let Some(image) = self.glyphs.get_image_uncached(&mut self.fonts, key) else {
                    continue;
                };
                let place = image.placement;
                let (width, height) = (place.width as i32, place.height as i32);
                if width == 0 || height == 0 {
                    continue;
                }
                let ink = match image.content {
                    SwashContent::Mask => Ink::Mask(image.data),
                    _ => Ink::Colors(Image {
                        pixels: image.data.as_chunks::<4>().0.iter().map(paint).collect(),
                        width: width as usize,
                        height: height as usize,
                    }),
                };
                stamps.push(Stamp {
                    left: placed.x + place.left,
                    top: self.base + placed.y - place.top,
                    width,
                    height,
                    ink,
                });
            }
        }
        stamps
    }
}

fn paint([r, g, b, a]: &[u8; 4]) -> [u8; 4] {
    let ready = |channel: &u8| (u32::from(*channel) * u32::from(*a) / 255) as u8;
    [ready(b), ready(g), ready(r), *a]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Face = Face {
        bold: false,
        italic: false,
        wide: false,
    };

    #[test]
    fn letters_fit_their_cell() {
        let mut mono = Mono::new(13.0).unwrap();
        let (across, down) = mono.cell;
        assert!((7..=9).contains(&across) && (15..=19).contains(&down));
        for letter in ["M", "g", "|", "é", "\u{f07b}"] {
            for stamp in mono.stamps(letter, PLAIN).iter() {
                assert!(stamp.top >= -1 && stamp.top + stamp.height <= down + 1);
                assert!(stamp.left >= -2 && stamp.left + stamp.width <= across + 2);
            }
            assert!(!mono.stamps(letter, PLAIN).is_empty(), "{letter}");
        }
        assert!(mono.stamps(" ", PLAIN).is_empty());
    }

    #[test]
    fn fonts_made_of_signs_are_not_offered() {
        let names: Vec<String> = all_families().into_iter().map(|found| found.name).collect();
        assert!(!names.is_empty());
        for signs in ["D050000L", "Standard Symbols PS"] {
            assert!(!names.iter().any(|name| name == signs), "{signs}");
        }
    }

    #[test]
    fn every_found_family_opens_and_a_lost_one_does_no_harm() {
        let found = families();
        assert!(!found.is_empty());
        for family in &found {
            assert!((1..=4).contains(&family.files.len()), "{family:?}");
            let mut mono = Mono::open(Some(family), 13.0).unwrap();
            assert_eq!(mono.name(), family.name);
            assert!(!mono.stamps("a", PLAIN).is_empty(), "{family:?}");
        }
        let lost = Family {
            name: "Gone".into(),
            files: vec!["/nowhere/gone.ttf".into()],
        };
        let mono = Mono::open(Some(&lost), 13.0).unwrap();
        assert_eq!(Some(mono.name().to_owned()), usual_name());
    }

    #[test]
    fn wide_letters_and_emoji_bring_their_font() {
        let mut mono = Mono::new(13.0).unwrap();
        let wide = Face {
            wide: true,
            ..PLAIN
        };
        let begun = mono.fonts.db().len();
        for letter in ["日", "한", "🎉", "👩\u{200d}🚀"] {
            let stamps = mono.stamps(letter, wide);
            assert!(!stamps.is_empty(), "{letter}");
            let right = stamps.iter().map(|stamp| stamp.left + stamp.width).max();
            assert!(right.unwrap() <= mono.cell.0 * 2 + 2, "{letter}");
        }
        assert!(mono.fonts.db().len() > begun);
        assert!(matches!(mono.stamps("🎉", wide)[0].ink, Ink::Colors(_)));
    }
}
