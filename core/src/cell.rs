use std::{collections::HashMap, hash::Hash, rc::Rc};

pub use euphony_ui::letters::{joins, width};

pub const BOLD: u16 = 1;
pub const FAINT: u16 = 1 << 1;
pub const ITALIC: u16 = 1 << 2;
pub const BLINK: u16 = 1 << 3;
pub const REVERSE: u16 = 1 << 4;
pub const HIDDEN: u16 = 1 << 5;
pub const STRUCK: u16 = 1 << 6;
pub const OVERLINE: u16 = 1 << 7;
pub const UNDERLINE: u16 = 7 << 8;
pub const WIDE: u16 = 1 << 11;
pub const SPACER: u16 = 1 << 12;
pub const PLACE: u16 = WIDE | SPACER;

const CLUSTER: u32 = 1 << 31;
const INDEXED: u32 = 1 << 24;
const EXACT: u32 = 2 << 24;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    Default,
    Index(u8),
    Exact([u8; 3]),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Pen {
    pub ink: Color,
    pub ground: Color,
    pub flags: u16,
    pub extra: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Cell {
    pub glyph: u32,
    pub pen: Pen,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Extra {
    pub line: Color,
    pub link: Option<Rc<Link>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Link {
    pub name: String,
    pub address: String,
}

pub struct Pool<T> {
    items: Vec<T>,
    known: HashMap<T, u32>,
    pub sweep_at: usize,
}

impl Color {
    pub fn index(index: u8) -> Self {
        Self(INDEXED | u32::from(index))
    }

    pub fn exact([r, g, b]: [u8; 3]) -> Self {
        Self(EXACT | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
    }

    pub fn tint(self) -> Tint {
        let [_, r, g, b] = self.0.to_be_bytes();
        match self.0 & !0xff_ffff {
            INDEXED => Tint::Index(b),
            EXACT => Tint::Exact([r, g, b]),
            _ => Tint::Default,
        }
    }
}

impl Cell {
    pub fn letter(letter: char, pen: Pen) -> Self {
        Self {
            glyph: u32::from(letter),
            pen,
        }
    }

    pub fn blank(ground: Color) -> Self {
        Self {
            glyph: 0,
            pen: Pen {
                ground,
                ..Pen::default()
            },
        }
    }

    pub fn cluster(self) -> Option<u32> {
        (self.glyph & CLUSTER != 0).then_some(self.glyph & !CLUSTER)
    }

    pub fn is_empty(self) -> bool {
        self.glyph == 0
    }

    pub fn is_bare(self) -> bool {
        let Pen {
            ink,
            ground,
            flags,
            extra,
        } = self.pen;
        self.glyph | ink.0 | ground.0 | u32::from(flags) | u32::from(extra) == 0
    }

    pub fn has(self, flags: u16) -> bool {
        self.pen.flags & flags != 0
    }

    pub fn write(self, clusters: &Pool<Rc<str>>, words: &mut String) {
        match self.cluster() {
            Some(index) => words.push_str(clusters.get(index)),
            None if self.has(SPACER) => {}
            None if self.is_empty() => words.push(' '),
            None => words.extend(char::from_u32(self.glyph)),
        }
    }
}

pub fn trimmed(cells: &[Cell]) -> &[Cell] {
    let mut length = cells.len();
    while let Some(part) = cells[..length].last_chunk::<8>() {
        if !part.iter().fold(true, |bare, cell| bare & cell.is_bare()) {
            break;
        }
        length -= 8;
    }
    let bare = cells[..length]
        .iter()
        .rev()
        .take_while(|cell| cell.is_bare());
    &cells[..length - bare.count()]
}

impl<T: Clone + Eq + Hash + Default> Pool<T> {
    pub fn new(sweep_at: usize) -> Self {
        Self {
            items: vec![T::default()],
            known: HashMap::new(),
            sweep_at,
        }
    }

    pub fn get(&self, index: u32) -> &T {
        self.items.get(index as usize).unwrap_or(&self.items[0])
    }

    pub fn put(&mut self, item: T) -> u32 {
        if item == self.items[0] {
            return 0;
        }
        if let Some(index) = self.known.get(&item) {
            return *index;
        }
        let index = self.items.len() as u32;
        self.items.push(item.clone());
        self.known.insert(item, index);
        index
    }

    pub fn is_full(&self) -> bool {
        self.items.len() >= self.sweep_at
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.len() == 1
    }
}

pub fn cluster(clusters: &mut Pool<Rc<str>>, words: &str) -> u32 {
    let mut letters = words.chars();
    match (letters.next(), letters.next()) {
        (None, _) => 0,
        (Some(letter), None) => u32::from(letter),
        _ => CLUSTER | clusters.put(words.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_stays_small() {
        assert_eq!(size_of::<Cell>(), 16);
    }

    #[test]
    fn colors_survive() {
        assert_eq!(Color::default().tint(), Tint::Default);
        assert_eq!(Color::index(0).tint(), Tint::Index(0));
        assert_eq!(Color::exact([0, 0, 0]).tint(), Tint::Exact([0, 0, 0]));
        assert_eq!(Color::exact([1, 2, 3]).tint(), Tint::Exact([1, 2, 3]));
    }
}
