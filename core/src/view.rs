use std::{
    cell::RefCell,
    ffi::OsString,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use euphony_ui::{
    app::{App, Button, Hand, Key, Mods, Phase, Point, Stroke, Turn, Waker},
    clip::{Errand, Piece, TEXT},
    clock::elapsed_label,
    config::TWICE_REACH,
    notes,
    question::Question,
    scroll::Scroll,
    sheet::Sheet,
    spring::{Ramp, Spring},
    text::{Align, Text, Weight},
    theme::{Theme, theme},
    widgets::{holds, lift, style},
};
use smithay_client_toolkit::seat::keyboard::Keysym;

use crate::{
    brush::{Brush, Caret, Line, Tone},
    cell::{SPACER, WIDE},
    choice::{Choice, Kind, Spot},
    config::{
        BAR_LEAST, BAR_WIDTH, BELL_SECONDS, BELL_SHARE, FIND_CARD, FIND_GAP, FONT_SIZES,
        HELD_AT_MOST, HISTORY_LINES, LONG_COMMAND, MARGIN, MOST_PASTED, PULL_SPEED,
        SIZE_TOLD_AFTER, TWICE_WITHIN, WHEEL_ROWS,
    },
    find::Find,
    history::breaks,
    keys::{Press, encode, mouse},
    links,
    look::colors,
    panel::Panel,
    parser::Parser,
    pty::Size,
    session::{Session, launch},
    settings::{self, Choices},
    term::{Colors, Mouse, MouseWords, News, Term},
};

pub const ID: &str = "euphony-core";
pub const NAME: &str = "Core";
const HOLD_ENDS: &[u8] = b"\x1b[?2026l";
const HOLD_BEGINS: &[u8] = b"\x1b[?2026h";
const PASTE_ENDS: &str = "\x1b[201~";
const STOPPED: i32 = 130;

#[derive(Default)]
pub struct Start {
    pub words: Vec<OsString>,
    pub folder: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
enum Wish {
    Open(String),
    Tell { title: String, body: String },
    Window(Vec<OsString>),
}

struct Click {
    time: Instant,
    at: Point,
    count: usize,
}

struct Anchor {
    apart: bool,
    end: bool,
    rows: usize,
    top: usize,
    spot: Option<Spot>,
}

pub struct View {
    start: Start,
    wake: Waker,
    failed: Arc<AtomicBool>,
    session: Option<Session>,
    parser: Parser,
    term: Term,
    brush: RefCell<Brush>,
    bytes: Vec<u8>,
    size: (f32, f32),
    font: f32,
    untold: Option<f32>,
    scroll: Scroll,
    lines: Vec<Line>,
    used: usize,
    top: f32,
    page: u64,
    held: f32,
    active: bool,
    awake: Spring,
    bell: Ramp,
    bar: Spring,
    mods: Mods,
    pointer: Option<Point>,
    program_button: Option<u8>,
    told_cell: Option<(usize, usize)>,
    wheel: f32,
    click: Option<Click>,
    choice: Option<Choice>,
    choosing: bool,
    chosen_words: String,
    link: Option<(Spot, usize, String)>,
    pressed_link: Option<String>,
    find: Option<Find>,
    find_open: Spring,
    question: Option<Question>,
    choices: Choices,
    remembers: bool,
    lively: Spring,
    dye: Option<(Theme, f32, Colors)>,
    task: Option<(String, Instant)>,
    panel: Option<Panel>,
    pressed_keys: Vec<u32>,
    errands: Vec<Errand>,
    wishes: Vec<Wish>,
    title: Option<String>,
    closed: bool,
}

fn position(bytes: &[u8], sought: &[u8]) -> Option<usize> {
    let mut end = bytes.len();
    loop {
        let at = bytes[..end].iter().rposition(|byte| *byte == sought[0])?;
        if bytes[at..].starts_with(sought) {
            return Some(at);
        }
        end = at;
    }
}

impl View {
    pub fn new(start: Start, brush: Brush, wake: Waker, failed: Arc<AtomicBool>) -> Self {
        let mut term = Term::new((80, 24), HISTORY_LINES, colors(&theme(), 0.0));
        term.title = NAME.into();
        let mut bell = Ramp::new(BELL_SECONDS.1);
        bell.head_to(0.0, BELL_SECONDS.1);
        let choices = Choices::default();
        let mut lively = Spring::default();
        lively.jump(f32::from(choices.lively) / 100.0);
        Self {
            start,
            wake,
            failed,
            session: None,
            parser: Parser::default(),
            term,
            brush: RefCell::new(brush),
            bytes: Vec::new(),
            size: (0.0, 0.0),
            font: choices.size,
            untold: None,
            scroll: Scroll::default(),
            lines: Vec::new(),
            used: 0,
            top: 0.0,
            page: 0,
            held: 0.0,
            active: false,
            awake: Spring::default(),
            bell,
            bar: Spring::default(),
            mods: Mods::default(),
            pointer: None,
            program_button: None,
            told_cell: None,
            wheel: 0.0,
            click: None,
            choice: None,
            choosing: false,
            chosen_words: String::new(),
            link: None,
            pressed_link: None,
            find: None,
            find_open: Spring::default(),
            question: None,
            choices,
            remembers: false,
            lively,
            dye: None,
            task: None,
            panel: None,
            pressed_keys: Vec::new(),
            errands: Vec::new(),
            wishes: Vec::new(),
            title: None,
            closed: false,
        }
    }

    pub fn remembering(mut self, choices: Choices) -> Self {
        self.font = choices.size;
        self.term.prefer(choices.shape);
        self.lively.jump(f32::from(choices.lively) / 100.0);
        self.choices = choices;
        self.remembers = true;
        self
    }

    pub fn term(&self) -> &Term {
        &self.term
    }

    pub fn is_running(&self) -> bool {
        self.session.is_some()
    }

    fn cell(&self) -> (f32, f32) {
        let (width, height) = self.brush.borrow().cell();
        (width as f32, height as f32)
    }

    fn room(&self) -> f32 {
        self.term.height as f32 * self.cell().1
    }

    fn old_rows(&self) -> usize {
        if self.term.is_apart() {
            0
        } else {
            self.term.history.rows()
        }
    }

    fn content(&self) -> f32 {
        (self.old_rows() + self.term.height) as f32 * self.cell().1
    }

    fn pty_size(&self) -> Size {
        let (width, height) = self.brush.borrow().cell();
        let small = |value: usize| u16::try_from(value).unwrap_or(u16::MAX);
        Size {
            rows: small(self.term.height),
            columns: small(self.term.columns),
            width: small(self.term.columns * width as usize),
            height: small(self.term.height * height as usize),
        }
    }

    fn anchor(&self) -> Anchor {
        let end = self.scroll.at_end();
        let top = (self.scroll.offset() / self.cell().1) as usize;
        let spot = if end || self.term.is_apart() {
            None
        } else {
            let columns = self.term.columns;
            let found = self.term.history.find_row(top);
            found.map(|(line, row)| Spot {
                line,
                at: row * columns,
            })
        };
        Anchor {
            apart: self.term.is_apart(),
            end,
            rows: self.old_rows(),
            top,
            spot,
        }
    }

    fn rest_on(&mut self, anchor: &Anchor) {
        let tall = self.cell().1;
        let (content, room) = (self.content(), self.room());
        let rows = self.old_rows();
        if anchor.apart != self.term.is_apart() {
            self.scroll.fit(content, room);
            self.scroll.leap(f32::MAX);
            self.choice = None;
            return;
        }
        let moved = match anchor.spot {
            _ if anchor.end => rows as f32 - anchor.rows as f32,
            Some(spot) => {
                let line = spot.line.max(self.term.history.first());
                let row = self.term.history.row_of(line) + spot.at / self.term.columns;
                row as f32 - anchor.top as f32
            }
            None => 0.0,
        };
        self.scroll.keep(content, room, moved * tall);
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        let mut rest = bytes;
        if let Some(at) = position(bytes, HOLD_ENDS)
            && position(&bytes[at..], HOLD_BEGINS).is_some()
        {
            let (done, more) = bytes.split_at(at + HOLD_ENDS.len());
            self.take_in(done);
            self.capture();
            rest = more;
        }
        self.take_in(rest);
        if !self.term.modes.held {
            self.held = 0.0;
        }
        let answers = std::mem::take(&mut self.term.answers);
        self.send(answers);
        for news in std::mem::take(&mut self.term.news) {
            self.hear(news);
        }
        self.check_choice();
    }

    fn take_in(&mut self, bytes: &[u8]) {
        let anchor = self.anchor();
        self.parser.feed(bytes, &mut self.term);
        self.rest_on(&anchor);
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Title(title) => {
                let named = !title.trim().is_empty();
                self.title = Some(if named { title } else { NAME.into() });
            }
            News::Bell => {
                if self.bell.settled() {
                    self.bell.head_to(1.0, BELL_SECONDS.0);
                }
            }
            News::Copy { words, primary } => self.errands.push(if primary {
                Errand::OfferChosen(words)
            } else {
                Errand::Offer(vec![(TEXT[0], words)])
            }),
            News::Note { title, body } if !self.active => {
                self.wishes.push(Wish::Tell { title, body });
            }
            News::Note { .. } => {}
            News::Begun(name) => self.task = Some((name, Instant::now())),
            News::Ended(result) => {
                if let Some((name, begun)) = self.task.take() {
                    self.finish(&name, begun.elapsed(), result);
                }
            }
        }
    }

    fn finish(&mut self, name: &str, took: Duration, result: Option<i32>) {
        let wanted = self.choices.tells && !self.active && result != Some(STOPPED);
        if !wanted || took < LONG_COMMAND {
            return;
        }
        let name = if name.is_empty() { "A command" } else { name };
        let ended = match result {
            Some(1..) => "failed",
            _ => "is done",
        };
        self.wishes.push(Wish::Tell {
            title: format!("{name} {ended}"),
            body: format!("It took {}", elapsed_label(took)),
        });
    }

    fn check_choice(&mut self) {
        let Some(choice) = self.choice.filter(|_| !self.choosing) else {
            return;
        };
        let live = choice.range().0.line >= self.term.history.end();
        let gone = choice.range().1.line < self.term.first_line();
        if gone || live && choice.words(&mut self.term) != self.chosen_words {
            self.choice = None;
        }
    }

    fn send(&self, bytes: Vec<u8>) {
        if let Some(session) = &self.session {
            session.write(bytes);
        }
    }

    fn fit(&mut self) {
        let (across, down) = self.cell();
        let count = |room: f32, one: f32| ((room - MARGIN * 2.0) / one).max(1.0) as usize;
        let columns = count(self.size.0, across).max(2);
        let height = count(self.size.1, down);
        self.term.cell = (across as usize, down as usize);
        if (columns, height) != (self.term.columns, self.term.height) {
            let anchor = self.anchor();
            self.term.resize(columns, height);
            self.rest_on(&anchor);
            self.choice = self.choice.filter(|choice| choice.kind != Kind::Block);
            self.untold = self.session.is_some().then_some(0.0);
        }
        self.scroll.fit(self.content(), self.room());
    }

    fn begin(&mut self) {
        if self.session.is_some() || self.closed {
            return;
        }
        let folder = self.start.folder.as_deref();
        match Session::open(&self.start.words, folder, self.pty_size(), &self.wake) {
            Ok(session) => self.session = Some(session),
            Err(error) => {
                eprintln!("cannot start the shell: {error}");
                self.failed.store(true, Ordering::Relaxed);
                self.closed = true;
            }
        }
    }

    fn grow(&mut self, size: f32) {
        let size = size.clamp(FONT_SIZES.0, FONT_SIZES.1);
        if size != self.font {
            self.font = size;
            self.dress_letters(|brush| brush.resize(size));
        }
    }

    fn dress_letters(&mut self, change: impl FnOnce(&mut Brush)) {
        let tall = self.cell().1;
        change(self.brush.get_mut());
        let share = self.cell().1 / tall;
        let goal = self.scroll.goal() * share;
        self.scroll.fit(self.content(), self.room());
        self.scroll.leap(goal);
        self.fit();
    }

    fn adopt(&mut self, choices: Choices) {
        if choices.font != self.choices.font
            && let Some(brush) = Brush::open(choices.font.as_ref(), self.font)
        {
            self.dress_letters(|old| *old = brush);
        }
        if choices.size != self.choices.size {
            self.grow(choices.size);
        }
        self.term.prefer(choices.shape);
        self.lively.set_target(f32::from(choices.lively) / 100.0);
        self.choices = choices;
    }

    fn heed_panel(&mut self) {
        let Some(panel) = &mut self.panel else {
            return;
        };
        let (choices, font) = (panel.choices.clone(), panel.font);
        let save = !panel.is_held() && panel.take_unsaved() && self.remembers;
        if choices != self.choices {
            self.adopt(choices);
        }
        self.grow(font);
        let saved = save.then(|| self.choices.save());
        if let Some(panel) = &mut self.panel {
            panel.wears(self.brush.get_mut().name());
            if let Some(saved) = saved {
                panel.tell(saved.err().map(|error| format!("Not saved: {error}")));
            }
        }
    }

    fn turn_panel(&mut self) {
        match &mut self.panel {
            Some(panel) if panel.is_open() => panel.close(),
            _ => {
                self.close_find();
                let name = self.brush.get_mut().name();
                let panel = Panel::new(self.choices.clone(), self.font, name, &self.wake);
                self.panel = Some(panel);
            }
        }
    }

    fn open_panel(&mut self) -> Option<&mut Panel> {
        self.panel.as_mut().filter(|panel| panel.is_open())
    }

    fn paint(&mut self) -> Colors {
        let wanted = (theme(), self.lively.value);
        match self.dye {
            Some((theme, lively, colors)) if (theme, lively) == wanted => colors,
            _ => {
                let colors = colors(&wanted.0, wanted.1);
                self.dye = Some((wanted.0, wanted.1, colors));
                colors
            }
        }
    }

    fn capture(&mut self) {
        let tall = self.cell().1;
        let columns = self.term.columns;
        let offset = self.scroll.offset();
        let first = (offset / tall) as usize;
        self.top = (first as f32 * tall - offset).round();
        let wanted = self.term.height + usize::from(self.top < 0.0);
        let old = self.old_rows();
        let mut lines = std::mem::take(&mut self.lines);
        let mut used = 0;
        let mut add = |cells: &[_], start: Spot, ends: bool, caret: Option<Caret>| {
            if used == lines.len() {
                lines.push(Line::default());
            }
            let line = &mut lines[used];
            line.cells.clear();
            line.cells.extend_from_slice(cells);
            (line.start, line.ends, line.caret) = (start, ends, caret);
            used += 1;
            used < wanted
        };
        let mut more = true;
        if first < old
            && let Some((mut line, mut skipped)) = self.term.history.find_row(first)
        {
            let mut cells = Vec::new();
            let end = self.term.history.end();
            let pools = &mut self.term.pools;
            while more && self.term.history.read(line, pools, &mut cells) {
                for (from, to) in breaks(&cells, columns).skip(skipped) {
                    let start = Spot { line, at: from };
                    let ends = to == cells.len() && line < end;
                    more = add(&cells[from..to], start, ends, None);
                    if !more {
                        break;
                    }
                }
                skipped = 0;
                line += 1;
            }
        }
        let begun = first.saturating_sub(old);
        let caret = Caret {
            at: self.term.cursor.x.min(columns - 1),
            shape: self.term.shape,
        };
        let shown = self.term.modes.shown.then_some(self.term.cursor.y);
        for (y, row) in self.term.rows().iter().enumerate().skip(begun) {
            if !more {
                break;
            }
            let (line, at) = self.term.place(y);
            let caret = (shown == Some(y)).then_some(caret);
            more = add(&row.cells, Spot { line, at }, !row.wrapped, caret);
        }
        self.lines = lines;
        self.used = used;
    }

    fn dress(&mut self) {
        let mut hasher = DefaultHasher::new();
        let name = self.brush.get_mut().name();
        (name, self.font.to_bits(), &self.term.colors).hash(&mut hasher);
        self.page = hasher.finish();
        let tone = Tone {
            colors: &self.term.colors,
            pools: &self.term.pools,
            awake: self.awake.value.clamp(0.0, 1.0),
        };
        let columns = self.term.columns;
        for line in &mut self.lines[..self.used] {
            let length = line.cells.len();
            let ends = line.ends.then_some(columns);
            let chosen = self.choice.filter(|choice| !choice.is_empty());
            line.chosen = chosen.and_then(|choice| choice.on_row(line.start, length, ends));
            line.found.clear();
            if let Some(find) = self.find.as_ref().filter(|find| find.field.is_open()) {
                line.found.extend(find.on_row(line.start, length));
            }
            let link = self.link.as_ref();
            let link = link.filter(|(spot, ..)| spot.line == line.start.line);
            line.link = link.and_then(|(spot, end, _)| {
                let from = spot.at.saturating_sub(line.start.at);
                let to = end.saturating_sub(line.start.at).min(length);
                (from < to).then_some((from, to))
            });
            line.seal(&tone, self.page);
        }
    }

    fn row_at(&self, y: f32) -> usize {
        let row = (y - MARGIN - self.top) / self.cell().1;
        (row.max(0.0) as usize).min(self.used.saturating_sub(1))
    }

    fn spot_at(&self, (x, y): Point, between: bool) -> Option<(Spot, usize)> {
        let line = self.lines[..self.used].get(self.row_at(y))?;
        let place = ((x - MARGIN) / self.cell().0).max(0.0);
        let place = if between { place.round() } else { place } as usize;
        let column = place.min(self.term.columns - usize::from(!between));
        let split = between && column > 0 && {
            let half = line.cells.get(column);
            let before = line.cells.get(column - 1);
            half.is_some_and(|cell| cell.has(SPACER)) && before.is_some_and(|cell| cell.has(WIDE))
        };
        let column = column + usize::from(split);
        let at = line.start.at + column;
        Some((Spot { at, ..line.start }, column))
    }

    fn screen_cell(&self, (x, y): Point) -> ((usize, usize), (usize, usize)) {
        let (across, down) = self.cell();
        let (x, y) = ((x - MARGIN).max(0.0), (y - MARGIN).max(0.0));
        let column = ((x / across) as usize).min(self.term.columns - 1);
        let row = ((y / down) as usize).min(self.term.height - 1);
        let edge = |value: f32, count: usize, one: f32| (value as usize).min(count * one as usize);
        let pixels = (
            edge(x, self.term.columns, across) + 1,
            edge(y, self.term.height, down) + 1,
        );
        ((column, row), pixels)
    }

    fn program_mouse(&self, mods: Mods) -> bool {
        self.term.modes.mouse != Mouse::Off && !mods.shift
    }

    fn tell_mouse(&mut self, press: Press, at: Point, mods: Mods) {
        let (cell, pixels) = self.screen_cell(at);
        let bytes = mouse(press, cell, pixels, mods, &self.term.modes);
        self.send(bytes);
    }

    fn drag_to(&mut self, at: Point) {
        let Some(mut choice) = self.choice else {
            return;
        };
        let between = choice.kind != Kind::Words;
        if let Some((spot, column)) = self.spot_at(at, between) {
            choice.reach(&mut self.term, spot, column);
            self.choice = Some(choice);
        }
    }

    fn choose(&mut self, at: Point, mods: Mods) {
        let now = Instant::now();
        let again = self.click.take().filter(|click| {
            let near = (at.0 - click.at.0).hypot(at.1 - click.at.1) <= TWICE_REACH;
            near && now.duration_since(click.time) <= TWICE_WITHIN
        });
        let count = again.map_or(1, |click| click.count % 3 + 1);
        self.click = Some(Click {
            time: now,
            at,
            count,
        });
        let kind = match count {
            1 if mods.control => Kind::Block,
            1 => Kind::Letters,
            2 => Kind::Words,
            _ => Kind::Lines,
        };
        if let Some((spot, column)) = self.spot_at(at, count == 1) {
            self.choice = Some(Choice::new(kind, &mut self.term, spot, column));
            self.choosing = true;
        }
    }

    fn end_choosing(&mut self) {
        self.choosing = false;
        self.choice = self.choice.filter(|choice| !choice.is_empty());
        if let Some(choice) = self.choice {
            self.chosen_words = choice.words(&mut self.term);
            if !self.chosen_words.is_empty() {
                let words = self.chosen_words.clone();
                self.errands.push(Errand::OfferChosen(words));
            }
        }
    }

    fn copy(&mut self) {
        if let Some(choice) = self.choice {
            let words = choice.words(&mut self.term);
            if !words.is_empty() {
                self.errands.push(Errand::Offer(vec![(TEXT[0], words)]));
            }
        }
    }

    fn write_pasted(&mut self, words: &str) {
        let words = &words[..words.floor_char_boundary(MOST_PASTED)];
        let words = words.replace("\r\n", "\r").replace('\n', "\r");
        let calm = |letter: &char| !letter.is_control() || matches!(letter, '\r' | '\t');
        let words: String = words.chars().filter(calm).collect();
        if words.is_empty() {
            return;
        }
        let bytes = if self.term.modes.brackets {
            format!("\x1b[200~{words}{PASTE_ENDS}")
        } else {
            words
        };
        self.send(bytes.into_bytes());
        self.choice = None;
        self.go_down();
    }

    fn go_down(&mut self) {
        self.scroll.head_to(f32::MAX);
    }

    fn jump(&mut self, older: bool) {
        let tall = self.cell().1;
        let row = (self.scroll.goal() / tall).round() as usize;
        let history = &self.term.history;
        let old = self.old_rows();
        let row = if older {
            let line = history
                .find_row(row)
                .map_or(history.end(), |(line, _)| line);
            let mut lines = (history.first()..line).rev();
            lines
                .find(|line| history.is_prompt(*line))
                .map(|line| history.row_of(line))
        } else {
            let line = history
                .find_row(row)
                .map_or(history.end(), |(line, _)| line);
            let mut lines = line + 1..history.end();
            let later = lines.find(|line| history.is_prompt(*line));
            Some(later.map_or(old, |line| history.row_of(line)))
        };
        if let Some(row) = row {
            self.scroll.head_to(row as f32 * tall);
        }
    }

    fn page(&mut self, up: bool) {
        let by = (self.room() - self.cell().1).max(self.cell().1);
        let goal = self.scroll.goal();
        self.scroll.head_to(goal + if up { -by } else { by });
    }

    fn open_find(&mut self) {
        match &mut self.find {
            Some(find) if find.field.is_open() => find.field.key(Key::Control('a')),
            _ => self.find = Some(Find::new()),
        }
        self.find_open.set_target(1.0);
    }

    fn close_find(&mut self) {
        if let Some(find) = &mut self.find {
            find.field.close();
        }
        self.find_open.set_target(0.0);
    }

    fn finding(&mut self) -> Option<&mut Find> {
        self.find.as_mut().filter(|find| find.field.is_open())
    }

    fn show_found(&mut self) {
        let Some((spot, _)) = self.find.as_ref().and_then(Find::place) else {
            return;
        };
        let tall = self.cell().1;
        let columns = self.term.columns;
        let history = &self.term.history;
        let row = if self.term.is_apart() || spot.line >= history.end() {
            let mut rows = 0..self.term.height;
            let own = rows.rfind(|y| {
                let (line, at) = self.term.place(*y);
                Spot { line, at } <= spot
            });
            own.map_or_else(
                || self.old_rows().saturating_sub(1),
                |y| self.old_rows() + y,
            )
        } else {
            history.row_of(spot.line) + spot.at / columns
        };
        let top = row as f32 * tall;
        let covered = FIND_CARD.1 + FIND_GAP;
        let (from, room) = (self.scroll.goal(), self.room());
        if top < from + covered || top + tall > from + room {
            self.scroll.head_to(top - room / 2.0);
        }
    }

    fn find_card(&self) -> [f32; 4] {
        let width = FIND_CARD.0.min(self.size.0 - FIND_GAP * 2.0);
        [self.size.0 - width - FIND_GAP, FIND_GAP, width, FIND_CARD.1]
    }

    fn new_window(&mut self) {
        let folder = self.session.as_ref().and_then(Session::folder);
        let told = || self.term.folder.as_ref().map(PathBuf::from);
        let mut words = Vec::new();
        if let Some(folder) = folder.or_else(told) {
            words.extend(["--folder".into(), folder.into_os_string()]);
        }
        self.wishes.push(Wish::Window(words));
    }

    fn grant(wish: Wish) {
        match wish {
            Wish::Open(address) => launch("xdg-open", &[address.into()]),
            Wish::Tell { title, body } => notes::send(NAME, ID, title, body),
            Wish::Window(words) => match std::env::current_exe() {
                Ok(own) => launch(own, &words),
                Err(error) => eprintln!("cannot find myself: {error}"),
            },
        }
    }

    fn close(&mut self) {
        self.closed |= self.may_close();
    }

    fn shortcut(&mut self, stroke: &Stroke) -> bool {
        let Mods {
            shift,
            alt,
            control,
            logo,
            ..
        } = stroke.mods;
        if logo {
            return false;
        }
        let once = stroke.phase == Phase::Down;
        let letter = stroke.sign.key_char().map(|it| it.to_ascii_lowercase());
        match (control, shift, alt) {
            (false, true, false) => match stroke.sign {
                Keysym::Page_Up | Keysym::KP_Page_Up => self.page(true),
                Keysym::Page_Down | Keysym::KP_Page_Down => self.page(false),
                _ => return false,
            },
            (true, false, true) if letter == Some('l') => {
                self.term.history.clear();
                self.choice = None;
                let (content, room) = (self.content(), self.room());
                self.scroll.fit(content, room);
                self.scroll.leap(f32::MAX);
            }
            (true, _, false) if matches!(letter, Some('+' | '=')) => self.grow(self.font + 1.0),
            (true, false, false) => match letter {
                Some('-') => self.grow(self.font - 1.0),
                Some('0') => self.grow(self.choices.size),
                Some(',') if once => self.turn_panel(),
                Some(',') => {}
                Some('c') if self.choice.is_some_and(|choice| !choice.is_empty()) => {
                    self.copy();
                    self.choice = None;
                }
                _ => return false,
            },
            (true, true, false) => match letter {
                Some('c' | 'v' | 'a' | 'f' | 'n' | 'q' | 'w') if !once => {}
                Some('c') => self.copy(),
                Some('v') => self.errands.push(Errand::Fetch(TEXT)),
                Some('a') => {
                    self.choice = Some(Choice::all(&self.term));
                    self.end_choosing();
                }
                Some('f') => self.open_find(),
                Some('n') => self.new_window(),
                Some('q' | 'w') => self.close(),
                Some('z') => self.jump(true),
                Some('x') => self.jump(false),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    fn find_stroke(&mut self, stroke: &Stroke) -> bool {
        let letter = stroke.sign.key_char().map(|it| it.to_ascii_lowercase());
        let mods = stroke.mods;
        let older = match stroke.sign {
            _ if mods.control && letter == Some('v') => {
                self.errands.push(Errand::Fetch(TEXT));
                return true;
            }
            _ if mods.control && letter == Some('f') => {
                self.open_find();
                return true;
            }
            Keysym::Escape => {
                self.close_find();
                return true;
            }
            Keysym::Return | Keysym::KP_Enter => !mods.shift,
            Keysym::Up => true,
            Keysym::Down => false,
            _ => return false,
        };
        if let Some(find) = self.finding() {
            find.go(older);
            self.show_found();
        }
        true
    }

    fn note_mods(&mut self, stroke: &Stroke) {
        self.mods = stroke.mods;
        let down = stroke.phase != Phase::Up;
        match stroke.sign {
            Keysym::Control_L | Keysym::Control_R => self.mods.control = down,
            Keysym::Shift_L | Keysym::Shift_R => self.mods.shift = down,
            _ => {}
        }
    }

    fn find_link(&mut self) {
        let wanted = self.mods.control && !self.choosing && !self.program_mouse(self.mods);
        let at = self.pointer.filter(|at| wanted && self.over_words(*at));
        self.link = at.and_then(|at| {
            let (spot, _) = self.spot_at(at, false)?;
            let mut cells = Vec::new();
            self.term.read(spot.line, &mut cells);
            let (from, to, address) = links::at(&cells, spot.at, &self.term.pools)?;
            let start = Spot { at: from, ..spot };
            links::may_open(&address).then_some((start, to, address))
        });
    }

    fn over_words(&self, at: Point) -> bool {
        let find = self.find.as_ref().is_some_and(|find| find.field.is_open());
        let panel = self.panel.as_ref().is_some_and(Panel::is_open);
        self.question.is_none() && !panel && !(find && holds(self.find_card(), at))
    }

    fn answer(&mut self, chosen: Option<usize>) {
        if let Some(chosen) = chosen {
            self.closed |= chosen == 1;
            if let Some(question) = &mut self.question {
                question.close();
            }
        }
    }

    fn asked(&mut self) -> Option<&mut Question> {
        self.question.as_mut().filter(|question| question.is_open())
    }

    fn pull(&self) -> f32 {
        let Some((_, y)) = self.pointer.filter(|_| self.choosing) else {
            return 0.0;
        };
        let (top, bottom) = (MARGIN, MARGIN + self.room());
        if y < top {
            y - top
        } else if y > bottom {
            y - bottom
        } else {
            0.0
        }
    }

    fn pulls(&self) -> bool {
        let pull = self.pull();
        pull < 0.0 && self.scroll.offset() > 0.0 || pull > 0.0 && self.scroll.below() > 0.0
    }

    fn draw_find(&self, sheet: &mut Sheet) {
        let Some(find) = &self.find else {
            return;
        };
        let theme = theme();
        let open = self.find_open.value.clamp(0.0, 1.0);
        let before = (sheet.opacity, sheet.shift);
        sheet.opacity *= open;
        sheet.shift.1 -= ((1.0 - open) * FIND_GAP).round();
        let card = self.find_card();
        lift(sheet, card, 12.0, 1.0);
        find.field.draw(sheet);
        let note = find.note();
        let look = style(12.0, Weight::MEDIUM, theme.muted, Align::End);
        let place = (card[0] + card[2] - 14.0, card[1] + card[3] / 2.0);
        sheet.text(&note, place, look, 1.0);
        (sheet.opacity, sheet.shift) = before;
    }
}

impl App for View {
    fn arrange(&mut self, text: &mut Text) {
        let colors = self.paint();
        self.term.wear(colors);
        self.fit();
        self.begin();
        let fresh = match &mut self.find {
            Some(find) if find.field.is_open() => find.refresh(&mut self.term),
            _ => false,
        };
        if fresh {
            self.show_found();
        }
        if !self.term.modes.held || self.held >= HELD_AT_MOST || self.used == 0 {
            self.capture();
        }
        self.find_link();
        self.dress();
        let [x, y, width, height] = self.find_card();
        if let Some(find) = &mut self.find {
            let field = [x + 8.0, y + 8.0, (width - 118.0).max(40.0), height - 16.0];
            find.field.arrange(text, field);
        }
        if let Some(panel) = &mut self.panel {
            panel.arrange(self.size);
        }
        if let Some(question) = &mut self.question {
            question.arrange(text, self.size);
        }
    }

    fn draw(&self, sheet: &mut Sheet) {
        let [r, g, b] = self.term.colors.ground;
        let whole = [0.0, 0.0, self.size.0, self.size.1];
        sheet.panel(whole, 0.0, [r, g, b, 255], 1.0);
        let (across, tall) = self.cell();
        let width = self.term.columns as f32 * across;
        let tone = Tone {
            colors: &self.term.colors,
            pools: &self.term.pools,
            awake: self.awake.value.clamp(0.0, 1.0),
        };
        sheet.within([0.0, MARGIN, self.size.0, self.room()], |sheet| {
            for (index, line) in self.lines[..self.used].iter().enumerate() {
                let y = MARGIN + self.top + index as f32 * tall;
                sheet.stamp(
                    [MARGIN, y, width, tall],
                    line.look,
                    |canvas, frame, opacity| {
                        let place = (frame[0] as i32, frame[1] as i32);
                        let mut brush = self.brush.borrow_mut();
                        brush.row(canvas, place, line, &tone, opacity);
                    },
                );
            }
        });
        let theme = theme();
        if let Some((from, share)) = self.scroll.bar() {
            let room = self.size.1 - MARGIN * 2.0;
            let long = (share * room).max(BAR_LEAST).min(room);
            let left = (1.0 - share).max(f32::EPSILON);
            let y = MARGIN + from / left * (room - long);
            let x = self.size.0 - BAR_WIDTH - 3.0;
            let shown = self.bar.value.clamp(0.0, 1.0) * 0.45;
            sheet.panel([x, y, BAR_WIDTH, long], BAR_WIDTH / 2.0, theme.text, shown);
        }
        sheet.panel(whole, 0.0, theme.accent, self.bell.value * BELL_SHARE);
        self.draw_find(sheet);
        if let Some(panel) = &self.panel {
            panel.draw(sheet);
        }
        if let Some(question) = &self.question {
            question.draw(sheet);
        }
    }

    fn step(&mut self, elapsed: f32) {
        self.scroll.step(elapsed);
        let pull = self.pull();
        if self.pulls() {
            let goal = self.scroll.offset() + pull * PULL_SPEED * elapsed;
            self.scroll.leap(goal);
        }
        if self.term.modes.held {
            self.held += elapsed;
        }
        if let Some(waited) = &mut self.untold {
            *waited += elapsed;
            if *waited >= SIZE_TOLD_AFTER {
                self.untold = None;
                if let Some(session) = &self.session {
                    session.fit(self.pty_size());
                }
            }
        }
        self.awake.set_target(f32::from(self.active));
        self.awake.step(elapsed);
        self.bell.step(elapsed);
        if self.bell.value == 1.0 {
            self.bell.head_to(0.0, BELL_SECONDS.1);
        }
        let seen = !self.scroll.at_end() || !self.scroll.settled();
        self.bar.set_target(f32::from(seen));
        self.bar.step(elapsed);
        self.find_open.step(elapsed);
        if let Some(find) = &mut self.find {
            find.field.step(elapsed);
        }
        if self.find_open.rests_at(false) {
            self.find = None;
        }
        self.lively.step(elapsed);
        if let Some(panel) = &mut self.panel {
            panel.step(elapsed);
        }
        self.panel.take_if(|panel| panel.closed());
        if let Some(question) = &mut self.question {
            question.step(elapsed);
        }
        self.question.take_if(|question| question.closed());
        if self.choosing
            && let Some(at) = self.pointer
        {
            self.drag_to(at);
        }
    }

    fn settled(&self) -> bool {
        let find = self.find.as_ref();
        let seen = !self.scroll.at_end() || !self.scroll.settled();
        self.scroll.settled()
            && !self.pulls()
            && !(self.term.modes.held && self.held < HELD_AT_MOST)
            && self.untold.is_none()
            && self.awake.rests_at(self.active)
            && self.bell.settled()
            && self.bell.value == 0.0
            && self.bar.rests_at(seen)
            && self.find_open.settled()
            && find.is_none_or(|find| {
                find.field.settled() && !(find.field.is_open() && find.is_busy())
            })
            && self.lively.settled()
            && self.panel.as_ref().is_none_or(Panel::settled)
            && self.question.as_ref().is_none_or(Question::settled)
    }

    fn closed(&self) -> bool {
        self.closed
    }

    fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
    }

    fn activate(&mut self, active: bool) {
        if self.active != active && self.term.modes.focus {
            let sign = if active { b"\x1b[I" } else { b"\x1b[O" };
            self.send(sign.to_vec());
        }
        self.active = active;
        if active && self.remembers && self.panel.is_none() {
            let choices = settings::load();
            if choices != self.choices {
                self.adopt(choices);
            }
        }
        if !active {
            self.mods = Mods::default();
            self.pressed_keys.clear();
        }
    }

    fn point(&mut self, at: Option<Point>) {
        self.pointer = at.or(self.pointer.filter(|_| self.choosing));
        if let Some(question) = &mut self.question {
            question.point(at);
            return;
        }
        if let Some(panel) = self.open_panel() {
            panel.point(at);
            self.heed_panel();
            return;
        }
        let Some(at) = at else {
            return;
        };
        if self.choosing {
            self.drag_to(at);
        } else if self.program_button.is_some()
            || self.program_mouse(self.mods) && self.over_words(at)
        {
            let place = self.screen_cell(at);
            let fine = self.term.modes.mouse_words == MouseWords::Pixels;
            let place = if fine { place.1 } else { place.0 };
            if self.told_cell.replace(place) != Some(place) {
                self.tell_mouse(Press::Move(self.program_button), at, self.mods);
            }
        }
    }

    fn press(&mut self, at: Point) {
        if let Some(question) = self.asked() {
            let chosen = question.press(at);
            self.answer(chosen);
        } else if let Some(panel) = self.open_panel() {
            panel.press(at);
            self.heed_panel();
        } else if let Some(find) = self.finding()
            && find.field.holds(at)
        {
            find.field.press(at);
        }
    }

    fn release(&mut self) {
        if let Some(question) = &mut self.question {
            question.release();
        }
        if let Some(panel) = &mut self.panel {
            panel.release();
            self.heed_panel();
        }
    }

    fn button(&mut self, button: Button, down: bool, at: Point, mods: Mods) -> bool {
        self.mods = mods;
        let code = match button {
            Button::Left => 0,
            Button::Middle => 1,
            Button::Right => 2,
        };
        if !down {
            if self.program_button == Some(code) {
                self.program_button = None;
                self.tell_mouse(Press::Up(code), at, mods);
                return true;
            }
            if self.choosing && button == Button::Left {
                self.drag_to(at);
                self.end_choosing();
                let address = self.pressed_link.take();
                if let Some(address) = address.filter(|_| self.choice.is_none()) {
                    self.wishes.push(Wish::Open(address));
                }
                return true;
            }
            return false;
        }
        if !self.over_words(at) {
            return false;
        }
        if self.program_mouse(mods) {
            self.program_button = Some(code);
            self.told_cell = None;
            self.tell_mouse(Press::Down(code), at, mods);
            return true;
        }
        match button {
            Button::Left => {
                self.pointer = Some(at);
                self.find_link();
                self.pressed_link = self.link.as_ref().map(|(_, _, address)| address.clone());
                self.choose(at, mods);
            }
            Button::Middle => self.errands.push(Errand::FetchChosen),
            Button::Right => {
                if self.choice.is_some() {
                    self.drag_to(at);
                    self.end_choosing();
                }
            }
        }
        true
    }

    fn scroll(&mut self, turn: Turn) {
        if self.question.is_some() {
            return;
        }
        if let Some(panel) = self.open_panel() {
            panel.turn(turn);
            return;
        }
        let told = self.program_mouse(self.mods);
        let arrows = self.term.is_apart() && self.term.modes.wheel_as_arrows;
        let turn = match turn {
            Turn::Wheel(steps) if !told && !arrows => {
                let goal = self.scroll.goal();
                self.scroll
                    .head_to(goal + steps * WHEEL_ROWS * self.cell().1);
                return;
            }
            other => other,
        };
        if !told && !arrows {
            self.scroll.turn(turn);
            return;
        }
        let rows = if told { 1.0 } else { WHEEL_ROWS };
        self.wheel += match turn {
            Turn::Wheel(steps) => steps * rows,
            Turn::Drag { by, .. } => by / self.cell().1 / if told { WHEEL_ROWS } else { 1.0 },
            Turn::Release { .. } => {
                self.wheel = 0.0;
                return;
            }
        };
        let steps = self.wheel.trunc();
        self.wheel -= steps;
        for _ in 0..steps.abs() as usize {
            if told {
                let button = if steps < 0.0 { 64 } else { 65 };
                let at = self.pointer.unwrap_or_default();
                self.tell_mouse(Press::Down(button), at, self.mods);
            } else {
                let mark = if self.term.modes.arrows { 'O' } else { '[' };
                let way = if steps < 0.0 { 'A' } else { 'B' };
                self.send(format!("\x1b{mark}{way}").into_bytes());
            }
        }
    }

    fn stroke(&mut self, stroke: &Stroke) -> bool {
        self.note_mods(stroke);
        if stroke.phase == Phase::Up {
            let known = self.pressed_keys.iter().position(|key| *key == stroke.code);
            if let Some(known) = known {
                self.pressed_keys.swap_remove(known);
                let bytes = encode(stroke, &self.term.modes, self.term.keyboard());
                self.send(bytes);
            }
            return true;
        }
        if self.question.is_some() {
            return false;
        }
        if let Some(panel) = self.open_panel() {
            let comma = stroke.mods.control && stroke.sign == Keysym::comma;
            if comma && stroke.phase == Phase::Down {
                panel.close();
            }
            return comma;
        }
        if self.finding().is_some() {
            return self.find_stroke(stroke);
        }
        if self.shortcut(stroke) {
            return true;
        }
        let flags = self.term.keyboard();
        if stroke.mods.logo && flags == 0 {
            return true;
        }
        let bytes = encode(stroke, &self.term.modes, flags);
        if !bytes.is_empty() {
            if !self.pressed_keys.contains(&stroke.code) {
                self.pressed_keys.push(stroke.code);
            }
            if !stroke.sign.is_modifier_key() {
                self.choice = None;
                self.go_down();
            }
            self.send(bytes);
        }
        true
    }

    fn key(&mut self, key: Key) {
        if let Some(question) = self.asked() {
            let chosen = if key == Key::Close {
                Some(0)
            } else {
                question.key(key)
            };
            self.answer(chosen);
        } else if let Some(panel) = self.open_panel() {
            panel.key(key);
            self.heed_panel();
        } else if let Some(find) = self.finding() {
            find.field.key(key);
        }
    }

    fn title(&mut self) -> Option<String> {
        self.title.take()
    }

    fn hand(&self) -> Hand {
        let over = self.pointer.is_some_and(|at| self.over_words(at));
        if self.link.is_some() {
            Hand::Link
        } else if over && !self.program_mouse(self.mods) {
            Hand::Text
        } else {
            Hand::Arrow
        }
    }

    fn may_close(&mut self) -> bool {
        let running = self.session.as_ref().and_then(Session::running);
        let Some(name) = running.filter(|_| !self.closed) else {
            return true;
        };
        if self.asked().is_none() {
            let title = format!("{name} is still running");
            let words = "Closing this window stops it.";
            self.question = Some(Question::new(title, words, &["Keep open", "Close"], 0));
        }
        false
    }

    fn errand(&mut self) -> Option<Errand> {
        self.wishes.drain(..).for_each(Self::grant);
        (!self.errands.is_empty()).then(|| self.errands.remove(0))
    }

    fn paste(&mut self, piece: Option<Piece>) {
        let Some((_, words)) = piece else {
            return;
        };
        match self.finding() {
            Some(find) => find.field.write(&words),
            None => self.write_pasted(&words),
        }
    }

    fn woken(&mut self) {
        if let Some(panel) = &mut self.panel {
            panel.hear();
        }
        let mut bytes = std::mem::take(&mut self.bytes);
        let ended = self
            .session
            .as_ref()
            .is_some_and(|session| session.take(&mut bytes));
        self.feed(&bytes);
        self.bytes = bytes;
        self.closed |= ended;
    }
}

#[cfg(test)]
mod tests {
    use euphony_ui::{
        canvas::Canvas,
        desk::Desk,
        sheet::{Lines, Target},
        theme::DEFAULT,
    };

    use crate::{config::FONT_SIZE, panel::Part, term::Shape};

    use super::*;

    const LEFT: Button = Button::Left;
    const PLAIN: Mods = Mods {
        shift: false,
        alt: false,
        control: false,
        logo: false,
        caps: false,
        num: false,
    };

    fn desk(script: &str) -> Desk<View> {
        euphony_ui::theme::set(DEFAULT.theme());
        let start = Start {
            words: ["/bin/sh", "-c", script].map(OsString::from).to_vec(),
            folder: Some("/usr".into()),
        };
        let failed = Arc::new(AtomicBool::new(false));
        let brush = Brush::new(FONT_SIZE).unwrap();
        let mut view = View::new(start, brush, Arc::new(|| {}), failed);
        view.active = true;
        Desk::new(view)
    }

    fn quiet() -> Desk<View> {
        desk("stty -echo raw; echo ready; exec cat -v")
    }

    fn screen(view: &View) -> String {
        let mut words = String::new();
        for line in &view.lines[..view.used] {
            let begun = words.len();
            for cell in &line.cells {
                cell.write(&view.term.pools.clusters, &mut words);
            }
            words.truncate(begun + words[begun..].trim_end().len());
            words.push('\n');
        }
        words
    }

    fn until(desk: &mut Desk<View>, wanted: &str) -> String {
        let begun = Instant::now();
        loop {
            desk.app.woken();
            desk.show();
            let words = screen(&desk.app);
            if words.contains(wanted) {
                return words;
            }
            let patient = begun.elapsed() < Duration::from_secs(10);
            assert!(patient, "{wanted:?} never came: {words}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn say(desk: &mut Desk<View>, words: &str) {
        desk.app.feed(words.as_bytes());
        desk.rest();
    }

    fn at(desk: &Desk<View>, column: f32, row: f32) -> Point {
        let (across, down) = desk.app.cell();
        (MARGIN + column * across, MARGIN + (row + 0.5) * down)
    }

    fn strike(desk: &mut Desk<View>, sign: Keysym, words: &str, mods: Mods) -> bool {
        let stroke = |phase| Stroke {
            sign,
            code: 38,
            words,
            mods,
            phase,
        };
        let taken = desk.app.stroke(&stroke(Phase::Down));
        desk.app.stroke(&stroke(Phase::Up));
        taken
    }

    fn drag(desk: &mut Desk<View>, from: Point, to: Point, mods: Mods) {
        desk.app.button(LEFT, true, from, mods);
        desk.app.point(Some(to));
        desk.app.button(LEFT, false, to, mods);
        desk.rest();
    }

    fn offered(desk: &mut Desk<View>) -> Option<String> {
        let mut last = None;
        while let Some(errand) = desk.app.errand() {
            last = match errand {
                Errand::OfferChosen(words) => Some(words),
                Errand::Offer(pieces) => Some(pieces[0].1.clone()),
                _ => None,
            };
        }
        last
    }

    const BOTH: Mods = Mods {
        shift: true,
        control: true,
        ..PLAIN
    };
    const CONTROL: Mods = Mods {
        control: true,
        ..PLAIN
    };

    #[test]
    fn keys_reach_the_program_and_its_words_come_back() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        assert!(strike(&mut desk, Keysym::h, "h", PLAIN));
        assert!(strike(&mut desk, Keysym::Up, "", PLAIN));
        until(&mut desk, "h^[[A");
        assert!(strike(&mut desk, Keysym::c, "\u{3}", CONTROL));
        until(&mut desk, "h^[[A^C");
        desk.app.paste(Some((TEXT[0], "a\nb\x1b[201~".into())));
        until(&mut desk, "a^Mb[201~");
        say(&mut desk, "\x1b[?2004h");
        desk.app.paste(Some((TEXT[0], "z".into())));
        until(&mut desk, "^[[200~z^[[201~");
    }

    #[test]
    fn a_window_tells_its_size_once_it_is_still() {
        let mut desk = desk("trap 'stty size' WINCH; stty size; while :; do sleep 0.05; done");
        let (columns, height) = (desk.app.term.columns, desk.app.term.height);
        until(&mut desk, &format!("{height} {columns}"));
        desk.resize((500, 300));
        let (columns, height) = (desk.app.term.columns, desk.app.term.height);
        assert!(columns < 70 && height < 20);
        until(&mut desk, &format!("{height} {columns}"));
    }

    #[test]
    fn the_window_closes_with_its_program_or_asks_first() {
        let mut desk = desk("echo hi; read x");
        until(&mut desk, "hi");
        assert!(!desk.app.may_close());
        desk.rest();
        desk.keys(&[Key::Close]);
        assert!(desk.app.question.is_none() && !desk.app.closed());
        assert!(!desk.app.may_close());
        desk.rest();
        desk.keys(&[Key::Right, Key::Press]);
        assert!(desk.app.closed());
        let mut desk = quiet();
        until(&mut desk, "ready");
        desk.app.session = None;
        assert!(desk.app.may_close());
        let mut short = self::desk("exit 3");
        let begun = Instant::now();
        while !short.app.closed() {
            short.app.woken();
            assert!(begun.elapsed() < Duration::from_secs(10));
        }
        assert!(!short.app.failed.load(Ordering::Relaxed));
    }

    #[test]
    fn a_program_that_cannot_start_is_a_failure() {
        euphony_ui::theme::set(DEFAULT.theme());
        let failed = Arc::new(AtomicBool::new(false));
        let start = Start {
            words: vec!["/no/such/program".into()],
            folder: None,
        };
        let brush = Brush::new(FONT_SIZE).unwrap();
        let desk = Desk::new(View::new(start, brush, Arc::new(|| {}), failed.clone()));
        assert!(desk.app.closed() && failed.load(Ordering::Relaxed));
    }

    #[test]
    fn words_are_chosen_and_copied() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        say(&mut desk, "\x1b[H\x1b[2Jone two three\r\nfour five");
        let (from, to) = (at(&desk, 4.1, 0.0), at(&desk, 3.9, 1.0));
        drag(&mut desk, from, to, PLAIN);
        assert_eq!(offered(&mut desk).as_deref(), Some("two three\nfour"));
        assert!(strike(&mut desk, Keysym::C, "", BOTH));
        assert_eq!(offered(&mut desk).as_deref(), Some("two three\nfour"));
        say(&mut desk, "\x1b[5;1Helsewhere");
        assert!(desk.app.choice.is_some());
        say(&mut desk, "\x1b[1;5HTWO");
        assert!(desk.app.choice.is_none());
        let place = at(&desk, 5.0, 0.0);
        for wanted in [None, Some("TWO"), Some("one TWO three\n")] {
            drag(&mut desk, place, place, PLAIN);
            assert_eq!(offered(&mut desk).as_deref(), wanted);
        }
        strike(&mut desk, Keysym::c, "\u{3}", CONTROL);
        assert_eq!(offered(&mut desk).as_deref(), Some("one TWO three\n"));
        assert!(desk.app.choice.is_none());
        let (from, to) = (at(&desk, 1.0, 0.0), at(&desk, 3.0, 1.0));
        desk.app.click = None;
        drag(&mut desk, from, to, CONTROL);
        assert_eq!(offered(&mut desk).as_deref(), Some("ne\nou"));
    }

    #[test]
    fn a_program_with_a_mouse_gets_it_unless_shift_is_held() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        say(&mut desk, "\x1b[2J\x1b[H\x1b[?1002h\x1b[?1006h");
        let (from, to) = (at(&desk, 2.5, 1.0), at(&desk, 4.5, 1.0));
        drag(&mut desk, from, to, PLAIN);
        until(&mut desk, "^[[<0;3;2M^[[<32;5;2M^[[<0;5;2m");
        desk.app.scroll(Turn::Wheel(1.0));
        until(&mut desk, "^[[<65;5;2M");
        assert!(desk.app.choice.is_none());
        let shift = Mods {
            shift: true,
            ..PLAIN
        };
        let (from, to) = (at(&desk, 0.0, 0.0), at(&desk, 4.0, 0.0));
        drag(&mut desk, from, to, shift);
        assert_eq!(offered(&mut desk).as_deref(), Some("^[[<"));
    }

    #[test]
    fn history_stays_in_place_while_words_keep_coming() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        let many = |from: usize, to: usize| -> String {
            (from..to).map(|line| format!("line {line}\r\n")).collect()
        };
        say(&mut desk, &many(0, 300));
        assert!(desk.app.scroll.at_end());
        desk.app.scroll(Turn::Wheel(-10.0));
        desk.rest();
        let before = screen(&desk.app);
        assert!(!before.contains("line 299"));
        say(&mut desk, &many(300, 400));
        assert_eq!(screen(&desk.app), before);
        desk.resize((400, 300));
        let first = before.lines().next().unwrap();
        assert!(screen(&desk.app).starts_with(first));
        say(&mut desk, "\x1b[?1049hvim");
        assert!(screen(&desk.app).starts_with("\n") || screen(&desk.app).contains("vim"));
        say(&mut desk, "\x1b[?1049l");
        assert!(desk.app.scroll.at_end() && screen(&desk.app).contains("line 399"));
        let mods = Mods {
            control: true,
            alt: true,
            ..PLAIN
        };
        strike(&mut desk, Keysym::l, "", mods);
        desk.rest();
        assert_eq!(desk.app.term.history.lines(), 0);
        assert!(screen(&desk.app).contains("line 399"));
    }

    #[test]
    fn searching_brings_the_match_into_view() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        let words: String = (0..500).map(|line| format!("row {line}/x\r\n")).collect();
        say(&mut desk, &words);
        strike(&mut desk, Keysym::F, "", BOTH);
        desk.rest();
        for letter in "row 42/".chars() {
            let words = letter.to_string();
            assert!(!strike(&mut desk, Keysym::from_char(letter), &words, PLAIN));
            let key = if letter == ' ' {
                Key::Space
            } else {
                Key::Letter(letter)
            };
            desk.keys(&[key]);
        }
        assert!(screen(&desk.app).contains("row 42/x"));
        assert!(desk.app.lines.iter().any(|line| !line.found.is_empty()));
        assert!(strike(&mut desk, Keysym::Escape, "", PLAIN));
        desk.rest();
        assert!(desk.app.find.is_none());
        assert!(desk.app.lines.iter().all(|line| line.found.is_empty()));
    }

    #[test]
    fn a_held_screen_is_shown_when_it_is_whole() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        say(&mut desk, "\x1b[2J\x1b[Hold");
        desk.app.feed(b"\x1b[?2026h\x1b[2J\x1b[Hhalf");
        desk.frame();
        assert!(screen(&desk.app).contains("old") && !desk.app.settled());
        desk.app.feed(b" whole\x1b[?2026l\x1b[?2026h\x1b[2J");
        desk.frame();
        assert!(screen(&desk.app).contains("half whole"));
        desk.rest();
        assert!(!screen(&desk.app).contains("half"));
    }

    #[test]
    fn links_windows_and_notes_leave_through_one_door() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        say(&mut desk, "\x1b[2J\x1b[Hsee https://a.org now");
        let place = at(&desk, 6.0, 0.0);
        desk.app.point(Some(place));
        desk.show();
        assert_eq!(desk.app.hand(), Hand::Text);
        desk.app.stroke(&Stroke {
            sign: Keysym::Control_L,
            code: 29,
            words: "",
            mods: PLAIN,
            phase: Phase::Down,
        });
        desk.show();
        assert_eq!(desk.app.hand(), Hand::Link);
        assert_eq!(desk.app.lines[0].link, Some((4, 17)));
        drag(&mut desk, place, place, CONTROL);
        let wanted = Wish::Open("https://a.org".into());
        assert_eq!(std::mem::take(&mut desk.app.wishes), [wanted]);
        strike(&mut desk, Keysym::N, "", BOTH);
        let folder = Wish::Window(vec!["--folder".into(), "/usr".into()]);
        assert_eq!(std::mem::take(&mut desk.app.wishes), [folder]);
        say(&mut desk, "\x1b]777;notify;Done;It is built\x07");
        assert!(desk.app.wishes.is_empty());
        desk.app.activate(false);
        say(&mut desk, "\x1b]777;notify;Done;It is built\x07");
        assert_eq!(desk.app.wishes.len(), 1);
        desk.app.wishes.clear();
    }

    #[test]
    fn only_a_long_command_in_the_background_is_told() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        let mut run = |active: bool, tells: bool, took: Duration, result: &str| {
            let view = &mut desk.app;
            view.activate(active);
            view.choices.tells = tells;
            view.feed(b"\x1b]133;C;cmdline_url=cargo%20build\x07");
            let begun = Instant::now().checked_sub(took).unwrap();
            view.task.as_mut().unwrap().1 = begun;
            view.feed(format!("\x1b]133;D;{result}\x07").as_bytes());
            view.feed(b"\x1b]133;D;0\x07");
            std::mem::take(&mut view.wishes)
        };
        let long = LONG_COMMAND + Duration::from_secs(64);
        let told = |title: &str| {
            let (title, body) = (title.into(), "It took 1:14".into());
            [Wish::Tell { title, body }]
        };
        assert_eq!(run(false, true, long, "0"), told("cargo build is done"));
        assert_eq!(run(false, true, long, "101"), told("cargo build failed"));
        assert!(run(false, true, long, "130").is_empty());
        assert!(run(false, true, Duration::ZERO, "0").is_empty());
        assert!(run(true, true, long, "0").is_empty());
        assert!(run(false, false, long, "0").is_empty());
    }

    #[test]
    fn it_is_still_when_nothing_happens() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        desk.rest();
        assert_eq!(desk.show(), [0; 4]);
        say(&mut desk, "\x07");
        assert!(desk.app.settled());
        assert_eq!(desk.show(), [0; 4]);
        say(&mut desk, "x");
        desk.show();
        desk.app.feed(b"y");
        let [_, top, _, bottom] = desk.show();
        assert_eq!((bottom - top) as f32, desk.app.cell().1);
    }

    fn push(desk: &mut Desk<View>, part: Part) {
        let place = desk.app.panel.as_ref().unwrap().middle(part);
        desk.click(place);
    }

    fn settings(desk: &mut Desk<View>) {
        strike(desk, Keysym::comma, "", CONTROL);
        let begun = Instant::now();
        while desk.app.panel.as_ref().unwrap().fonts() == 0 {
            desk.app.woken();
            assert!(begun.elapsed() < Duration::from_secs(20), "no fonts came");
            std::thread::sleep(Duration::from_millis(5));
        }
        desk.rest();
    }

    #[test]
    fn every_setting_shows_at_once_and_reset_undoes_it() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        let usual = (desk.app.term.columns, desk.app.term.colors);
        let name = desk.app.brush.borrow().name().to_owned();
        settings(&mut desk);
        push(&mut desk, Part::Larger);
        push(&mut desk, Part::Larger);
        assert_eq!(desk.app.choices.size, FONT_SIZE + 2.0);
        assert!(desk.app.term.columns < usual.0);
        push(&mut desk, Part::Cursor);
        assert_eq!(desk.app.term.shape, Shape::Bar);
        push(&mut desk, Part::Window);
        assert_eq!(desk.app.choices.window, (860, 560));
        let (x, y) = desk.app.panel.as_ref().unwrap().middle(Part::Colors);
        desk.app.point(Some((x, y)));
        desk.app.press((x, y));
        desk.app.point(Some((x + 400.0, y + 90.0)));
        desk.app.release();
        desk.rest();
        assert_eq!(desk.app.choices.lively, 100);
        assert_ne!(desk.app.term.colors, usual.1);
        if desk.app.panel.as_ref().unwrap().fonts() > 1 {
            push(&mut desk, Part::After);
            assert_ne!(desk.app.brush.borrow().name(), name);
            push(&mut desk, Part::Before);
            assert_eq!(desk.app.brush.borrow().name(), name);
            assert_eq!(desk.app.choices.font, None);
        }
        push(&mut desk, Part::Reset);
        assert_eq!(desk.app.choices, Choices::default());
        assert_eq!((desk.app.term.columns, desk.app.term.colors), usual);
        assert_eq!(desk.app.term.shape, Shape::Block);
        assert!(screen(&desk.app).contains("ready"));
        desk.click((20.0, 300.0));
        assert!(desk.app.panel.is_none() && desk.app.choice.is_none());
        assert_eq!(desk.show(), [0; 4]);
    }

    #[test]
    fn the_settings_work_from_the_keyboard_and_in_a_small_window() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        desk.resize((300, 200));
        settings(&mut desk);
        let inside = |desk: &Desk<View>, part| {
            let (_, y) = desk.app.panel.as_ref().unwrap().middle(part);
            (0.0..200.0).contains(&y)
        };
        assert!(!inside(&desk, Part::Colors));
        while !inside(&desk, Part::Colors) {
            desk.keys(&[Key::Next]);
        }
        desk.keys(&[Key::Up, Key::Down, Key::Right]);
        assert!(desk.app.choices != Choices::default());
        for letter in ["x", "\r"] {
            let sign = Keysym::from_char(letter.chars().next().unwrap());
            assert!(!strike(&mut desk, sign, letter, PLAIN));
        }
        assert!(!screen(&desk.app).contains('x'));
        desk.keys(&[Key::Close]);
        assert!(desk.app.panel.is_none());
        strike(&mut desk, Keysym::comma, "", CONTROL);
        desk.frame();
        strike(&mut desk, Keysym::comma, "", CONTROL);
        desk.rest();
        assert!(desk.app.panel.is_none());
    }

    #[test]
    fn a_program_can_borrow_the_cursor_and_give_it_back() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        desk.app.term.prefer(Shape::Bar);
        say(&mut desk, "\x1b[2 q");
        assert_eq!(desk.app.term.shape, Shape::Block);
        say(&mut desk, "\x1b[0 q");
        assert_eq!(desk.app.term.shape, Shape::Bar);
        say(&mut desk, "\x1b[4 q");
        desk.app.term.prefer(Shape::Block);
        assert_eq!(desk.app.term.shape, Shape::Underline);
        say(&mut desk, "\x1bc");
        assert_eq!(desk.app.term.shape, Shape::Block);
    }

    #[test]
    fn letters_can_grow_and_shrink() {
        let mut desk = quiet();
        until(&mut desk, "ready");
        let columns = desk.app.term.columns;
        for _ in 0..3 {
            strike(&mut desk, Keysym::equal, "", CONTROL);
        }
        desk.rest();
        assert!(desk.app.term.columns < columns);
        for _ in 0..60 {
            strike(&mut desk, Keysym::minus, "", CONTROL);
        }
        desk.rest();
        assert_eq!(desk.app.font, FONT_SIZES.0);
        strike(&mut desk, Keysym::_0, "", CONTROL);
        desk.rest();
        assert_eq!(desk.app.term.columns, columns);
        assert!(screen(&desk.app).contains("ready"));
    }

    #[test]
    fn nothing_a_program_writes_can_break_it() {
        euphony_ui::theme::set(DEFAULT.theme());
        let brush = Brush::new(FONT_SIZE).unwrap();
        let start = Start {
            words: vec!["/bin/true".into()],
            folder: None,
        };
        let mut view = View::new(start, brush, Arc::new(|| {}), Arc::default());
        let (mut text, mut lines) = (Text::new().unwrap(), Lines::default());
        let mut seed = 7_u64;
        let mut random = move |most: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % most
        };
        let parts: [&[u8]; 12] = [
            b"\x1b[",
            b"\x1b]8;;https://a.b\x07",
            b"\x1b[?1049h",
            b"\x1b[?1049l",
            b"\x1b[?2026h",
            b"\x1b[?2026l",
            "日本🎉".as_bytes(),
            "─╬⣿\u{e0b0}".as_bytes(),
            b"\r\n",
            b"\x1b[4:3;1;3;7m",
            b"words ",
            b"\x1b[31;48;2;1;2;3m",
        ];
        for round in 0..400 {
            let mut bytes = Vec::new();
            for _ in 0..random(60) {
                match random(4) {
                    0 => bytes.push(random(256) as u8),
                    1 => bytes.extend(random(300).to_string().bytes().chain(*b";")),
                    2 => bytes.push(b'@' + random(60) as u8),
                    _ => bytes.extend_from_slice(parts[random(12) as usize]),
                }
            }
            view.feed(&bytes);
            view.errands.clear();
            view.wishes.clear();
            let size = (20 + random(400) as u32, 10 + random(300) as u32);
            if round % 5 == 0 {
                view.resize((size.0 as f32, size.1 as f32));
            }
            let mut place = || (random(420) as f32 - 10.0, random(320) as f32 - 10.0);
            let (from, to) = (place(), place());
            let mods = [PLAIN, CONTROL, BOTH][round % 3];
            view.button(LEFT, true, from, mods);
            view.point(Some(to));
            view.button(LEFT, false, to, mods);
            view.scroll(Turn::Wheel(from.0 / 40.0 - 5.0));
            view.step(0.05);
            view.arrange(&mut text);
            let (width, height) = (view.size.0 as u32, view.size.1 as u32);
            let mut pixels = vec![0; (width * height * 4) as usize];
            let mut touched = Vec::new();
            let mut canvas = Canvas::new(&mut pixels, width, height, &mut touched).unwrap();
            let target = Target::Canvas(&mut canvas);
            view.draw(&mut Sheet::new(
                target,
                &mut text,
                &mut lines,
                (width, height),
            ));
        }
    }
}
