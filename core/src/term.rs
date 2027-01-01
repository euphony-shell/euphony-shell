use std::{fmt::Write, rc::Rc};

use crate::{
    cell::{
        BLINK, BOLD, Cell, Color, Extra, FAINT, HIDDEN, ITALIC, Link, OVERLINE, PLACE, Pen, Pool,
        REVERSE, SPACER, STRUCK, Tint, UNDERLINE, WIDE, cluster, joins, trimmed, width,
    },
    history::{History, Pools, breaks},
    parser::{Act, Params},
    words::{base64, from_hex, hex, percent},
};

pub const NAME: &str = concat!("euphony-core ", env!("CARGO_PKG_VERSION"));
const TAB: usize = 8;
const MOST_TITLE: usize = 256;
const MOST_TITLES: usize = 16;
const MOST_NOTE: usize = 1024;
const MOST_ADDRESS: usize = 2048;
const MOST_ANSWERS: usize = 64 << 10;
const MOST_NEWS: usize = 64;
const MOST_FLAGS: usize = 16;
const MOST_EXTRAS: usize = 60_000;
const APART: u64 = 1 << 62;

#[derive(Debug, Clone, Default)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub wrapped: bool,
    pub prompt: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Shape {
    #[default]
    Block,
    Underline,
    Bar,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mouse {
    #[default]
    Off,
    Press,
    Drag,
    Move,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MouseWords {
    #[default]
    Old,
    Utf8,
    Sgr,
    Pixels,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modes {
    pub arrows: bool,
    pub keypad: bool,
    pub reverse: bool,
    pub origin: bool,
    pub wrap: bool,
    pub insert: bool,
    pub newline: bool,
    pub shown: bool,
    pub blinks: bool,
    pub mouse: Mouse,
    pub mouse_words: MouseWords,
    pub wheel_as_arrows: bool,
    pub focus: bool,
    pub brackets: bool,
    pub held: bool,
    pub tells_colors: bool,
    pub other_keys: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    pub x: usize,
    pub y: usize,
    pub full: bool,
    pub pen: Pen,
    lines: [bool; 2],
    shift: usize,
    origin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    Title(String),
    Bell,
    Copy { words: String, primary: bool },
    Note { title: String, body: String },
    Begun(String),
    Ended(Option<i32>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Colors {
    pub ink: [u8; 3],
    pub ground: [u8; 3],
    pub cursor: [u8; 3],
    pub table: [[u8; 3]; 256],
}

#[derive(Default)]
struct Page {
    rows: Vec<Row>,
    saved: Cursor,
    flags: Vec<u8>,
}

pub struct Term {
    pub columns: usize,
    pub height: usize,
    pub cell: (usize, usize),
    pub modes: Modes,
    pub cursor: Cursor,
    pub shape: Shape,
    usual: Shape,
    pub history: History,
    pub pools: Pools,
    pub answers: Vec<u8>,
    pub news: Vec<News>,
    pub title: String,
    pub folder: Option<String>,
    pub colors: Colors,
    own: Colors,
    changed: [bool; 259],
    pages: [Page; 2],
    apart: bool,
    top: usize,
    bottom: usize,
    tabs: Vec<bool>,
    titles: Vec<String>,
    last: Option<(usize, usize)>,
    letter: char,
    saved_modes: Vec<(u16, bool)>,
}

impl Default for Modes {
    fn default() -> Self {
        Self {
            arrows: false,
            keypad: false,
            reverse: false,
            origin: false,
            wrap: true,
            insert: false,
            newline: false,
            shown: true,
            blinks: false,
            mouse: Mouse::Off,
            mouse_words: MouseWords::Old,
            wheel_as_arrows: true,
            focus: false,
            brackets: false,
            held: false,
            tells_colors: false,
            other_keys: 0,
        }
    }
}

impl Colors {
    pub fn paint(&self, color: Color, otherwise: [u8; 3]) -> [u8; 3] {
        match color.tint() {
            Tint::Default => otherwise,
            Tint::Index(index) => self.table[usize::from(index)],
            Tint::Exact(color) => color,
        }
    }

    pub fn is_dark(&self) -> bool {
        let light = |[r, g, b]: [u8; 3]| u32::from(r) * 2 + u32::from(g) * 5 + u32::from(b);
        light(self.ground) < light(self.ink)
    }

    fn slot(&mut self, index: usize) -> &mut [u8; 3] {
        match index {
            256 => &mut self.ink,
            257 => &mut self.ground,
            258 => &mut self.cursor,
            _ => &mut self.table[index],
        }
    }
}

impl Row {
    fn new(columns: usize, ground: Color) -> Self {
        Self {
            cells: vec![Cell::blank(ground); columns],
            ..Self::default()
        }
    }

    fn clear(&mut self, columns: usize, ground: Color) {
        self.cells.clear();
        self.cells.resize(columns, Cell::blank(ground));
        self.wrapped = false;
        self.prompt = false;
    }

    pub fn own(&self) -> &[Cell] {
        let length = self.cells.len();
        if self.wrapped {
            let filler = length > 1
                && self.cells[length - 1].has(SPACER)
                && !self.cells[length - 2].has(WIDE);
            return &self.cells[..length - usize::from(filler)];
        }
        trimmed(&self.cells)
    }

    fn unwrap_end(&mut self) {
        self.wrapped = false;
        let last = self.cells.len() - 1;
        if last > 0 && !self.cells[last - 1].has(WIDE) {
            self.split(last);
        } else if last == 0 {
            self.cells[0].pen.flags &= !SPACER;
        }
    }

    fn split(&mut self, x: usize) {
        if x > 0 && x < self.cells.len() && self.cells[x].has(SPACER) {
            let begun = x - usize::from(self.cells[x - 1].has(WIDE));
            for at in begun..=x {
                let ground = self.cells[at].pen.ground;
                self.cells[at] = Cell::blank(ground);
            }
        }
    }

    fn erase(&mut self, from: usize, to: usize, ground: Color) {
        self.split(from);
        self.split(to);
        self.cells[from..to].fill(Cell::blank(ground));
        if to == self.cells.len() {
            self.wrapped = false;
        }
    }
}

impl Term {
    pub fn new((columns, height): (usize, usize), most: usize, colors: Colors) -> Self {
        let (columns, height) = (columns.max(2), height.max(1));
        let page = || Page {
            rows: vec![Row::new(columns, Color::default()); height],
            ..Page::default()
        };
        Self {
            columns,
            height,
            cell: (8, 16),
            modes: Modes::default(),
            cursor: Cursor::default(),
            shape: Shape::default(),
            usual: Shape::default(),
            history: History::new(columns, most),
            pools: Pools::new(),
            answers: Vec::new(),
            news: Vec::new(),
            title: String::new(),
            folder: None,
            colors,
            own: colors,
            changed: [false; 259],
            pages: [page(), page()],
            apart: false,
            top: 0,
            bottom: height - 1,
            tabs: tabs(columns),
            titles: Vec::new(),
            last: None,
            letter: ' ',
            saved_modes: Vec::new(),
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.pages[usize::from(self.apart)].rows
    }

    pub fn is_apart(&self) -> bool {
        self.apart
    }

    pub fn keyboard(&self) -> u8 {
        let flags = &self.pages[usize::from(self.apart)].flags;
        flags.last().copied().unwrap_or(0)
    }

    pub fn prefer(&mut self, shape: Shape) {
        if self.shape == self.usual {
            self.shape = shape;
        }
        self.usual = shape;
    }

    pub fn wear(&mut self, colors: Colors) {
        let dark = self.colors.is_dark();
        self.own = colors;
        let mut next = colors;
        for index in (0..259).filter(|index| self.changed[*index]) {
            *next.slot(index) = *self.colors.slot(index);
        }
        self.colors = next;
        if self.modes.tells_colors && self.colors.is_dark() != dark {
            self.tell_scheme();
        }
    }

    pub fn first_line(&self) -> u64 {
        if self.apart {
            APART
        } else {
            self.history.first()
        }
    }

    pub fn place(&self, y: usize) -> (u64, usize) {
        let (mut line, mut before) = if self.apart {
            (APART, 0)
        } else {
            (self.history.end(), self.history.open_cells())
        };
        for row in &self.rows()[..y] {
            if row.wrapped {
                before += row.own().len();
            } else {
                line += 1;
                before = 0;
            }
        }
        (line, before)
    }

    pub fn read(&mut self, line: u64, cells: &mut Vec<Cell>) -> bool {
        cells.clear();
        let base = if self.apart {
            APART
        } else {
            self.history.end()
        };
        if line < base {
            return !self.apart && self.history.read(line, &mut self.pools, cells);
        }
        if line == base && !self.apart {
            self.history.read(line, &mut self.pools, cells);
        }
        let mut at = base;
        for row in &self.pages[usize::from(self.apart)].rows {
            if at == line {
                cells.extend_from_slice(row.own());
            }
            if !row.wrapped {
                at += 1;
            }
            if at > line {
                return true;
            }
        }
        at == line
    }

    pub fn end_line(&self) -> u64 {
        let ends = self.rows().iter().filter(|row| !row.wrapped).count() as u64;
        let base = if self.apart {
            APART
        } else {
            self.history.end()
        };
        base + ends
    }

    fn row(&mut self, y: usize) -> &mut Row {
        &mut self.pages[usize::from(self.apart)].rows[y]
    }

    fn page(&mut self) -> &mut Page {
        &mut self.pages[usize::from(self.apart)]
    }

    fn answer(&mut self, words: &str) {
        if self.answers.len() + words.len() <= MOST_ANSWERS {
            self.answers.extend_from_slice(words.as_bytes());
        }
    }

    fn tell(&mut self, news: News) {
        if matches!(news, News::Bell | News::Title(_)) {
            let same = std::mem::discriminant(&news);
            self.news.retain(|old| std::mem::discriminant(old) != same);
        }
        if self.news.len() < MOST_NEWS {
            self.news.push(news);
        }
    }

    fn put(&mut self, letter: char) {
        let wide = width(letter);
        if let Some((x, y)) = self.last.filter(|_| !letter.is_ascii())
            && self.join(x, y, letter)
        {
            return;
        }
        if wide == 0 || wide > self.columns {
            return;
        }
        self.wrap_for(wide);
        let (x, y) = (self.cursor.x, self.cursor.y);
        if self.modes.insert {
            self.insert_cells(wide);
        }
        let mut pen = self.cursor.pen;
        if wide == 2 {
            pen.flags |= WIDE;
        }
        let row = self.row(y);
        row.split(x);
        row.split(x + wide);
        row.cells[x] = Cell::letter(letter, pen);
        if wide == 2 {
            pen.flags = pen.flags & !PLACE | SPACER;
            row.cells[x + 1] = Cell { glyph: 0, pen };
        }
        self.last = Some((x, y));
        self.letter = letter;
        self.advance(wide);
    }

    fn advance(&mut self, by: usize) {
        self.cursor.x += by;
        if self.cursor.x >= self.columns {
            self.cursor.x = self.columns - 1;
            self.cursor.full = self.modes.wrap;
        }
    }

    fn wrap_for(&mut self, wide: usize) {
        let short = self.cursor.x + wide > self.columns;
        if !self.cursor.full && !short {
            return;
        }
        if !self.modes.wrap {
            self.cursor.x = self.columns - wide;
            self.cursor.full = false;
            return;
        }
        let y = self.cursor.y;
        if short && !self.cursor.full {
            let ground = self.cursor.pen.ground;
            let x = self.cursor.x;
            let row = self.row(y);
            row.split(x);
            row.cells[x] = Cell::blank(ground);
            row.cells[x].pen.flags = SPACER;
        }
        self.row(y).wrapped = true;
        self.cursor.x = 0;
        self.cursor.full = false;
        self.line_feed();
    }

    fn join(&mut self, x: usize, y: usize, letter: char) -> bool {
        let cell = self.rows()[y].cells[x];
        let mut words = String::new();
        cell.write(&self.pools.clusters, &mut words);
        if !joins(&words, letter) {
            return false;
        }
        if words.len() >= 128 {
            return true;
        }
        words.push(letter);
        if self.pools.clusters.is_full() {
            self.sweep();
        }
        let glyph = cluster(&mut self.pools.clusters, &words);
        self.row(y).cells[x].glyph = glyph;
        let widens = letter == '\u{fe0f}' || ('\u{1f1e6}'..='\u{1f1ff}').contains(&letter);
        if widens && !cell.has(WIDE) && x + 1 < self.columns && self.cursor.x == x + 1 {
            let mut pen = cell.pen;
            pen.flags = pen.flags & !PLACE | SPACER;
            let row = self.row(y);
            row.split(x + 2);
            row.cells[x].pen.flags |= WIDE;
            row.cells[x + 1] = Cell { glyph: 0, pen };
            self.advance(1);
        }
        true
    }

    fn sweep(&mut self) {
        let mut clusters: Pool<Rc<str>> = Pool::new(4096);
        let mut extras: Pool<Extra> = Pool::new(4096);
        let old = &self.pools;
        let pens = [&mut self.cursor.pen];
        let [one, other] = &mut self.pages;
        let saved = [&mut one.saved.pen, &mut other.saved.pen];
        let mut keep = |pen: &mut Pen| {
            if pen.extra != 0 {
                let extra = old.extras.get(u32::from(pen.extra)).clone();
                pen.extra = u16::try_from(extras.put(extra)).unwrap_or(0);
            }
        };
        pens.into_iter().chain(saved).for_each(&mut keep);
        let rows = one.rows.iter_mut().chain(&mut other.rows);
        let cells = rows.flat_map(|row| &mut row.cells);
        for cell in cells.chain(self.history.open_mut()) {
            if let Some(index) = cell.cluster() {
                cell.glyph = cluster(&mut clusters, old.clusters.get(index));
            }
            keep(&mut cell.pen);
        }
        if extras.len() > MOST_EXTRAS / 4 * 3 {
            extras = Pool::new(4096);
            let [one, other] = &mut self.pages;
            let pens = [
                &mut one.saved.pen,
                &mut other.saved.pen,
                &mut self.cursor.pen,
            ];
            pens.into_iter().for_each(|pen| pen.extra = 0);
            let rows = one.rows.iter_mut().chain(&mut other.rows);
            let cells = rows.flat_map(|row| &mut row.cells);
            let cells = cells.chain(self.history.open_mut());
            cells.for_each(|cell| cell.pen.extra = 0);
        }
        clusters.sweep_at = clusters.sweep_at.max(clusters.len() * 2);
        extras.sweep_at = extras.sweep_at.max(extras.len() * 2).min(MOST_EXTRAS);
        self.pools = Pools { clusters, extras };
    }

    fn dress(&mut self, change: impl FnOnce(&mut Extra)) {
        if self.pools.extras.is_full() {
            self.sweep();
        }
        let index = u32::from(self.cursor.pen.extra);
        let mut extra = self.pools.extras.get(index).clone();
        change(&mut extra);
        self.cursor.pen.extra = if self.pools.extras.is_full() {
            0
        } else {
            u16::try_from(self.pools.extras.put(extra)).unwrap_or(0)
        };
    }

    fn line_feed(&mut self) {
        if self.cursor.y == self.bottom {
            self.scroll_up(self.top, 1);
        } else if self.cursor.y + 1 < self.height {
            self.cursor.y += 1;
        }
    }

    fn scroll_up(&mut self, top: usize, count: usize) {
        let (bottom, columns) = (self.bottom, self.columns);
        let count = count.min(bottom + 1 - top);
        let ground = self.cursor.pen.ground;
        if top == 0 && !self.apart {
            for row in &self.pages[0].rows[..count] {
                self.history
                    .push(row.own(), row.wrapped, row.prompt, &self.pools);
            }
        }
        let rows = &mut self.page().rows[top..=bottom];
        rows.rotate_left(count);
        let kept = rows.len() - count;
        for row in &mut rows[kept..] {
            row.clear(columns, ground);
        }
    }

    fn scroll_down(&mut self, top: usize, count: usize) {
        let (bottom, columns) = (self.bottom, self.columns);
        let count = count.min(bottom + 1 - top);
        let ground = self.cursor.pen.ground;
        let rows = &mut self.page().rows[top..=bottom];
        rows.rotate_right(count);
        for row in &mut rows[..count] {
            row.clear(columns, ground);
        }
    }

    fn insert_cells(&mut self, count: usize) {
        let (x, y, columns) = (self.cursor.x, self.cursor.y, self.columns);
        let ground = self.cursor.pen.ground;
        let count = count.min(columns - x);
        let row = self.row(y);
        row.unwrap_end();
        row.split(x);
        row.split(columns - count);
        row.cells[x..].rotate_right(count);
        row.cells[x..x + count].fill(Cell::blank(ground));
    }

    fn delete_cells(&mut self, count: usize) {
        let (x, y, columns) = (self.cursor.x, self.cursor.y, self.columns);
        let ground = self.cursor.pen.ground;
        let count = count.min(columns - x);
        let row = self.row(y);
        row.split(x);
        row.split(x + count);
        row.unwrap_end();
        row.cells[x..].rotate_left(count);
        row.cells[columns - count..].fill(Cell::blank(ground));
    }

    fn go(&mut self, x: usize, y: usize) {
        let (top, bottom) = if self.modes.origin {
            (self.top, self.bottom)
        } else {
            (0, self.height - 1)
        };
        self.cursor.x = x.min(self.columns - 1);
        self.cursor.y = (top + y).min(bottom);
        self.cursor.full = false;
    }

    fn go_up(&mut self, count: usize) {
        let edge = if self.cursor.y >= self.top {
            self.top
        } else {
            0
        };
        self.cursor.y = self.cursor.y.saturating_sub(count).max(edge);
        self.cursor.full = false;
    }

    fn go_down(&mut self, count: usize) {
        let edge = if self.cursor.y <= self.bottom {
            self.bottom
        } else {
            self.height - 1
        };
        self.cursor.y = (self.cursor.y + count).min(edge);
        self.cursor.full = false;
    }

    fn go_to_column(&mut self, x: usize) {
        self.cursor.x = x.min(self.columns - 1);
        self.cursor.full = false;
    }

    fn tab(&mut self, count: usize) {
        for _ in 0..count {
            let after = self.cursor.x + 1;
            let next = (after..self.columns).find(|x| self.tabs[*x]);
            self.cursor.x = next.unwrap_or(self.columns - 1);
        }
    }

    fn tab_back(&mut self, count: usize) {
        for _ in 0..count {
            let before = (0..self.cursor.x).rev().find(|x| self.tabs[*x]);
            self.cursor.x = before.unwrap_or(0);
        }
        self.cursor.full = false;
    }

    fn erase_display(&mut self, what: u16) {
        let (x, y, columns) = (self.cursor.x, self.cursor.y, self.columns);
        let ground = self.cursor.pen.ground;
        let rows = match what {
            0 => {
                self.row(y).erase(x, columns, ground);
                y + 1..self.height
            }
            1 => {
                self.row(y).erase(0, x + 1, ground);
                0..y
            }
            2 => 0..self.height,
            3 => {
                self.history.clear();
                return;
            }
            _ => return,
        };
        for row in &mut self.page().rows[rows] {
            row.clear(columns, ground);
        }
        self.cursor.full = false;
    }

    fn erase_line(&mut self, what: u16) {
        let (x, y, columns) = (self.cursor.x, self.cursor.y, self.columns);
        let ground = self.cursor.pen.ground;
        let (from, to) = match what {
            0 => (x, columns),
            1 => (0, x + 1),
            2 => (0, columns),
            _ => return,
        };
        self.row(y).erase(from, to, ground);
        self.cursor.full = false;
    }

    fn save_cursor(&mut self) {
        let mut cursor = self.cursor;
        cursor.origin = self.modes.origin;
        self.page().saved = cursor;
    }

    fn restore_cursor(&mut self) {
        let mut cursor = self.page().saved;
        cursor.x = cursor.x.min(self.columns - 1);
        cursor.y = cursor.y.min(self.height - 1);
        cursor.full &= cursor.x == self.columns - 1;
        self.modes.origin = cursor.origin;
        self.cursor = cursor;
    }

    fn switch(&mut self, apart: bool, clear: bool) {
        if self.apart == apart {
            return;
        }
        self.apart = apart;
        self.last = None;
        if clear {
            let (columns, ground) = (self.columns, self.cursor.pen.ground);
            for row in &mut self.pages[1].rows {
                row.clear(columns, ground);
            }
        }
    }

    fn mode(&mut self, mode: u16, on: bool) {
        match mode {
            1 => self.modes.arrows = on,
            3 => {
                self.top = 0;
                self.bottom = self.height - 1;
                self.erase_display(2);
                self.go(0, 0);
            }
            5 => self.modes.reverse = on,
            6 => {
                self.modes.origin = on;
                self.go(0, 0);
            }
            7 => {
                self.modes.wrap = on;
                self.cursor.full &= on;
            }
            9 | 1000 => self.modes.mouse = if on { Mouse::Press } else { Mouse::Off },
            12 => self.modes.blinks = on,
            25 => self.modes.shown = on,
            47 | 1047 => self.switch(on, !on),
            66 => self.modes.keypad = on,
            1002 => self.modes.mouse = if on { Mouse::Drag } else { Mouse::Off },
            1003 => self.modes.mouse = if on { Mouse::Move } else { Mouse::Off },
            1004 => self.modes.focus = on,
            1005 | 1006 | 1016 => {
                self.modes.mouse_words = match mode {
                    _ if !on => MouseWords::Old,
                    1005 => MouseWords::Utf8,
                    1006 => MouseWords::Sgr,
                    _ => MouseWords::Pixels,
                }
            }
            1007 => self.modes.wheel_as_arrows = on,
            1048 if on => self.save_cursor(),
            1048 => self.restore_cursor(),
            1049 if on => {
                self.save_cursor();
                self.switch(true, true);
            }
            1049 => {
                self.switch(false, false);
                self.restore_cursor();
            }
            2004 => self.modes.brackets = on,
            2026 => self.modes.held = on,
            2031 => self.modes.tells_colors = on,
            _ => {}
        }
    }

    fn is_on(&self, mode: u16) -> Option<bool> {
        let modes = &self.modes;
        Some(match mode {
            1 => modes.arrows,
            5 => modes.reverse,
            6 => modes.origin,
            7 => modes.wrap,
            9 | 1000 => modes.mouse == Mouse::Press,
            12 => modes.blinks,
            25 => modes.shown,
            47 | 1047 | 1049 => self.apart,
            66 => modes.keypad,
            1002 => modes.mouse == Mouse::Drag,
            1003 => modes.mouse == Mouse::Move,
            1004 => modes.focus,
            1005 => modes.mouse_words == MouseWords::Utf8,
            1006 => modes.mouse_words == MouseWords::Sgr,
            1016 => modes.mouse_words == MouseWords::Pixels,
            1007 => modes.wheel_as_arrows,
            2004 => modes.brackets,
            2026 => modes.held,
            2031 => modes.tells_colors,
            _ => return None,
        })
    }

    fn style(&mut self, params: &Params) {
        if params.is_empty() {
            self.cursor.pen = self.plain_pen();
            return;
        }
        let mut groups = params.groups();
        while let Some(group) = groups.next() {
            let code = group[0].unwrap_or(0);
            let flags = &mut self.cursor.pen.flags;
            match code {
                0 => self.cursor.pen = self.plain_pen(),
                1 => *flags |= BOLD,
                2 => *flags |= FAINT,
                3 => *flags |= ITALIC,
                4 => {
                    let kind = group.get(1).copied().flatten().unwrap_or(1).min(5);
                    *flags = *flags & !UNDERLINE | kind << 8;
                }
                5 | 6 => *flags |= BLINK,
                7 => *flags |= REVERSE,
                8 => *flags |= HIDDEN,
                9 => *flags |= STRUCK,
                21 => *flags = *flags & !UNDERLINE | 2 << 8,
                22 => *flags &= !(BOLD | FAINT),
                23 => *flags &= !ITALIC,
                24 => *flags &= !UNDERLINE,
                25 => *flags &= !BLINK,
                27 => *flags &= !REVERSE,
                28 => *flags &= !HIDDEN,
                29 => *flags &= !STRUCK,
                53 => *flags |= OVERLINE,
                55 => *flags &= !OVERLINE,
                30..=37 => self.cursor.pen.ink = Color::index(code as u8 - 30),
                90..=97 => self.cursor.pen.ink = Color::index(code as u8 - 82),
                40..=47 => self.cursor.pen.ground = Color::index(code as u8 - 40),
                100..=107 => self.cursor.pen.ground = Color::index(code as u8 - 92),
                39 => self.cursor.pen.ink = Color::default(),
                49 => self.cursor.pen.ground = Color::default(),
                59 => self.dress(|extra| extra.line = Color::default()),
                38 | 48 | 58 => {
                    let color =
                        if group.len() > 1 {
                            joined_color(&group[1..])
                        } else {
                            let mut next = || groups.next().and_then(|group| group[0]);
                            match next() {
                                Some(5) => Some([5, next().unwrap_or(0), 0, 0]),
                                Some(2) => {
                                    Some([2, 0, 0, 0].map(|kind| {
                                        if kind == 2 { 2 } else { next().unwrap_or(0) }
                                    }))
                                }
                                _ => None,
                            }
                        };
                    let byte = |value: u16| u8::try_from(value).ok();
                    let color = color.and_then(|[kind, r, g, b]| match kind {
                        5 => byte(r).map(Color::index),
                        _ => Some(Color::exact([byte(r)?, byte(g)?, byte(b)?])),
                    });
                    let Some(color) = color else {
                        continue;
                    };
                    match code {
                        38 => self.cursor.pen.ink = color,
                        48 => self.cursor.pen.ground = color,
                        _ => self.dress(|extra| extra.line = color),
                    }
                }
                _ => {}
            }
        }
    }

    fn plain_pen(&mut self) -> Pen {
        self.dress(|extra| extra.line = Color::default());
        Pen {
            extra: self.cursor.pen.extra,
            ..Pen::default()
        }
    }

    fn style_words(&self) -> String {
        let pen = self.cursor.pen;
        let mut words = String::from("0");
        let codes = [
            (BOLD, "1"),
            (FAINT, "2"),
            (ITALIC, "3"),
            (BLINK, "5"),
            (REVERSE, "7"),
            (HIDDEN, "8"),
            (STRUCK, "9"),
            (OVERLINE, "53"),
        ];
        for (_, code) in codes.iter().filter(|(flag, _)| pen.flags & flag != 0) {
            let _ = write!(words, ";{code}");
        }
        let kind = (pen.flags & UNDERLINE) >> 8;
        if kind > 0 {
            let _ = write!(words, ";4:{kind}");
        }
        let line = self.pools.extras.get(u32::from(pen.extra)).line;
        for (code, color) in [(38, pen.ink), (48, pen.ground), (58, line)] {
            let _ = match color.tint() {
                Tint::Default => Ok(()),
                Tint::Index(index @ 0..8) if code < 58 => {
                    write!(words, ";{}", code - 8 + i32::from(index))
                }
                Tint::Index(index) => write!(words, ";{code}:5:{index}"),
                Tint::Exact([r, g, b]) => write!(words, ";{code}:2::{r}:{g}:{b}"),
            };
        }
        words
    }

    fn tell_scheme(&mut self) {
        let scheme = if self.colors.is_dark() { 1 } else { 2 };
        self.answer(&format!("\x1b[?997;{scheme}n"));
    }

    fn report(&mut self, what: u16, private: bool) {
        match (what, private) {
            (5, false) => self.answer("\x1b[0n"),
            (6, _) => {
                let top = if self.modes.origin { self.top } else { 0 };
                let (x, y) = (self.cursor.x + 1, self.cursor.y + 1 - top);
                let mark = if private { "?" } else { "" };
                self.answer(&format!("\x1b[{mark}{y};{x}R"));
            }
            (996, true) => self.tell_scheme(),
            _ => {}
        }
    }

    fn window(&mut self, params: &Params) {
        let (across, down) = self.cell;
        let (columns, height) = (self.columns, self.height);
        match params.get(0, 0) {
            14 => {
                let (width, height) = (columns * across, height * down);
                self.answer(&format!("\x1b[4;{height};{width}t"));
            }
            16 => self.answer(&format!("\x1b[6;{down};{across}t")),
            18 => self.answer(&format!("\x1b[8;{height};{columns}t")),
            22 if self.titles.len() < MOST_TITLES => self.titles.push(self.title.clone()),
            23 => {
                if let Some(title) = self.titles.pop() {
                    self.name(title);
                }
            }
            _ => {}
        }
    }

    fn name(&mut self, title: String) {
        if self.title != title {
            self.title.clone_from(&title);
            self.tell(News::Title(title));
        }
    }

    fn color_command(&mut self, words: &str, first: usize) {
        let mut words = words.split(';');
        let mut slot = first;
        loop {
            if first == 0 {
                let Some(index) = words.next() else {
                    return;
                };
                slot = index.parse().unwrap_or(usize::MAX);
            }
            let Some(value) = words.next() else {
                return;
            };
            let limit = if first == 0 { 256 } else { 259 };
            if slot < limit {
                if value == "?" {
                    let [r, g, b] = *self.colors.slot(slot);
                    let name = match slot {
                        256.. => format!("{}", slot - 246),
                        _ => format!("4;{slot}"),
                    };
                    self.answer(&format!(
                        "\x1b]{name};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}\x1b\\"
                    ));
                } else if let Some(color) = read_color(value) {
                    *self.colors.slot(slot) = color;
                    self.changed[slot] = true;
                }
            }
            slot += 1;
        }
    }

    fn reset_color(&mut self, slot: usize) {
        if slot < 259 {
            *self.colors.slot(slot) = *self.own.slot(slot);
            self.changed[slot] = false;
        }
    }

    fn reset_softly(&mut self) {
        let apart = self.modes;
        self.modes = Modes {
            mouse: apart.mouse,
            mouse_words: apart.mouse_words,
            focus: apart.focus,
            brackets: apart.brackets,
            tells_colors: apart.tells_colors,
            ..Modes::default()
        };
        self.shape = self.usual;
        self.top = 0;
        self.bottom = self.height - 1;
        self.cursor.pen = Pen::default();
        self.cursor.lines = [false; 2];
        self.cursor.shift = 0;
        self.cursor.full = false;
        self.page().saved = Cursor::default();
        self.page().flags.clear();
    }

    fn reset(&mut self) {
        self.switch(false, false);
        self.reset_softly();
        self.modes = Modes::default();
        self.colors = self.own;
        self.changed = [false; 259];
        self.titles.clear();
        self.tabs = tabs(self.columns);
        self.cursor = Cursor::default();
        self.last = None;
        for page in &mut self.pages {
            page.saved = Cursor::default();
            page.flags.clear();
            for row in &mut page.rows {
                row.clear(self.columns, Color::default());
            }
        }
    }

    fn keyboard_flags(&mut self, params: &Params, mark: u8) {
        let first = params.get(0, 0) as u8 & 31;
        let current = self.keyboard();
        let flags = &mut self.page().flags;
        match mark {
            b'>' => {
                if flags.len() == MOST_FLAGS {
                    flags.remove(0);
                }
                flags.push(first);
            }
            b'<' => {
                let kept = flags.len().saturating_sub(params.at_least_one(0));
                flags.truncate(kept);
            }
            b'=' => {
                let next = match params.get(1, 1) {
                    1 => first,
                    2 => current | first,
                    3 => current & !first,
                    _ => return,
                };
                match flags.last_mut() {
                    Some(last) => *last = next,
                    None => flags.push(next),
                }
            }
            _ => self.answer(&format!("\x1b[?{current}u")),
        }
    }

    pub fn resize(&mut self, columns: usize, height: usize) {
        let (columns, height) = (columns.max(2), height.max(1));
        if (columns, height) == (self.columns, self.height) {
            return;
        }
        let apart = self.apart;
        let mut cursor = if apart {
            self.pages[0].saved
        } else {
            self.cursor
        };
        self.flow(columns, height, &mut cursor);
        if apart {
            self.pages[0].saved = cursor;
        } else {
            self.cursor = cursor;
        }
        let page = &mut self.pages[1];
        for row in &mut page.rows {
            row.unwrap_end();
            row.split(columns);
            row.cells.resize(columns, Cell::default());
        }
        let gone = (self.cursor.y + 1).saturating_sub(height);
        if apart && height < page.rows.len() {
            page.rows.drain(..gone);
            self.cursor.y -= gone;
        }
        page.rows
            .resize(height, Row::new(columns, Color::default()));
        self.columns = columns;
        self.height = height;
        self.top = 0;
        self.bottom = height - 1;
        let known = self.tabs.len().min(columns);
        let mut next = tabs(columns);
        next[..known].copy_from_slice(&self.tabs[..known]);
        self.tabs = next;
        self.last = None;
        self.cursor.x = self.cursor.x.min(columns - 1);
        self.cursor.y = self.cursor.y.min(height - 1);
        self.cursor.full &= self.cursor.x == columns - 1;
    }

    fn flow(&mut self, columns: usize, height: usize, cursor: &mut Cursor) {
        let old = std::mem::take(&mut self.pages[0].rows);
        let (mut cells, mut prompt) = self.history.take_open();
        self.history.resize(columns, &mut self.pools);
        let mut lines: Vec<(Vec<Cell>, bool)> = Vec::new();
        let mut at = (0, 0);
        let last = old.len() - 1;
        for (y, row) in old.iter().enumerate() {
            if y == cursor.y {
                at = (
                    lines.len(),
                    cells.len() + cursor.x + usize::from(cursor.full),
                );
            }
            cells.extend_from_slice(row.own());
            prompt |= row.prompt;
            if !row.wrapped || y == last {
                lines.push((std::mem::take(&mut cells), std::mem::take(&mut prompt)));
            }
        }
        let used = |(cells, prompt): &(Vec<Cell>, bool)| !cells.is_empty() || *prompt;
        let filled = lines.last().is_some_and(used) || cursor.y == last;
        while lines.len() > at.0 + 1 && !lines.last().is_some_and(used) {
            lines.pop();
        }
        let mut rows = Vec::new();
        for (index, (cells, prompt)) in lines.iter().enumerate() {
            let begun = rows.len();
            fill_rows(cells, *prompt, columns, &mut rows);
            if index == at.0 {
                let mut parts = breaks(cells, columns).enumerate();
                let (row, from) = parts.by_ref().find(|(_, (_, to))| at.1 < *to).map_or_else(
                    || {
                        let last = breaks(cells, columns).enumerate().last();
                        last.map_or((0, 0), |(row, (from, _))| (row, from))
                    },
                    |(row, (from, _))| (row, from),
                );
                let x = at.1 - from;
                cursor.y = begun + row;
                cursor.full = x >= columns && cursor.full;
                cursor.x = x.min(columns - 1);
            }
        }
        if rows.len() > height {
            let gone = (rows.len() - height).min(cursor.y);
            for row in rows.drain(..gone) {
                self.history
                    .push(row.own(), row.wrapped, row.prompt, &self.pools);
            }
            cursor.y -= gone;
            rows.truncate(height);
        }
        while filled && rows.len() < height {
            let Some((cells, prompt)) = self.history.take_last(&mut self.pools) else {
                break;
            };
            let mut above = Vec::new();
            fill_rows(&cells, prompt, columns, &mut above);
            let kept = above.len().saturating_sub(height - rows.len());
            for row in above.drain(..kept) {
                self.history.push(row.own(), true, row.prompt, &self.pools);
            }
            cursor.y += above.len();
            above.append(&mut rows);
            rows = above;
        }
        rows.resize(height, Row::new(columns, Color::default()));
        self.pages[0].rows = rows;
    }
}

fn fill_rows(cells: &[Cell], prompt: bool, columns: usize, rows: &mut Vec<Row>) {
    let begun = rows.len();
    for (from, to) in breaks(cells, columns) {
        let mut row = Row {
            cells: Vec::with_capacity(columns),
            wrapped: to < cells.len(),
            prompt: prompt && rows.len() == begun,
        };
        row.cells.extend_from_slice(&cells[from..to]);
        let short = row.cells.len() < columns;
        row.cells.resize(columns, Cell::default());
        if short && row.wrapped {
            row.cells[columns - 1].pen.flags = SPACER;
        }
        rows.push(row);
    }
}

fn tabs(columns: usize) -> Vec<bool> {
    (0..columns).map(|x| x % TAB == 0).collect()
}

fn joined_color(rest: &[Option<u16>]) -> Option<[u16; 4]> {
    let value = |index: usize| rest.get(index).copied().flatten().unwrap_or(0);
    match (value(0), rest.len()) {
        (5, 2..) => Some([5, value(1), 0, 0]),
        (2, 4) => Some([2, value(1), value(2), value(3)]),
        (2, 5..) => Some([2, value(2), value(3), value(4)]),
        _ => None,
    }
}

fn read_color(words: &str) -> Option<[u8; 3]> {
    let part = |words: &str| {
        let value = u32::from_str_radix(words, 16).ok()?;
        let most = (1_u32 << (4 * words.len())) - 1;
        u8::try_from(value * 255 / most).ok()
    };
    let ready = |words: &str| !words.is_empty() && words.len() <= 4 && words.is_ascii();
    if let Some(words) = words.strip_prefix("rgb:") {
        let mut parts = words
            .split('/')
            .map(|words| part(words).filter(|_| ready(words)));
        let color = [parts.next()??, parts.next()??, parts.next()??];
        return parts.next().is_none().then_some(color);
    }
    let words = words.strip_prefix('#').filter(|words| words.is_ascii())?;
    let size = words.len() / 3;
    if !(1..=4).contains(&size) || words.len() != size * 3 {
        return None;
    }
    Some([
        part(&words[..size])?,
        part(&words[size..size * 2])?,
        part(&words[size * 2..])?,
    ])
}

fn clean(words: &str, most: usize) -> String {
    let letters = words.chars().filter(|letter| !letter.is_control());
    letters.take(most).collect()
}

fn drawn(letter: char) -> char {
    const LINES: &str = "◆▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·";
    match letter {
        '_' => ' ',
        '`'..='~' => {
            let index = letter as usize - '`' as usize;
            LINES.chars().nth(index).unwrap_or(letter)
        }
        _ => letter,
    }
}

impl Act for Term {
    fn print(&mut self, letter: char) {
        let letter = if self.cursor.lines[self.cursor.shift] {
            drawn(letter)
        } else {
            letter
        };
        self.put(letter);
    }

    fn print_plain(&mut self, letters: &[u8]) {
        if self.cursor.lines[self.cursor.shift] || self.modes.insert || !self.modes.wrap {
            for letter in letters {
                self.print(char::from(*letter));
            }
            return;
        }
        let pen = self.cursor.pen;
        let mut rest = letters;
        while !rest.is_empty() {
            self.wrap_for(1);
            let (x, y, columns) = (self.cursor.x, self.cursor.y, self.columns);
            let count = rest.len().min(columns - x);
            let (now, later) = rest.split_at(count);
            let row = self.row(y);
            row.split(x);
            row.split(x + count);
            for (cell, letter) in row.cells[x..x + count].iter_mut().zip(now) {
                *cell = Cell {
                    glyph: u32::from(*letter),
                    pen,
                };
            }
            self.last = Some((x + count - 1, y));
            self.letter = char::from(now[count - 1]);
            self.advance(count);
            rest = later;
        }
    }

    fn control(&mut self, byte: u8) {
        self.last = None;
        match byte {
            0x07 => self.tell(News::Bell),
            0x08 => {
                self.cursor.x = self.cursor.x.saturating_sub(1);
                self.cursor.full = false;
            }
            b'\t' => self.tab(1),
            0x0a..=0x0c => {
                self.line_feed();
                self.cursor.full = false;
                if self.modes.newline {
                    self.cursor.x = 0;
                }
            }
            b'\r' => self.go_to_column(0),
            0x0e => self.cursor.shift = 1,
            0x0f => self.cursor.shift = 0,
            _ => {}
        }
    }

    fn escape(&mut self, marks: &[u8], last: u8) {
        self.last = None;
        match (marks, last) {
            ([], b'7') => self.save_cursor(),
            ([], b'8') => self.restore_cursor(),
            ([], b'D') => self.line_feed(),
            ([], b'E') => {
                self.go_to_column(0);
                self.line_feed();
            }
            ([], b'H') => {
                let x = self.cursor.x;
                self.tabs[x] = true;
            }
            ([], b'M') => {
                if self.cursor.y == self.top {
                    self.scroll_down(self.top, 1);
                } else {
                    self.cursor.y = self.cursor.y.saturating_sub(1);
                }
                self.cursor.full = false;
            }
            ([], b'c') => self.reset(),
            ([], b'=') => self.modes.keypad = true,
            ([], b'>') => self.modes.keypad = false,
            ([b'('], kind) => self.cursor.lines[0] = kind == b'0',
            ([b')'], kind) => self.cursor.lines[1] = kind == b'0',
            ([b'#'], b'8') => {
                self.top = 0;
                self.bottom = self.height - 1;
                self.go(0, 0);
                for row in &mut self.page().rows {
                    row.cells.fill(Cell::letter('E', Pen::default()));
                    row.wrapped = false;
                }
            }
            _ => {}
        }
    }

    fn sequence(&mut self, params: &Params, marks: &[u8], last: u8) {
        if !matches!(last, b'm' | b'b') {
            self.last = None;
        }
        let count = params.at_least_one(0);
        let ground = self.cursor.pen.ground;
        let (x, y, columns) = (self.cursor.x, self.cursor.y, self.columns);
        let inside = (self.top..=self.bottom).contains(&y);
        match (marks, last) {
            ([], b'@') => {
                self.insert_cells(count);
                self.cursor.full = false;
            }
            ([], b'A' | b'k') => self.go_up(count),
            ([], b'B' | b'e') => self.go_down(count),
            ([], b'C' | b'a') => self.go_to_column(x + count),
            ([], b'D' | b'j') => self.go_to_column(x.saturating_sub(count)),
            ([], b'E') => {
                self.go_down(count);
                self.cursor.x = 0;
            }
            ([], b'F') => {
                self.go_up(count);
                self.cursor.x = 0;
            }
            ([], b'G' | b'`') => self.go_to_column(count - 1),
            ([], b'H' | b'f') => self.go(params.at_least_one(1) - 1, count - 1),
            ([], b'I') => self.tab(count),
            ([], b'J') | ([b'?'], b'J') => self.erase_display(params.get(0, 0)),
            ([], b'K') | ([b'?'], b'K') => self.erase_line(params.get(0, 0)),
            ([], b'L') if inside => {
                self.scroll_down(y, count);
                self.go_to_column(0);
            }
            ([], b'M') if inside => {
                self.delete_lines(y, count);
                self.go_to_column(0);
            }
            ([], b'P') => {
                self.delete_cells(count);
                self.cursor.full = false;
            }
            ([], b'S') => self.scroll_up(self.top, count),
            ([], b'T') if params.len() < 2 => self.scroll_down(self.top, count),
            ([], b'X') => {
                let to = (x + count).min(columns);
                self.row(y).erase(x, to, ground);
                self.cursor.full = false;
            }
            ([], b'Z') => self.tab_back(count),
            ([], b'b') => {
                if self.last.is_some() {
                    for _ in 0..count.min(columns * self.height) {
                        self.put(self.letter);
                    }
                }
            }
            ([], b'c') if params.get(0, 0) == 0 => self.answer("\x1b[?62;22;52c"),
            ([b'>'], b'c') if params.get(0, 0) == 0 => self.answer("\x1b[>1;1;0c"),
            ([b'='], b'c') if params.get(0, 0) == 0 => self.answer("\x1bP!|45555048\x1b\\"),
            ([], b'd') => self.go(x, count - 1),
            ([], b'g') => match params.get(0, 0) {
                0 => self.tabs[x] = false,
                3 => self.tabs.fill(false),
                _ => {}
            },
            ([], b'h' | b'l') => {
                for mode in params.groups().filter_map(|group| group[0]) {
                    match mode {
                        4 => self.modes.insert = last == b'h',
                        20 => self.modes.newline = last == b'h',
                        _ => {}
                    }
                }
            }
            ([b'?'], b'h' | b'l') => {
                for mode in params.groups().filter_map(|group| group[0]) {
                    self.mode(mode, last == b'h');
                }
            }
            ([b'?'], b's') => {
                for mode in params.groups().filter_map(|group| group[0]) {
                    if let Some(on) = self.is_on(mode) {
                        self.saved_modes.retain(|(known, _)| *known != mode);
                        self.saved_modes.push((mode, on));
                    }
                }
            }
            ([b'?'], b'r') => {
                for mode in params.groups().filter_map(|group| group[0]) {
                    let saved = self.saved_modes.iter().find(|(known, _)| *known == mode);
                    if let Some(&(_, on)) = saved {
                        self.mode(mode, on);
                    }
                }
            }
            ([], b'm') => self.style(params),
            ([b'>'], b'm') if params.get(0, 0) == 4 => {
                self.modes.other_keys = params.get(1, 0).min(2) as u8;
            }
            ([b'>'], b'n') if params.get(0, 0) == 4 => self.modes.other_keys = 0,
            ([], b'n') => self.report(params.get(0, 0), false),
            ([b'?'], b'n') => self.report(params.get(0, 0), true),
            ([b'!'], b'p') => self.reset_softly(),
            ([b'?', b'$'], b'p') => {
                let mode = params.get(0, 0);
                let state = match self.is_on(mode) {
                    Some(true) => 1,
                    Some(false) => 2,
                    None => 0,
                };
                self.answer(&format!("\x1b[?{mode};{state}$y"));
            }
            ([b'$'], b'p') => {
                let mode = params.get(0, 0);
                let state = match mode {
                    4 => 2 - u8::from(self.modes.insert),
                    20 => 2 - u8::from(self.modes.newline),
                    _ => 0,
                };
                self.answer(&format!("\x1b[{mode};{state}$y"));
            }
            ([b'>'], b'q') => self.answer(&format!("\x1bP>|{NAME}\x1b\\")),
            ([b' '], b'q') => {
                let kind = params.get(0, 0);
                self.shape = match kind {
                    1 | 2 => Shape::Block,
                    3 | 4 => Shape::Underline,
                    5 | 6 => Shape::Bar,
                    _ => self.usual,
                };
                self.modes.blinks = matches!(kind, 1 | 3 | 5);
            }
            ([], b'r') => {
                let top = count - 1;
                let bottom = usize::from(params.get(1, 0));
                let bottom = if bottom == 0 { self.height } else { bottom };
                let bottom = bottom.min(self.height) - 1;
                if top < bottom {
                    (self.top, self.bottom) = (top, bottom);
                    self.go(0, 0);
                }
            }
            ([], b's') => self.save_cursor(),
            ([], b'u') => self.restore_cursor(),
            ([], b't') => self.window(params),
            ([mark @ (b'>' | b'<' | b'=' | b'?')], b'u') => self.keyboard_flags(params, *mark),
            _ => {}
        }
    }

    fn command(&mut self, words: &[u8], _: bool) {
        let words = String::from_utf8_lossy(words);
        let (code, rest) = words.split_once(';').unwrap_or((&words, ""));
        match code {
            "0" | "2" => self.name(clean(rest, MOST_TITLE)),
            "4" => self.color_command(rest, 0),
            "7" => {
                let place = rest.strip_prefix("file://");
                let place = place.and_then(|rest| rest.find('/').map(|at| &rest[at..]));
                self.folder = place.and_then(percent);
            }
            "8" => {
                let (options, address) = rest.split_once(';').unwrap_or(("", ""));
                let fits = !address.is_empty()
                    && address.len() <= MOST_ADDRESS
                    && !address.contains(char::is_control);
                let name = options.split(':').find_map(|part| part.strip_prefix("id="));
                let link = fits.then(|| {
                    Rc::new(Link {
                        name: clean(name.unwrap_or_default(), MOST_TITLE),
                        address: address.into(),
                    })
                });
                self.dress(|extra| extra.link = link);
            }
            "9" if !rest.starts_with("4;") => self.note("", rest),
            "10" => self.color_command(rest, 256),
            "11" => self.color_command(rest, 257),
            "12" => self.color_command(rest, 258),
            "52" => {
                let (place, words) = rest.split_once(';').unwrap_or(("", ""));
                let words = base64(words).filter(|_| words != "?");
                if let Some(words) = words.and_then(|words| String::from_utf8(words).ok()) {
                    let primary = !place.contains('c') && place.contains(['p', 's']);
                    self.tell(News::Copy { words, primary });
                }
            }
            "104" if rest.is_empty() => (0..256).for_each(|slot| self.reset_color(slot)),
            "104" => {
                for slot in rest.split(';').filter_map(|slot| slot.parse().ok()) {
                    if slot < 256 {
                        self.reset_color(slot);
                    }
                }
            }
            "110" => self.reset_color(256),
            "111" => self.reset_color(257),
            "112" => self.reset_color(258),
            "133" if rest.starts_with('A') => {
                let y = self.cursor.y;
                self.row(y).prompt = true;
            }
            "133" if rest.starts_with('C') => {
                let mut parts = rest.split(';');
                let name = parts.find_map(|part| percent(part.strip_prefix("cmdline_url=")?));
                let name = clean(&name.unwrap_or_default(), MOST_TITLE);
                self.tell(News::Begun(name));
            }
            "133" if rest.starts_with('D') => {
                let result = rest.split(';').nth(1).and_then(|it| it.parse().ok());
                self.tell(News::Ended(result));
            }
            "777" => {
                if let Some(rest) = rest.strip_prefix("notify;") {
                    let (title, body) = rest.split_once(';').unwrap_or((rest, ""));
                    self.note(title, body);
                }
            }
            _ => {}
        }
    }

    fn device(&mut self, _: &Params, marks: &[u8], last: u8, words: &[u8]) {
        match (marks, last) {
            ([b'$'], b'q') => {
                let answer = match words {
                    b"m" => Some(format!("{}m", self.style_words())),
                    b"r" => Some(format!("{};{}r", self.top + 1, self.bottom + 1)),
                    b" q" => {
                        let kind = match self.shape {
                            Shape::Block => 2,
                            Shape::Underline => 4,
                            Shape::Bar => 6,
                        };
                        Some(format!("{} q", kind - u8::from(self.modes.blinks)))
                    }
                    _ => None,
                };
                match answer {
                    Some(answer) => self.answer(&format!("\x1bP1$r{answer}\x1b\\")),
                    None => self.answer("\x1bP0$r\x1b\\"),
                }
            }
            ([b'+'], b'q') => {
                for asked in words.split(|byte| *byte == b';').take(MOST_FLAGS) {
                    let asked = String::from_utf8_lossy(asked);
                    let name = from_hex(&asked).filter(|name| name.len() <= 32);
                    let known = name.and_then(|name| capability(&name));
                    match known {
                        Some(value) => {
                            let value = hex(value.as_bytes());
                            self.answer(&format!("\x1bP1+r{asked}={value}\x1b\\"));
                        }
                        None if asked.len() <= 64
                            && asked.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
                        {
                            self.answer(&format!("\x1bP0+r{asked}\x1b\\"));
                        }
                        None => {}
                    }
                }
            }
            _ => {}
        }
    }
}

impl Term {
    fn delete_lines(&mut self, y: usize, count: usize) {
        let (bottom, columns) = (self.bottom, self.columns);
        let count = count.min(bottom + 1 - y);
        let ground = self.cursor.pen.ground;
        let rows = &mut self.page().rows[y..=bottom];
        rows.rotate_left(count);
        let kept = rows.len() - count;
        for row in &mut rows[kept..] {
            row.clear(columns, ground);
        }
    }

    fn note(&mut self, title: &str, body: &str) {
        let (title, body) = (clean(title, MOST_TITLE), clean(body, MOST_NOTE));
        if !title.is_empty() || !body.is_empty() {
            self.tell(News::Note { title, body });
        }
    }
}

fn capability(name: &str) -> Option<&'static str> {
    Some(match name {
        "TN" | "name" => "xterm-256color",
        "Co" | "colors" => "256",
        "RGB" => "8/8/8",
        "Tc" | "Su" => "",
        "Smulx" => "\x1b[4:%p1%dm",
        "Setulc" => "\x1b[58:2::%p1%{65536}%/%d:%p1%{256}%/%{255}%&%d:%p1%{255}%&%d%;m",
        "setrgbf" => "\x1b[38:2:%p1%d:%p2%d:%p3%dm",
        "setrgbb" => "\x1b[48:2:%p1%d:%p2%d:%p3%dm",
        "Ms" => "\x1b]52;%p1%s;%p2%s\x07",
        "Ss" => "\x1b[%p1%d q",
        "Se" => "\x1b[2 q",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::Parser;

    const COLORS: Colors = Colors {
        ink: [240; 3],
        ground: [10; 3],
        cursor: [200, 100, 50],
        table: [[7; 3]; 256],
    };

    struct Desk {
        term: Term,
        parser: Parser,
    }

    impl Desk {
        fn new(columns: usize, height: usize) -> Self {
            Self {
                term: Term::new((columns, height), 1000, COLORS),
                parser: Parser::default(),
            }
        }

        fn feed(&mut self, words: &str) -> &mut Self {
            self.parser.feed(words.as_bytes(), &mut self.term);
            self
        }

        fn row(&self, y: usize) -> String {
            let mut words = String::new();
            for cell in &self.term.rows()[y].cells {
                cell.write(&self.term.pools.clusters, &mut words);
            }
            words.trim_end().into()
        }

        fn rows(&self) -> Vec<String> {
            (0..self.term.height).map(|y| self.row(y)).collect()
        }

        fn at(&self) -> (usize, usize) {
            (self.term.cursor.x, self.term.cursor.y)
        }

        fn answers(&mut self, words: &str) -> String {
            self.feed(words);
            String::from_utf8(std::mem::take(&mut self.term.answers)).unwrap()
        }

        fn all(&mut self) -> Vec<String> {
            let mut lines = Vec::new();
            let mut cells = Vec::new();
            for line in self.term.first_line()..self.term.end_line() {
                assert!(self.term.read(line, &mut cells), "{line}");
                let mut words = String::new();
                for cell in &cells {
                    cell.write(&self.term.pools.clusters, &mut words);
                }
                lines.push(words.trim_end().into());
            }
            while lines.last().is_some_and(String::is_empty) {
                lines.pop();
            }
            lines
        }

        fn check(&self) {
            let term = &self.term;
            assert!(term.cursor.x < term.columns && term.cursor.y < term.height);
            assert!(!term.cursor.full || term.cursor.x == term.columns - 1);
            assert!(term.top <= term.bottom && term.bottom < term.height);
            for page in &term.pages {
                assert_eq!(page.rows.len(), term.height);
                for row in &page.rows {
                    assert_eq!(row.cells.len(), term.columns);
                    for (x, cell) in row.cells.iter().enumerate() {
                        let last = x + 1 == term.columns;
                        if cell.has(WIDE) {
                            assert!(!last && row.cells[x + 1].has(SPACER));
                        }
                        if cell.has(SPACER) && !last {
                            assert!(x > 0 && row.cells[x - 1].has(WIDE));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn lines_wrap_only_when_something_follows() {
        let mut desk = Desk::new(5, 3);
        desk.feed("abcde");
        assert_eq!((desk.at(), desk.term.cursor.full), ((4, 0), true));
        desk.feed("\r\nx");
        assert_eq!(desk.rows(), ["abcde", "x", ""]);
        assert!(!desk.term.rows()[0].wrapped);
        desk.feed("\x1b[Habcdefg");
        assert_eq!(desk.rows(), ["abcde", "fg", ""]);
        assert!(desk.term.rows()[0].wrapped);
        desk.feed("\x1b[?7l\x1b[3;1H1234567");
        assert_eq!(desk.row(2), "12347");
    }

    #[test]
    fn wide_letters_take_two_cells() {
        let mut desk = Desk::new(5, 3);
        desk.feed("日本語");
        assert_eq!(desk.rows(), ["日本", "語", ""]);
        desk.check();
        desk.feed("\x1b[1;2Hx");
        assert_eq!(desk.row(0), " x本");
        desk.feed("\x1b[1;3Hy");
        assert_eq!(desk.row(0), " xy");
        desk.check();
        assert_eq!(desk.all(), [" xy 語"]);
    }

    #[test]
    fn letters_that_belong_together_share_a_cell() {
        let mut desk = Desk::new(20, 2);
        desk.feed("e\u{301}|👩\u{200d}🚀|👍🏽|🇮🇩|❤\u{fe0f}|");
        desk.check();
        assert_eq!(desk.row(0), "e\u{301}|👩\u{200d}🚀|👍🏽|🇮🇩|❤\u{fe0f}|");
        assert_eq!(desk.at(), (14, 0));
        desk.feed("\x1b[2;1H\u{301}a");
        assert_eq!(desk.row(1), "a");
    }

    #[test]
    fn regions_scroll_alone() {
        let mut desk = Desk::new(4, 5);
        desk.feed("1\r\n2\r\n3\r\n4\r\n5\x1b[2;4r\x1b[4;1H\n");
        assert_eq!(desk.rows(), ["1", "3", "4", "", "5"]);
        desk.feed("\x1b[2;1H\x1bM");
        assert_eq!(desk.rows(), ["1", "", "3", "4", "5"]);
        desk.feed("\x1b[3;1H\x1b[L");
        assert_eq!(desk.rows(), ["1", "", "", "3", "5"]);
        desk.feed("\x1b[2M");
        assert_eq!(desk.rows(), ["1", "", "", "", "5"]);
        assert_eq!(desk.term.history.rows(), 0);
        desk.feed("\x1b[5;1H\n\n");
        assert_eq!(desk.row(4), "5");
        desk.feed("\x1b[?6h\x1b[9;1Hx");
        assert_eq!(desk.row(3), "x");
        assert_eq!(desk.answers("\x1b[6n"), "\x1b[3;2R");
    }

    #[test]
    fn deleting_the_first_line_never_reaches_the_history() {
        let mut desk = Desk::new(4, 3);
        desk.feed("1\r\n2\r\n3\x1b[H\x1b[M");
        assert_eq!(desk.rows(), ["2", "3", ""]);
        assert_eq!(desk.term.history.rows(), 0);
        desk.feed("\x1b[S");
        assert_eq!(desk.all(), ["2", "3"]);
        assert_eq!(desk.term.history.rows(), 1);
    }

    #[test]
    fn editing_inside_a_line() {
        let mut desk = Desk::new(8, 1);
        desk.feed("abcdef\x1b[3G\x1b[2@");
        assert_eq!(desk.row(0), "ab  cdef");
        desk.feed("\x1b[2P");
        assert_eq!(desk.row(0), "abcdef");
        desk.feed("\x1b[X");
        assert_eq!(desk.row(0), "ab def");
        desk.feed("\x1b[4hXY\x1b[4l");
        assert_eq!(desk.row(0), "abXY def");
        desk.feed("\x1b[1K");
        assert_eq!(desk.row(0), "     def");
        desk.feed("\x1b[1Ga\x1b[4b");
        assert_eq!(desk.row(0), "aaaaadef");
        desk.feed("\x1b[1G日本\x1b[2G\x1b[K");
        desk.check();
        assert_eq!(desk.row(0), "");
    }

    #[test]
    fn styles_and_colors() {
        let mut desk = Desk::new(20, 2);
        let mut pen = |words: &str| {
            desk.feed(&format!("\x1b[m{words}"));
            let pen = desk.term.cursor.pen;
            let line = desk.term.pools.extras.get(u32::from(pen.extra)).line;
            (pen.ink.tint(), pen.ground.tint(), pen.flags, line.tint())
        };
        let none = Tint::Default;
        assert_eq!(
            pen("\x1b[1;38;5;200;48;2;1;2;3m"),
            (Tint::Index(200), Tint::Exact([1, 2, 3]), BOLD, none)
        );
        assert_eq!(
            pen("\x1b[38:2::1:2:3;48:5:7;3m"),
            (Tint::Exact([1, 2, 3]), Tint::Index(7), ITALIC, none)
        );
        assert_eq!(pen("\x1b[38:2:1:2:3m").0, Tint::Exact([1, 2, 3]));
        assert_eq!(
            pen("\x1b[4:3;58;2;9;8;7m"),
            (none, none, 3 << 8, Tint::Exact([9, 8, 7]))
        );
        assert_eq!(pen("\x1b[4;58:5:1m\x1b[4:0;59m"), (none, none, 0, none));
        assert_eq!(pen("\x1b[91;102m").0, Tint::Index(9));
        assert_eq!(pen("\x1b[38;2;300;1;1;1m").2, BOLD);
        assert_eq!(pen("\x1b[1;2;7m\x1b[22m").2, REVERSE);
        assert_eq!(
            desk.answers("\x1b[0;1;31m\x1bP$qm\x1b\\"),
            "\x1bP1$r0;1;31m\x1b\\"
        );
        desk.feed("\x1b[44m\x1b[2J");
        assert_eq!(desk.term.rows()[1].cells[3].pen.ground, Color::index(4));
    }

    #[test]
    fn links_live_in_cells_and_in_the_history() {
        let mut desk = Desk::new(20, 2);
        desk.feed("\x1b]8;id=a;https://example.org\x1b\\here\x1b[m\x1b]8;;\x1b\\ no\r\n\r\n");
        let mut cells = Vec::new();
        assert!(desk.term.read(0, &mut cells));
        let link = |cell: &Cell| {
            let extra = desk.term.pools.extras.get(u32::from(cell.pen.extra));
            extra.link.as_ref().map(|link| link.address.clone())
        };
        assert_eq!(link(&cells[0]).as_deref(), Some("https://example.org"));
        assert_eq!(link(&cells[5]), None);
        assert_eq!(desk.term.history.lines(), 1);
    }

    #[test]
    fn the_other_screen_leaves_everything_as_it_was() {
        let mut desk = Desk::new(10, 3);
        desk.feed("one\r\ntwo\x1b[?1049h");
        assert_eq!(desk.rows(), ["", "", ""]);
        desk.feed("\x1b[Hfull\r\n\n\n\n\n\x1b[>1u");
        assert_eq!((desk.term.history.rows(), desk.term.keyboard()), (0, 1));
        desk.feed("\x1b[?1049l");
        assert_eq!(desk.rows(), ["one", "two", ""]);
        assert_eq!((desk.at(), desk.term.keyboard()), ((3, 1), 0));
    }

    #[test]
    fn questions_are_answered() {
        let mut desk = Desk::new(80, 24);
        let pairs = [
            ("\x1b[c", "\x1b[?62;22;52c"),
            ("\x1b[5n", "\x1b[0n"),
            ("\x1b[3;4H\x1b[6n", "\x1b[3;4R"),
            ("\x1b[?2026$p", "\x1b[?2026;2$y"),
            ("\x1b[?2026h\x1b[?2026$p", "\x1b[?2026;1$y"),
            ("\x1b[?4242$p", "\x1b[?4242;0$y"),
            ("\x1b[?u", "\x1b[?0u"),
            ("\x1b[>5u\x1b[?u", "\x1b[?5u"),
            ("\x1b[=2;2u\x1b[?u", "\x1b[?7u"),
            ("\x1b[<u\x1b[?u", "\x1b[?0u"),
            ("\x1b]11;?\x07", "\x1b]11;rgb:0a0a/0a0a/0a0a\x1b\\"),
            ("\x1b]4;1;?\x07", "\x1b]4;1;rgb:0707/0707/0707\x1b\\"),
            (
                "\x1bP+q544e;5a5a\x1b\\",
                "\x1bP1+r544e=787465726d2d323536636f6c6f72\x1b\\\x1bP0+r5a5a\x1b\\",
            ),
            ("\x1bP+qecho hello;5a5a\x1b\\", "\x1bP0+r5a5a\x1b\\"),
            ("\x1b[4 q\x1bP$q q\x1b\\", "\x1bP1$r4 q\x1b\\"),
            ("\x1b[18t", "\x1b[8;24;80t"),
            ("\x1b[?996n", "\x1b[?997;1n"),
            ("\x1b]52;c;?\x07", ""),
        ];
        for (asked, wanted) in pairs {
            assert_eq!(desk.answers(asked), wanted, "{asked:?}");
        }
        assert!(desk.answers("\x1b[>q").starts_with("\x1bP>|euphony-core "));
    }

    #[test]
    fn colors_of_a_program_survive_a_new_theme() {
        let mut desk = Desk::new(4, 1);
        desk.feed("\x1b]4;1;#ff0000;2;rgb:0/f/0\x07\x1b]10;#123456\x07\x1b[?2031h");
        assert_eq!(desk.term.colors.table[1], [255, 0, 0]);
        assert_eq!(desk.term.colors.table[2], [0, 255, 0]);
        let light = Colors {
            ink: [0; 3],
            ground: [255; 3],
            ..COLORS
        };
        desk.term.wear(light);
        assert_eq!(desk.term.colors.ink, [0x12, 0x34, 0x56]);
        assert_eq!(desk.term.colors.ground, [255; 3]);
        assert_eq!(desk.answers(""), "\x1b[?997;2n");
        desk.feed("\x1b]110\x07\x1b]104\x07");
        assert_eq!(desk.term.colors, light);
    }

    #[test]
    fn news_for_the_window() {
        let mut desk = Desk::new(20, 2);
        desk.feed("\x1b]2;one\x07\x1b]0;two\nx\x07\x07\x07");
        desk.feed("\x1b]52;c;aGk=\x07\x1b]777;notify;Done;all good\x07\x1b]9;4;1;50\x07");
        desk.feed("\x1b]7;file://host/home/a%20b\x07");
        let note = News::Note {
            title: "Done".into(),
            body: "all good".into(),
        };
        let copy = News::Copy {
            words: "hi".into(),
            primary: false,
        };
        let news = [News::Title("twox".into()), News::Bell, copy, note];
        assert_eq!(desk.term.news, news);
        assert_eq!(desk.term.folder.as_deref(), Some("/home/a b"));
        desk.term.news.clear();
        desk.feed("\x1b]133;C;cmdline_url=cargo%20build\x07\x1b]133;D;101\x07");
        desk.feed("\x1b]133;C\x07\x1b]133;D\x07");
        let begun = |name: &str| News::Begun(name.into());
        let ended = News::Ended;
        let news = [
            begun("cargo build"),
            ended(Some(101)),
            begun(""),
            ended(None),
        ];
        assert_eq!(std::mem::take(&mut desk.term.news), news);
        desk.feed("\x1b[22t\x1b]2;three\x07\x1b[23t");
        assert_eq!(desk.term.title, "twox");
        desk.feed(&format!("\x1b]2;{}\x07", "é".repeat(5000)));
        assert_eq!(desk.term.title.chars().count(), MOST_TITLE);
    }

    #[test]
    fn lines_flow_with_the_width() {
        let mut desk = Desk::new(10, 4);
        desk.feed("0123456789abcdef\r\nshort\r\n$ ");
        desk.term.resize(5, 4);
        desk.check();
        assert_eq!(desk.rows(), ["abcde", "f", "short", "$"]);
        assert_eq!(desk.at(), (2, 3));
        assert_eq!(desk.all(), ["0123456789abcdef", "short", "$"]);
        desk.term.resize(20, 4);
        desk.check();
        assert_eq!(desk.rows(), ["0123456789abcdef", "short", "$", ""]);
        assert_eq!((desk.at(), desk.term.history.rows()), ((2, 2), 0));
    }

    #[test]
    fn a_taller_window_brings_lines_back() {
        let mut desk = Desk::new(10, 3);
        desk.feed("1\r\n2\r\n3\r\n4\r\n5");
        desk.term.resize(10, 5);
        assert_eq!(desk.rows(), ["1", "2", "3", "4", "5"]);
        assert_eq!(desk.at(), (1, 4));
        desk.term.resize(10, 2);
        assert_eq!(desk.rows(), ["4", "5"]);
        desk.feed("\x1b[H\x1b[2J$");
        desk.term.resize(10, 4);
        assert_eq!(desk.rows(), ["$", "", "", ""]);
        assert_eq!(desk.all(), ["1", "2", "3", "$"]);
    }

    #[test]
    fn a_line_keeps_its_name_while_it_leaves_the_screen() {
        let mut desk = Desk::new(6, 3);
        desk.feed("first\r\n0123456789\r\nlast");
        assert_eq!(desk.term.place(0), (1, 0));
        assert_eq!(desk.term.place(1), (1, 6));
        desk.feed("\r\nmore");
        assert_eq!(desk.term.place(0), (1, 6));
        assert_eq!(desk.term.place(1), (2, 0));
        let mut cells = Vec::new();
        assert!(desk.term.read(1, &mut cells));
        assert_eq!(cells.len(), 10);
        desk.term.resize(3, 3);
        assert_eq!(desk.all(), ["first", "0123456789", "last", "more"]);
        assert_eq!(desk.term.place(2), (3, 3));
    }

    #[test]
    fn many_colors_and_clusters_are_swept() {
        let mut desk = Desk::new(20, 4);
        for number in 0..70_000_u32 {
            let [_, r, g, b] = number.to_be_bytes();
            desk.feed(&format!("\x1b[4;58;2;{r};{g};{b}mx\x1b[m"));
        }
        assert!(desk.term.pools.extras.len() <= MOST_EXTRAS);
        let last = desk.term.rows()[3].cells[0];
        let extra = desk.term.pools.extras.get(u32::from(last.pen.extra));
        assert_ne!(extra.line, Color::default());
        for number in 0..9000 {
            let one = char::from_u32(0x4e00 + number).unwrap();
            desk.feed(&format!("{one}\u{301}\u{302}"));
        }
        assert!(desk.term.pools.clusters.len() < 9000);
        let words = desk.rows().concat();
        assert!(words.ends_with("\u{301}\u{302}"));
    }

    fn random(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    #[test]
    fn nothing_that_comes_in_can_break_it() {
        const PIECES: &[&str] = &[
            "\x1b[",
            "\x1b]",
            "\x1bP",
            "\x1b",
            ";",
            ":",
            "?",
            ">",
            "<",
            "=",
            "$",
            " ",
            "!",
            "m",
            "h",
            "l",
            "H",
            "J",
            "K",
            "L",
            "M",
            "P",
            "@",
            "X",
            "S",
            "T",
            "r",
            "A",
            "B",
            "C",
            "D",
            "b",
            "u",
            "t",
            "q",
            "p",
            "n",
            "c",
            "8;;a\x07",
            "52;c;aGk=\x07",
            "4;1;?\x07",
            "38",
            "48",
            "2",
            "5",
            "7",
            "9",
            "25",
            "47",
            "1049",
            "2026",
            "0",
            "1",
            "999",
            "65535",
            "\r",
            "\n",
            "\t",
            "\x08",
            "\x07",
            "\x1b\\",
            "a",
            "text",
            "日",
            "🎉",
            "\u{200d}",
            "\u{301}",
            "\u{fe0f}",
            "🇮",
            "\x1b7",
            "\x1b8",
            "\x1bM",
            "\x1bc",
            "\x1b(0",
            "\x1b(B",
            "\x0e",
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15;
        for round in 0..60 {
            let mut desk = Desk::new(1 + round % 23, 1 + round % 9);
            for step in 0..3000 {
                let dice = random(&mut seed);
                match dice % 16 {
                    0 => {
                        let bytes: Vec<u8> = (0..32).map(|_| random(&mut seed) as u8).collect();
                        desk.parser.feed(&bytes, &mut desk.term);
                    }
                    1 if step % 7 == 0 => {
                        let columns = random(&mut seed) as usize % 40;
                        desk.term.resize(columns, random(&mut seed) as usize % 12);
                        desk.check();
                    }
                    _ => {
                        let piece = PIECES[(dice >> 8) as usize % PIECES.len()];
                        desk.parser.feed(piece.as_bytes(), &mut desk.term);
                    }
                }
                desk.term.answers.clear();
                desk.term.news.clear();
                if step % 50 == 0 {
                    desk.check();
                    desk.all();
                }
            }
            desk.check();
        }
    }

    #[test]
    fn text_survives_every_width() {
        let mut seed = 77;
        let mut desk = Desk::new(20, 6);
        let mut words = String::new();
        for _ in 0..60 {
            for _ in 0..random(&mut seed) % 60 {
                let letters = ["a", "b", "日", "c d", "🎉", "e\u{301}"];
                words.push_str(letters[random(&mut seed) as usize % 6]);
            }
            words.push_str("|\r\n");
        }
        desk.feed(&words);
        let before = desk.all();
        assert_eq!(before, words.trim_end().split("\r\n").collect::<Vec<_>>());
        for _ in 0..300 {
            let columns = 2 + random(&mut seed) as usize % 60;
            desk.term
                .resize(columns, 1 + random(&mut seed) as usize % 30);
            desk.check();
            assert_eq!(desk.all(), before);
            let rows = desk.term.history.rows();
            assert_eq!(desk.term.history.find_row(rows), None);
        }
    }
}
