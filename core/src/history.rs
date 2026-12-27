use std::{collections::VecDeque, rc::Rc};

use crate::cell::{Cell, Color, Extra, Link, PLACE, Pen, Pool, SPACER, WIDE, cluster, trimmed};

const JOINED: u8 = 0xfe;
const NOTHING: u8 = 0;
const MOST_BYTES: usize = 24 << 20;
pub const LONGEST: usize = 16 << 10;

pub struct Pools {
    pub clusters: Pool<Rc<str>>,
    pub extras: Pool<Extra>,
}

#[derive(Default)]
struct Packed {
    bytes: Box<[u8]>,
    cells: u32,
    rows: u32,
    prompt: bool,
    wide: bool,
}

#[derive(Default)]
struct Draft {
    cells: Vec<Cell>,
    prompt: bool,
    rows: usize,
}

pub struct History {
    lines: VecDeque<Packed>,
    draft: Option<Draft>,
    draft_bytes: Vec<u8>,
    first: u64,
    rows: usize,
    bytes: usize,
    columns: usize,
    most: usize,
}

impl Pools {
    pub fn new() -> Self {
        Self {
            clusters: Pool::new(4096),
            extras: Pool::new(4096),
        }
    }
}

impl Default for Pools {
    fn default() -> Self {
        Self::new()
    }
}

fn put_number(bytes: &mut Vec<u8>, mut number: u32) {
    while number > 0x7f {
        bytes.push(number as u8 | 0x80);
        number >>= 7;
    }
    bytes.push(number as u8);
}

fn take_number(bytes: &mut &[u8]) -> u32 {
    let (mut number, mut shift) = (0, 0);
    while let Some((byte, rest)) = bytes.split_first() {
        *bytes = rest;
        number |= u32::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 || shift > 28 {
            break;
        }
    }
    number
}

fn put_words(bytes: &mut Vec<u8>, words: &str) {
    put_number(bytes, words.len() as u32);
    bytes.extend_from_slice(words.as_bytes());
}

fn take_words<'a>(bytes: &mut &'a [u8]) -> &'a str {
    let length = take_number(bytes) as usize;
    let (words, rest) = bytes.split_at(length.min(bytes.len()));
    *bytes = rest;
    std::str::from_utf8(words).unwrap_or_default()
}

fn pack(cells: &[Cell], pools: &Pools, bytes: &mut Vec<u8>) -> bool {
    bytes.clear();
    let mut wide = false;
    let mut rest = cells;
    while let Some(first) = rest.first() {
        let look = |cell: &Cell| Pen {
            flags: cell.pen.flags & !SPACER,
            ..cell.pen
        };
        let pen = look(first);
        let same = |cell: &Cell| cell.pen == pen || cell.has(SPACER) || look(cell) == pen;
        let length = rest.iter().position(|cell| !same(cell));
        let (run, after) = rest.split_at(length.unwrap_or(rest.len()));
        rest = after;
        let spacers = run.iter().filter(|cell| cell.has(SPACER)).count();
        wide |= pen.flags & WIDE != 0;
        let count = run.len() - spacers;
        let plain = pen == Pen::default();
        put_number(bytes, (count as u32) << 1 | u32::from(!plain));
        if !plain {
            put_number(bytes, pen.ink.0);
            put_number(bytes, pen.ground.0);
            let linked = u32::from(pen.extra != 0);
            put_number(bytes, u32::from(pen.flags) << 1 | linked);
            if pen.extra != 0 {
                let extra = pools.extras.get(u32::from(pen.extra));
                put_number(bytes, extra.line.0);
                let link = extra.link.as_deref();
                put_words(bytes, link.map_or("", |link| &link.address));
                put_words(bytes, link.map_or("", |link| &link.name));
            }
        }
        if spacers == 0
            && run
                .iter()
                .fold(true, |ascii, cell| ascii & (cell.glyph < 0x80))
        {
            bytes.extend(run.iter().map(|cell| cell.glyph as u8));
            continue;
        }
        for cell in run.iter().filter(|cell| !cell.has(SPACER)) {
            if let Some(index) = cell.cluster() {
                bytes.push(JOINED);
                put_words(bytes, pools.clusters.get(index));
            } else {
                let letter = char::from_u32(cell.glyph).unwrap_or(' ');
                bytes.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
    }
    wide
}

fn unpack(bytes: &[u8], pools: &mut Pools, cells: &mut Vec<Cell>) {
    let mut bytes = bytes;
    while !bytes.is_empty() {
        let head = take_number(&mut bytes);
        let mut pen = Pen::default();
        if head & 1 == 1 {
            pen.ink = Color(take_number(&mut bytes));
            pen.ground = Color(take_number(&mut bytes));
            let flags = take_number(&mut bytes);
            pen.flags = (flags >> 1) as u16;
            if flags & 1 == 1 {
                let line = Color(take_number(&mut bytes));
                let address = take_words(&mut bytes);
                let name = take_words(&mut bytes);
                let link = (!address.is_empty()).then(|| {
                    Rc::new(Link {
                        name: name.into(),
                        address: address.into(),
                    })
                });
                let index = pools.extras.put(Extra { line, link });
                pen.extra = u16::try_from(index).unwrap_or(0);
            }
        }
        for _ in 0..head >> 1 {
            let Some(&first) = bytes.first() else {
                return;
            };
            let glyph = if first == NOTHING {
                bytes = &bytes[1..];
                0
            } else if first == JOINED {
                bytes = &bytes[1..];
                cluster(&mut pools.clusters, take_words(&mut bytes))
            } else {
                let length = match first {
                    0..0x80 => 1,
                    0x80..0xe0 => 2,
                    0xe0..0xf0 => 3,
                    _ => 4,
                };
                let (letter, rest) = bytes.split_at(length.min(bytes.len()));
                bytes = rest;
                let letter = std::str::from_utf8(letter).unwrap_or(" ");
                letter.chars().next().map_or(0, u32::from)
            };
            cells.push(Cell { glyph, pen });
            if pen.flags & WIDE != 0 {
                let flags = pen.flags & !PLACE | SPACER;
                cells.push(Cell {
                    glyph: 0,
                    pen: Pen { flags, ..pen },
                });
            }
        }
    }
}

pub fn breaks(cells: &[Cell], columns: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut start = Some(0);
    std::iter::from_fn(move || {
        let from = start?;
        let mut to = (from + columns).min(cells.len());
        if to < cells.len() && to > from + 1 && cells[to].has(SPACER) {
            to -= 1;
        }
        start = (to < cells.len()).then_some(to);
        Some((from, to))
    })
}

fn row_count(cells: &[Cell], columns: usize) -> usize {
    breaks(cells, columns).count()
}

impl History {
    pub fn new(columns: usize, most: usize) -> Self {
        Self {
            lines: VecDeque::new(),
            draft: None,
            draft_bytes: Vec::new(),
            first: 0,
            rows: 0,
            bytes: 0,
            columns: columns.max(1),
            most,
        }
    }

    pub fn first(&self) -> u64 {
        self.first
    }

    pub fn end(&self) -> u64 {
        self.first + self.lines.len() as u64
    }

    pub fn rows(&self) -> usize {
        self.rows + self.draft.as_ref().map_or(0, |draft| draft.rows)
    }

    pub fn lines(&self) -> usize {
        self.lines.len()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn open_cells(&self) -> usize {
        self.draft.as_ref().map_or(0, |draft| draft.cells.len())
    }

    pub fn open_mut(&mut self) -> impl Iterator<Item = &mut Cell> {
        self.draft.iter_mut().flat_map(|draft| &mut draft.cells)
    }

    pub fn push(&mut self, cells: &[Cell], wrapped: bool, prompt: bool, pools: &Pools) {
        let mut draft = self.draft.take().unwrap_or_default();
        draft.prompt |= prompt;
        draft.rows += 1;
        if !wrapped && draft.cells.is_empty() {
            self.keep(cells, draft.prompt, pools);
            draft.cells = Vec::new();
            return;
        }
        draft.cells.extend_from_slice(cells);
        if wrapped && draft.cells.len() < LONGEST {
            self.draft = Some(draft);
        } else {
            self.keep(&draft.cells, draft.prompt, pools);
        }
    }

    fn keep(&mut self, cells: &[Cell], prompt: bool, pools: &Pools) {
        let cells = trimmed(cells);
        let wide = pack(cells, pools, &mut self.draft_bytes);
        let packed = Packed {
            bytes: self.draft_bytes.as_slice().into(),
            cells: cells.len() as u32,
            rows: if wide {
                row_count(cells, self.columns) as u32
            } else {
                (cells.len().div_ceil(self.columns) as u32).max(1)
            },
            prompt,
            wide,
        };
        self.rows += packed.rows as usize;
        self.bytes += packed.bytes.len();
        self.lines.push_back(packed);
        while self.lines.len() > self.most || self.bytes > MOST_BYTES {
            let Some(oldest) = self.lines.pop_front() else {
                break;
            };
            self.first += 1;
            self.rows -= oldest.rows as usize;
            self.bytes -= oldest.bytes.len();
        }
    }

    pub fn take_open(&mut self) -> (Vec<Cell>, bool) {
        let draft = self.draft.take().unwrap_or_default();
        (draft.cells, draft.prompt)
    }

    pub fn take_last(&mut self, pools: &mut Pools) -> Option<(Vec<Cell>, bool)> {
        let last = self.lines.pop_back()?;
        self.rows -= last.rows as usize;
        self.bytes -= last.bytes.len();
        let mut cells = Vec::with_capacity(last.cells as usize);
        unpack(&last.bytes, pools, &mut cells);
        Some((cells, last.prompt))
    }

    pub fn resize(&mut self, columns: usize, pools: &mut Pools) {
        if columns == self.columns {
            return;
        }
        self.columns = columns;
        self.rows = 0;
        let mut cells = Vec::new();
        for line in &mut self.lines {
            line.rows = if line.wide {
                cells.clear();
                unpack(&line.bytes, pools, &mut cells);
                row_count(&cells, columns) as u32
            } else {
                line.cells.div_ceil(columns as u32).max(1)
            };
            self.rows += line.rows as usize;
        }
    }

    pub fn read(&self, line: u64, pools: &mut Pools, cells: &mut Vec<Cell>) -> bool {
        cells.clear();
        let index = line.checked_sub(self.first).map(|index| index as usize);
        if let Some(packed) = index.and_then(|index| self.lines.get(index)) {
            unpack(&packed.bytes, pools, cells);
            return true;
        }
        if line == self.end()
            && let Some(draft) = &self.draft
        {
            cells.extend_from_slice(&draft.cells);
            return true;
        }
        false
    }

    pub fn is_prompt(&self, line: u64) -> bool {
        let index = line.checked_sub(self.first).map(|index| index as usize);
        let packed = index.and_then(|index| self.lines.get(index));
        packed.map_or_else(
            || line == self.end() && self.draft.as_ref().is_some_and(|draft| draft.prompt),
            |line| line.prompt,
        )
    }

    pub fn find_row(&self, row: usize) -> Option<(u64, usize)> {
        if row >= self.rows() {
            return None;
        }
        if row >= self.rows {
            return Some((self.end(), row - self.rows));
        }
        if row < self.rows / 2 {
            let mut left = row;
            for (index, line) in self.lines.iter().enumerate() {
                if left < line.rows as usize {
                    return Some((self.first + index as u64, left));
                }
                left -= line.rows as usize;
            }
            return None;
        }
        let mut below = self.rows;
        for (index, line) in self.lines.iter().enumerate().rev() {
            below -= line.rows as usize;
            if row >= below {
                return Some((self.first + index as u64, row - below));
            }
        }
        None
    }

    pub fn row_of(&self, line: u64) -> usize {
        let index = line.saturating_sub(self.first) as usize;
        if index * 2 < self.lines.len() {
            let before = self.lines.iter().take(index);
            return before.map(|line| line.rows as usize).sum();
        }
        let after = self.lines.iter().skip(index);
        self.rows - after.map(|line| line.rows as usize).sum::<usize>()
    }

    pub fn clear(&mut self) {
        self.first = self.end();
        self.lines = VecDeque::new();
        self.draft = None;
        self.rows = 0;
        self.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::BOLD;

    fn line(words: &str, pen: Pen, pools: &mut Pools) -> Vec<Cell> {
        let mut cells = Vec::new();
        for letter in words.chars() {
            let wide = crate::cell::width(letter) == 2;
            let flags = pen.flags | if wide { WIDE } else { 0 };
            cells.push(Cell::letter(letter, Pen { flags, ..pen }));
            if wide {
                cells.push(Cell {
                    glyph: 0,
                    pen: Pen {
                        flags: pen.flags | SPACER,
                        ..pen
                    },
                });
            }
        }
        if words.ends_with('+') {
            cells.last_mut().unwrap().glyph = cluster(&mut pools.clusters, "e\u{301}");
        }
        cells
    }

    #[test]
    fn everything_survives_the_packing() {
        let mut pools = Pools::new();
        let link = Rc::new(Link {
            name: "a".into(),
            address: "https://example.org/é".into(),
        });
        let extra = pools.extras.put(Extra {
            line: Color::exact([1, 2, 3]),
            link: Some(link),
        }) as u16;
        let bright = Pen {
            ink: Color::exact([9, 8, 7]),
            ground: Color::index(3),
            flags: BOLD | 3 << 8,
            extra,
        };
        let mut cells = line("plain 日本 words ", Pen::default(), &mut pools);
        cells.extend(line("bright 日+", bright, &mut pools));
        cells.push(Cell::blank(Color::index(4)));
        cells.push(Cell::default());
        cells.extend(line("🎉 end", Pen::default(), &mut pools));
        let mut history = History::new(10, 100);
        history.push(&cells, false, true, &pools);
        let mut back = Vec::new();
        let mut others = Pools::new();
        others.clusters.put("other".into());
        assert!(history.read(0, &mut others, &mut back));
        assert_eq!(back.len(), cells.len());
        for (one, other) in cells.iter().zip(&back) {
            let looks = |cell: &Cell, pools: &Pools| {
                let mut words = String::new();
                cell.write(&pools.clusters, &mut words);
                let extra = pools.extras.get(u32::from(cell.pen.extra)).clone();
                let pen = Pen {
                    extra: 0,
                    ..cell.pen
                };
                (words, extra, pen, cell.is_empty())
            };
            assert_eq!(looks(one, &pools), looks(other, &others));
        }
        assert!(history.is_prompt(0));
    }

    #[test]
    fn wrapped_rows_are_one_line_that_fits_any_width() {
        let mut pools = Pools::new();
        let mut history = History::new(10, 100);
        let cells = line("0123456789", Pen::default(), &mut pools);
        history.push(&cells, true, false, &pools);
        assert_eq!((history.lines(), history.rows()), (0, 1));
        history.push(&cells[..5], false, false, &pools);
        history.push(&[], false, false, &pools);
        assert_eq!((history.lines(), history.rows()), (2, 3));
        assert_eq!(history.find_row(1), Some((0, 1)));
        assert_eq!(history.find_row(2), Some((1, 0)));
        history.resize(4, &mut pools);
        assert_eq!(history.rows(), 5);
        assert_eq!(history.find_row(3), Some((0, 3)));
        assert_eq!((history.row_of(0), history.row_of(1)), (0, 4));
        history.resize(80, &mut pools);
        assert_eq!(history.rows(), 2);
    }

    #[test]
    fn wide_letters_are_never_cut_in_half() {
        let mut pools = Pools::new();
        let cells = line("a日本語", Pen::default(), &mut pools);
        let rows: Vec<_> = breaks(&cells, 4).collect();
        assert_eq!(rows, [(0, 3), (3, 7)]);
        assert_eq!(breaks(&[], 4).collect::<Vec<_>>(), [(0, 0)]);
        let mut history = History::new(4, 10);
        history.push(&cells, false, false, &pools);
        assert_eq!(history.rows(), 2);
        assert_eq!(breaks(&cells, 1).count(), 7);
    }

    #[test]
    fn the_oldest_lines_leave_and_the_rest_keep_their_name() {
        let mut pools = Pools::new();
        let mut history = History::new(20, 50);
        for number in 0..180 {
            let cells = line(&format!("line {number}"), Pen::default(), &mut pools);
            history.push(&cells, false, false, &pools);
        }
        assert_eq!((history.first(), history.end()), (130, 180));
        assert_eq!((history.lines(), history.rows()), (50, 50));
        let mut cells = Vec::new();
        assert!(!history.read(129, &mut pools, &mut cells));
        assert!(history.read(130, &mut pools, &mut cells));
        let mut words = String::new();
        for cell in &cells {
            cell.write(&pools.clusters, &mut words);
        }
        assert_eq!(words, "line 130");
        for row in 0..50 {
            assert_eq!(history.find_row(row), Some((130 + row as u64, 0)));
            assert_eq!(history.row_of(130 + row as u64), row);
        }
        history.clear();
        assert_eq!(
            (history.first(), history.rows(), history.bytes()),
            (180, 0, 0)
        );
    }

    #[test]
    fn a_line_without_an_end_is_split_and_plain_text_stays_small() {
        let mut pools = Pools::new();
        let mut history = History::new(100, 10_000);
        let cells = line(&"x".repeat(100), Pen::default(), &mut pools);
        for _ in 0..10_000 {
            history.push(&cells, true, false, &pools);
        }
        assert!(history.lines() >= 60);
        assert!(history.bytes() < 1_100_000);
    }
}
