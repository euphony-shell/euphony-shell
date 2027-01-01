use std::{
    cell::RefCell,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use cosmic_text::Weight;

use crate::{
    app::{App, Button, Hand, Held, Key, Mods, Phase, Point, Stroke, Turn, Waker},
    canvas::Canvas,
    clip::{Errand, Piece, TEXT},
    config::{READER_COLUMNS, READER_FOUND, READER_SIZE},
    draft::{Change, Draft},
    field::Field,
    form::{Form, Kind, Place},
    letters::{joins, width},
    mono::{Face, Ink, Mono},
    pages::{self, Page, Refusal, Stamp},
    paths::shown,
    question::Question,
    scroll::Scroll,
    sheet::{Frame, Sheet},
    spring::Spring,
    text::{Align, Text},
    theme::{ground, shade, theme},
    whisper::Whisper,
    widgets::{holds, lift, style},
};
use smithay_client_toolkit::seat::keyboard::Keysym;

const MARGIN: f32 = 32.0;
const TOP: f32 = 22.0;
const TAB: usize = 4;
const BAR_WIDTH: f32 = 4.0;
const BAR_LEAST: f32 = 28.0;
const CHOSEN: f32 = 0.24;
const FOUND: f32 = 0.13;
const PULL: f32 = 14.0;
const FOOT: f32 = 64.0;
const LOW: f32 = 18.0;
const PILL: (f32, f32) = (186.0, 44.0);
const SAVE: (f32, f32) = (72.0, 30.0);
const CARET: f32 = 2.0;
const FINDER: (f32, f32) = (340.0, 48.0);
const GAP: f32 = 12.0;
const INDENT: &str = "    ";
const PLAIN: Face = Face {
    bold: false,
    italic: false,
    wide: false,
};

enum Heard {
    Page(Result<Page, &'static str>),
    Saved(u64, Result<Option<Stamp>, Refusal>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Leave,
    Replace,
}

struct Finding {
    field: Field,
    sought: String,
    tick: Option<u64>,
    found: Vec<u32>,
    long: usize,
    note: String,
}

pub struct Reader {
    file: PathBuf,
    heard: Receiver<Heard>,
    tell: Sender<Heard>,
    wake: Waker,
    draft: Draft,
    ready: bool,
    trouble: Option<&'static str>,
    cut: bool,
    old: bool,
    stamp: Option<Stamp>,
    saving: bool,
    leaving: bool,
    marked: bool,
    tick: u64,
    rows: Vec<u32>,
    columns: usize,
    mono: Option<RefCell<Mono>>,
    size: (f32, f32),
    scroll: Scroll,
    shown: Spring,
    bar: Spring,
    awake: Spring,
    caret: [Spring; 2],
    wish: Option<usize>,
    form: Form<Spot>,
    unsaved: Spring,
    whisper: Whisper,
    question: Option<(Asked, Question)>,
    finding: Option<Finding>,
    shift: bool,
    held: bool,
    pointer: Option<Point>,
    errand: Option<Errand>,
    title: Option<String>,
    closed: bool,
}

fn room_of(letter: char, column: usize) -> usize {
    match letter {
        '\t' => TAB - column % TAB,
        '\r' | '\n' => 0,
        _ => width(letter),
    }
}

fn wrap(text: &str, columns: usize) -> Vec<u32> {
    let mut rows = vec![0];
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let (mut column, mut gap) = (0, None);
        for (at, letter) in line.char_indices() {
            let takes = room_of(letter, column);
            if column + takes > columns && column > 0 && letter != ' ' {
                let from = gap.take().unwrap_or(at);
                rows.push((start + from) as u32);
                column = line[from..at]
                    .chars()
                    .fold(0, |column, letter| column + room_of(letter, column));
            }
            column += room_of(letter, column);
            if matches!(letter, ' ' | '\t') {
                gap = Some(at + letter.len_utf8());
            }
        }
        start += line.len();
        if line.ends_with('\n') {
            rows.push(start as u32);
        }
    }
    rows
}

fn rewrap(rows: &mut Vec<u32>, text: &str, columns: usize, change: Change) {
    let start = text[..change.at].rfind('\n').map_or(0, |end| end + 1);
    let came = change.at + change.came;
    let end = text[came..]
        .find('\n')
        .map_or(text.len(), |at| came + at + 1);
    let before = (end + change.gone - change.came) as u32;
    let first = rows.partition_point(|row| (*row as usize) < start);
    let last = rows.partition_point(|row| *row <= before);
    for row in &mut rows[last..] {
        *row = *row - before + end as u32;
    }
    let fresh = wrap(&text[start..end], columns);
    rows.splice(first..last, fresh.iter().map(|row| row + start as u32));
}

fn small(letter: char) -> char {
    letter.to_lowercase().next().unwrap_or(letter)
}

fn search(text: &str, sought: &str) -> Vec<u32> {
    let exact = sought.chars().any(char::is_uppercase);
    if exact || !sought.chars().any(char::is_alphabetic) {
        let all = text.match_indices(sought);
        return all.take(READER_FOUND).map(|(at, _)| at as u32).collect();
    }
    let sought: Vec<char> = sought.chars().collect();
    let mut found = Vec::new();
    let mut free = 0;
    for (at, letter) in text.char_indices() {
        if at < free || small(letter) != sought[0] {
            continue;
        }
        let mut letters = text[at..].chars();
        if sought
            .iter()
            .all(|it| letters.next().map(small) == Some(*it))
        {
            free = text.len() - letters.as_str().len();
            found.push(at as u32);
            if found.len() == READER_FOUND {
                break;
            }
        }
    }
    found
}

impl Finding {
    fn new(sought: String) -> Self {
        let long = sought.len();
        Self {
            field: Field::new(sought, long).for_any_words(),
            sought: String::new(),
            tick: None,
            found: Vec::new(),
            long: 0,
            note: String::new(),
        }
    }

    fn refresh(&mut self, text: &str, tick: u64) -> bool {
        let asked = self.field.words() != self.sought;
        if !asked && self.tick == Some(tick) {
            return false;
        }
        self.field.words().clone_into(&mut self.sought);
        self.tick = Some(tick);
        self.long = self.sought.len();
        self.found = if self.sought.is_empty() {
            Vec::new()
        } else {
            search(text, &self.sought)
        };
        asked
    }

    fn end_of(&self, text: &str, at: usize) -> usize {
        let count = self.sought.chars().count();
        let mut letters = text[at..].chars();
        letters.by_ref().take(count).for_each(drop);
        text.len() - letters.as_str().len()
    }

    fn within(&self, text: &str, span: &Range<usize>) -> Vec<(usize, usize)> {
        let near = span.start.saturating_sub(self.long * 4);
        let first = self.found.partition_point(|at| (*at as usize) < near);
        let shown = self.found[first..].iter().map(|at| *at as usize);
        shown
            .take_while(|at| *at < span.end)
            .map(|at| (at.max(span.start), self.end_of(text, at).min(span.end)))
            .filter(|(from, to)| from < to)
            .collect()
    }

    fn count(&mut self, chosen: &Range<usize>) {
        let at = self.found.binary_search(&(chosen.start as u32));
        let many = self.found.len();
        self.note = match at {
            _ if self.sought.is_empty() => String::new(),
            _ if many == 0 => "Nothing found".into(),
            Ok(at) if !chosen.is_empty() => format!("{} of {many}", at + 1),
            _ => format!("{many} found"),
        };
    }
}

fn paint(mono: &mut Mono, canvas: &mut Canvas, words: &str, place: (i32, i32), opacity: f32) {
    let [r, g, b, _] = theme().text;
    let mut column = 0;
    let mut letters = words.char_indices().peekable();
    while let Some((from, letter)) = letters.next() {
        let takes = room_of(letter, column);
        let mut to = from + letter.len_utf8();
        while let Some((_, next)) = letters.next_if(|(_, next)| joins(&words[from..to], *next)) {
            to += next.len_utf8();
        }
        if !letter.is_whitespace() && !letter.is_control() {
            let face = Face {
                wide: takes > 1,
                ..PLAIN
            };
            let x = place.0 + column as i32 * mono.cell.0;
            for stamp in mono.stamps(&words[from..to], face).iter() {
                let (left, top) = (x + stamp.left, place.1 + stamp.top);
                let (wide, tall) = (stamp.width, stamp.height);
                match &stamp.ink {
                    Ink::Mask(mask) => {
                        canvas.mask(mask, (left, top, wide, tall), [r, g, b], opacity);
                    }
                    Ink::Colors(image) => {
                        let area = [left, top, wide, tall].map(|edge| edge as f32);
                        canvas.image(image, area, 0.0, opacity);
                    }
                }
            }
        }
        column += takes;
    }
}

impl Reader {
    pub fn new(wake: Waker, file: PathBuf) -> Self {
        let (tell, heard) = mpsc::channel();
        let (wanted, answer, woken) = (file.clone(), tell.clone(), wake.clone());
        thread::spawn(move || {
            let _ = answer.send(Heard::Page(pages::read(&wanted)));
            woken();
        });
        let mut reader = Self {
            file,
            heard,
            tell,
            wake,
            draft: Draft::default(),
            ready: false,
            trouble: None,
            cut: false,
            old: false,
            stamp: None,
            saving: false,
            leaving: false,
            marked: false,
            tick: 0,
            rows: vec![0],
            columns: 0,
            mono: Mono::new(READER_SIZE).map(RefCell::new),
            size: (0.0, 0.0),
            scroll: Scroll::default(),
            shown: Spring::default(),
            bar: Spring::default(),
            awake: Spring::default(),
            caret: Default::default(),
            wish: None,
            form: Form::default(),
            unsaved: Spring::default(),
            whisper: Whisper::default(),
            question: None,
            finding: None,
            shift: false,
            held: false,
            pointer: None,
            errand: None,
            title: None,
            closed: false,
        };
        reader.name();
        reader
    }

    fn name(&mut self) {
        let name = shown(self.file.file_name().unwrap_or_default());
        self.title = Some(match (self.cut, self.marked) {
            (true, _) => format!("{name} (only the first 16 MB)"),
            (_, true) => format!("{name} (edited)"),
            _ => name.into_owned(),
        });
    }

    fn mark(&mut self) {
        let changed = self.draft.is_changed();
        if changed != self.marked {
            self.marked = changed;
            self.unsaved.set_target(f32::from(changed));
            self.form.open(|_| changed);
            self.name();
        }
    }

    fn content(&self) -> f32 {
        self.rows.len() as f32 * self.cell().1 + TOP + FOOT
    }

    fn edit(&mut self, change: impl FnOnce(&mut Draft) -> Option<Change>) {
        if self.cut {
            self.whisper
                .tell("Only a part of this file is open, so it cannot be edited");
            return;
        }
        let Some(change) = change(&mut self.draft) else {
            return;
        };
        rewrap(&mut self.rows, self.draft.text(), self.columns, change);
        self.tick += 1;
        self.scroll.fit(self.content(), self.room());
        self.mark();
        self.follow();
    }

    fn write(&mut self, words: &str) {
        self.edit(|draft| Some(draft.write(words)));
    }

    fn erase(&mut self, place: Range<usize>) {
        let chosen = self.draft.chosen();
        let place = if chosen.is_empty() { place } else { chosen };
        if !place.is_empty() {
            self.edit(|draft| Some(draft.replace(place, "")));
        }
    }

    fn begin_line(&mut self) {
        let from = self.draft.chosen().start;
        let line = &self.draft.text()[self.draft.line_start(from)..from];
        let words = line.trim_start_matches([' ', '\t']);
        let lead = &line[..line.len() - words.len()];
        let words = format!("{}{lead}", self.draft.line_break());
        self.write(&words);
    }

    fn indent(&mut self) {
        let text = self.draft.text();
        let tabs = text.starts_with('\t') || text.contains("\n\t");
        self.write(if tabs { "\t" } else { INDENT });
    }

    fn place_of(&self, at: usize) -> [f32; 2] {
        let row = self.row_of(at);
        let (across, tall) = self.cell();
        [
            self.column_of(row, at) as f32 * across,
            TOP + row as f32 * tall,
        ]
    }

    fn stand(&mut self, jump: bool) {
        let place = self.place_of(self.draft.caret());
        for (spring, value) in self.caret.iter_mut().zip(place) {
            if jump {
                spring.jump(value);
            } else {
                spring.set_target(value);
            }
        }
    }

    fn follow(&mut self) {
        self.wish = None;
        self.reveal();
    }

    fn reveal(&mut self) {
        self.stand(false);
        let (top, tall) = (self.caret[1].target(), self.cell().1);
        self.scroll.reveal(top, top + tall + FOOT - TOP);
    }

    fn go(&mut self, at: usize, extend: bool) {
        self.draft.go(at, extend);
        self.follow();
    }

    fn climb(&mut self, rows: isize, extend: bool) {
        let caret = self.draft.caret();
        let row = self.row_of(caret);
        let column = self.column_of(row, caret);
        let wish = *self.wish.get_or_insert(column);
        let at = match row.checked_add_signed(rows) {
            Some(row) if row < self.rows.len() => self.near(row, wish as f32),
            Some(_) if row + 1 < self.rows.len() => self.near(self.rows.len() - 1, wish as f32),
            None if row > 0 => self.near(0, wish as f32),
            Some(_) => self.draft.text().len(),
            None => 0,
        };
        self.draft.go(at, extend);
        self.reveal();
    }

    fn row_end(&self, at: usize) -> usize {
        let span = self.span(self.row_of(at));
        let words = &self.draft.text()[span.clone()];
        if words.ends_with('\n') {
            self.draft.before(span.end)
        } else if span.end < self.draft.text().len() {
            self.draft.before(span.end).max(span.start)
        } else {
            span.end
        }
    }

    fn save(&mut self, force: bool) {
        if self.saving || !force && !self.draft.is_changed() {
            return;
        }
        self.saving = true;
        self.whisper.hush();
        let version = self.draft.version();
        let (file, text) = (self.file.clone(), self.draft.text().to_owned());
        let (old, stamp) = (self.old, self.stamp);
        let (tell, wake) = (self.tell.clone(), self.wake.clone());
        thread::spawn(move || {
            let saved = pages::save(&file, text, old, stamp, force);
            let _ = tell.send(Heard::Saved(version, saved));
            wake();
        });
    }

    fn saved(&mut self, version: u64, saved: Result<Option<Stamp>, Refusal>) {
        self.saving = false;
        let leaving = std::mem::take(&mut self.leaving);
        match saved {
            Ok(stamp) => {
                self.stamp = stamp;
                self.draft.keep(version);
                self.mark();
                self.closed |= leaving && !self.draft.is_changed();
            }
            Err(Refusal::Changed) => {
                self.leaving = leaving;
                let title = "This file was changed by another program".into();
                let words = "Saving puts your version in its place.";
                let question = Question::new(title, words, &["Cancel", "Replace"], 0);
                self.question = Some((Asked::Replace, question));
            }
            Err(Refusal::Locked) => {
                self.whisper.tell("Not saved, you may only read this file");
            }
            Err(Refusal::Failed(words)) => self.whisper.tell(format!("Not saved: {words}")),
        }
    }

    fn answer(&mut self, answer: Option<usize>) {
        let Some((asked, question)) = &mut self.question else {
            return;
        };
        let Some(answer) = answer else { return };
        question.close();
        match (*asked, answer) {
            (Asked::Leave, 1) => self.closed = true,
            (Asked::Leave, 2) => {
                self.leaving = true;
                self.save(false);
            }
            (Asked::Replace, 1) => self.save(true),
            _ => self.leaving = false,
        }
    }

    fn asking(&mut self) -> Option<&mut Question> {
        let question = self.question.as_mut().map(|(_, question)| question);
        question.filter(|question| question.is_open())
    }

    fn seeking(&mut self) -> Option<&mut Finding> {
        self.finding.as_mut().filter(|it| it.field.is_open())
    }

    fn seek(&mut self) {
        let chosen = &self.draft.text()[self.draft.chosen()];
        let sought = if chosen.contains('\n') || chosen.len() > 80 {
            String::new()
        } else {
            chosen.to_owned()
        };
        if self.seeking().is_none() {
            self.finding = Some(Finding::new(sought));
        } else if let Some(finding) = self.seeking() {
            finding.field.key(Key::Control('a'));
        }
    }

    fn find_next(&mut self, forward: bool, from: usize) {
        let Some(finding) = &self.finding else {
            return;
        };
        let found = &finding.found;
        let at = found.partition_point(|at| (*at as usize) < from);
        let at = if forward {
            found.get(at).or(found.first())
        } else {
            at.checked_sub(1).map_or(found.last(), |at| found.get(at))
        };
        if let Some(at) = at.map(|at| *at as usize) {
            let end = finding.end_of(self.draft.text(), at);
            self.draft.choose(at, end);
            self.follow();
        }
    }

    fn finder(&self) -> Frame {
        let width = FINDER.0.min(self.size.0 - GAP * 2.0);
        [self.size.0 - width - GAP, GAP, width, FINDER.1]
    }

    fn pill(&self) -> Frame {
        let left = ((self.size.0 - PILL.0) / 2.0).round();
        [left, self.size.1 - LOW - PILL.1, PILL.0, PILL.1]
    }

    fn covered(&self, at: Point) -> bool {
        let seeking = self.finding.as_ref().is_some_and(|it| it.field.is_open());
        self.question.is_some()
            || self.marked && holds(self.pill(), at)
            || seeking && holds(self.finder(), at)
    }

    fn copy(&mut self) -> bool {
        let words = self.draft.text()[self.draft.chosen()].to_owned();
        if words.is_empty() {
            return false;
        }
        self.errand = Some(Errand::Offer(
            TEXT.iter().map(|kind| (*kind, words.clone())).collect(),
        ));
        true
    }

    fn command(&mut self, letter: char, shift: bool) -> bool {
        match letter {
            'a' => {
                self.draft.choose(0, self.draft.text().len());
                self.stand(false);
            }
            'c' => {
                self.copy();
            }
            'x' if !self.cut => {
                if self.copy() {
                    self.write("");
                }
            }
            'v' => self.errand = Some(Errand::Fetch(TEXT)),
            'z' if shift => self.edit(Draft::redo),
            'z' => self.edit(Draft::undo),
            'y' => self.edit(Draft::redo),
            's' => self.save(false),
            'f' => self.seek(),
            _ => return false,
        }
        true
    }

    fn walk(&mut self, sign: Keysym, mods: Mods) -> bool {
        let (caret, chosen) = (self.draft.caret(), self.draft.chosen());
        let (word, extend) = (mods.control, mods.shift);
        let page = (self.room() / self.cell().1 - 3.0).max(1.0) as isize;
        let collapse = !chosen.is_empty() && !extend && !word;
        let at = match sign {
            Keysym::Left if collapse => chosen.start,
            Keysym::Right if collapse => chosen.end,
            Keysym::Left if word => self.draft.word_before(caret),
            Keysym::Right if word => self.draft.word_after(caret),
            Keysym::Left => self.draft.before(caret),
            Keysym::Right => self.draft.after(caret),
            Keysym::Home if word => 0,
            Keysym::End if word => self.draft.text().len(),
            Keysym::Home => self.rows[self.row_of(caret)] as usize,
            Keysym::End => self.row_end(caret),
            Keysym::Up | Keysym::Down | Keysym::Page_Up | Keysym::Page_Down => {
                self.climb(
                    match sign {
                        Keysym::Up => -1,
                        Keysym::Down => 1,
                        Keysym::Page_Up => -page,
                        _ => page,
                    },
                    extend,
                );
                return true;
            }
            _ => return false,
        };
        self.go(at, extend);
        true
    }

    fn typed(&mut self, stroke: &Stroke) -> bool {
        let caret = self.draft.caret();
        match stroke.sign {
            Keysym::Return | Keysym::KP_Enter => self.begin_line(),
            Keysym::Tab => self.indent(),
            Keysym::BackSpace if stroke.mods.control => {
                self.erase(self.draft.word_before(caret)..caret);
            }
            Keysym::Delete | Keysym::KP_Delete if stroke.mods.control => {
                self.erase(caret..self.draft.word_after(caret));
            }
            Keysym::BackSpace => self.erase(self.draft.before(caret)..caret),
            Keysym::Delete | Keysym::KP_Delete => self.erase(caret..self.draft.after(caret)),
            _ if stroke.mods.control => {
                let letter = stroke.sign.key_char().map(|it| it.to_ascii_lowercase());
                return letter.is_some_and(|it| self.command(it, stroke.mods.shift));
            }
            _ if stroke.words.is_empty() || stroke.words.contains(char::is_control) => {
                return false;
            }
            _ => self.write(stroke.words),
        }
        true
    }

    fn find_stroke(&mut self, stroke: &Stroke) -> bool {
        let chosen = self.draft.chosen();
        match stroke.sign {
            Keysym::Return | Keysym::KP_Enter if stroke.mods.shift => {
                self.find_next(false, chosen.start);
            }
            Keysym::Return | Keysym::KP_Enter => self.find_next(true, chosen.end),
            Keysym::Escape => {
                if let Some(finding) = self.seeking() {
                    finding.field.close();
                }
            }
            _ if stroke.mods.control => {
                let letter = stroke.sign.key_char().map(|it| it.to_ascii_lowercase());
                return letter
                    .filter(|it| matches!(it, 'f' | 's' | 'v'))
                    .is_some_and(|it| self.command(it, false));
            }
            _ => return false,
        }
        true
    }

    fn cell(&self) -> (f32, f32) {
        let cell = self
            .mono
            .as_ref()
            .map_or((8, 18), |mono| mono.borrow().cell);
        (cell.0 as f32, cell.1 as f32)
    }

    fn left(&self) -> f32 {
        let taken = self.columns as f32 * self.cell().0;
        ((self.size.0 - taken) / 2.0).max(MARGIN).round()
    }

    fn room(&self) -> f32 {
        self.size.1
    }

    fn fit(&mut self) {
        let (across, tall) = self.cell();
        let columns = ((self.size.0 - MARGIN * 2.0) / across).max(1.0) as usize;
        let columns = columns.min(READER_COLUMNS);
        if columns != self.columns {
            let top = self.scroll.goal();
            let row = ((top / tall) as usize).min(self.rows.len() - 1);
            let (at, rest) = (self.rows[row], top - row as f32 * tall);
            self.columns = columns;
            self.rows = wrap(self.draft.text(), columns);
            self.scroll.fit(self.content(), self.room());
            self.scroll
                .leap(self.row_of(at as usize) as f32 * tall + rest);
            self.wish = None;
            self.stand(true);
        } else {
            self.scroll.fit(self.content(), self.room());
        }
    }

    fn row_of(&self, at: usize) -> usize {
        self.rows.partition_point(|row| *row as usize <= at) - 1
    }

    fn span(&self, row: usize) -> Range<usize> {
        let end = self.rows.get(row + 1).map(|end| *end as usize);
        self.rows[row] as usize..end.unwrap_or(self.draft.text().len())
    }

    fn column_of(&self, row: usize, at: usize) -> usize {
        let words = &self.draft.text()[self.rows[row] as usize..at];
        words
            .chars()
            .fold(0, |column, letter| column + room_of(letter, column))
    }

    fn at(&self, (x, y): Point) -> usize {
        let (across, tall) = self.cell();
        let row = ((y + self.scroll.offset() - TOP) / tall).floor();
        if row < 0.0 {
            return 0;
        }
        if row as usize >= self.rows.len() {
            return self.draft.text().len();
        }
        self.near(row as usize, (x - self.left()) / across)
    }

    fn near(&self, row: usize, wanted: f32) -> usize {
        let span = self.span(row);
        let text = self.draft.text();
        let (mut column, mut at) = (0, span.start);
        while at < span.end {
            if text[at..].starts_with(['\r', '\n']) {
                return at;
            }
            let next = self.draft.after(at);
            let takes = room_of(text[at..].chars().next().unwrap_or(' '), column);
            let last = next == span.end && next < text.len();
            if wanted < column as f32 + takes as f32 / 2.0 || last {
                return at;
            }
            column += takes;
            at = next;
        }
        span.end
    }

    fn pull(&self) -> f32 {
        let Some((_, y)) = self.pointer.filter(|_| self.held) else {
            return 0.0;
        };
        let past = y.min(0.0) + (y - self.room()).max(0.0);
        let edge = if past < 0.0 {
            self.scroll.goal() > 0.0
        } else {
            !self.scroll.at_end()
        };
        if edge { past * PULL } else { 0.0 }
    }

    fn draw_rows(&self, sheet: &mut Sheet) {
        let Some(mono) = &self.mono else { return };
        let (across, tall) = self.cell();
        let offset = self.scroll.offset().round();
        let first = ((offset - TOP) / tall).max(0.0) as usize;
        let shown = (self.room() / tall) as usize + 2;
        let (left, picked) = (self.left(), self.draft.chosen());
        let text = self.draft.text();
        let theme = theme();
        let chosen = shade(ground(self.awake.value), theme.accent, CHOSEN);
        let finding = self.finding.as_ref();
        let marked = finding.map_or(0.0, |it| it.field.shown());
        for row in first..(first + shown).min(self.rows.len()) {
            let span = self.span(row);
            let y = TOP + row as f32 * tall - offset;
            for (from, to) in finding.map_or(Vec::new(), |it| it.within(text, &span)) {
                let start = self.column_of(row, from) as f32;
                let end = self.column_of(row, to) as f32;
                let frame = [left + start * across, y, (end - start) * across, tall];
                sheet.panel(frame, 3.0, theme.accent, FOUND * marked);
            }
            let (from, to) = (picked.start.max(span.start), picked.end.min(span.end));
            if from < to {
                let start = self.column_of(row, from) as f32;
                let ends = text[from..to].ends_with('\n');
                let end = self.column_of(row, to) as f32 + if ends { 0.6 } else { 0.0 };
                let frame = [left + start * across, y, (end - start) * across, tall];
                sheet.panel(frame, 0.0, chosen, 1.0);
            }
            let words = text[span].trim_end();
            if words.is_empty() {
                continue;
            }
            let mut look = DefaultHasher::new();
            (words, theme.text).hash(&mut look);
            let frame = [left, y, self.columns as f32 * across, tall];
            sheet.stamp(frame, look.finish(), |canvas, frame, opacity| {
                let place = (frame[0].round() as i32, frame[1].round() as i32);
                paint(&mut mono.borrow_mut(), canvas, words, place, opacity);
            });
        }
    }

    fn draw_caret(&self, sheet: &mut Sheet) {
        let shown = self.awake.value.clamp(0.0, 1.0);
        let [x, y] = [self.caret[0].value, self.caret[1].value];
        let y = y - self.scroll.offset().round();
        let frame = [
            self.left() + x - CARET / 2.0,
            y + 1.0,
            CARET,
            self.cell().1 - 2.0,
        ];
        sheet.panel(frame, 1.0, theme().accent, shown);
    }

    fn draw_pill(&self, sheet: &mut Sheet) {
        let shown = self.unsaved.value.clamp(0.0, 1.0);
        let [x, y, width, height] = self.pill();
        self.whisper
            .draw(sheet, (self.size.0 / 2.0, y - GAP - 34.0 * shown.min(1.0)));
        if shown <= 0.0 {
            return;
        }
        let before = (sheet.opacity, sheet.shift);
        sheet.opacity *= shown;
        sheet.shift.1 += ((1.0 - shown) * GAP).round();
        lift(sheet, [x, y, width, height], height / 2.0, 1.0);
        let look = style(13.0, Weight::MEDIUM, theme().muted, Align::Start);
        sheet.text("Not saved", (x + 20.0, y + height / 2.0), look, 1.0);
        self.form.draw(sheet, Spot::Save, theme().card, 1.0);
        (sheet.opacity, sheet.shift) = before;
    }

    fn draw_finder(&self, sheet: &mut Sheet) {
        let Some(finding) = &self.finding else {
            return;
        };
        let shown = finding.field.shown();
        let before = (sheet.opacity, sheet.shift);
        sheet.opacity *= shown;
        sheet.shift.1 -= ((1.0 - shown) * GAP).round();
        let card = self.finder();
        lift(sheet, card, 14.0, 1.0);
        finding.field.draw(sheet);
        let look = style(12.0, Weight::MEDIUM, theme().muted, Align::End);
        let place = (card[0] + card[2] - 14.0, card[1] + card[3] / 2.0);
        sheet.text(&finding.note, place, look, 1.0);
        (sheet.opacity, sheet.shift) = before;
    }
}

impl App for Reader {
    fn arrange(&mut self, text: &mut Text) {
        let [x, y, width, height] = self.finder();
        let mut jump = false;
        if let Some(finding) = &mut self.finding {
            jump = finding.refresh(self.draft.text(), self.tick) && finding.field.is_open();
        }
        if jump {
            self.find_next(true, self.draft.chosen().start);
        }
        if let Some(finding) = &mut self.finding {
            finding.count(&self.draft.chosen());
            let field = [x + 8.0, y + 8.0, (width - 122.0).max(40.0), height - 16.0];
            finding.field.arrange(text, field);
        }
        if let Some((_, question)) = &mut self.question {
            question.arrange(text, self.size);
        }
    }

    fn draw(&self, sheet: &mut Sheet) {
        let whole = [0.0, 0.0, self.size.0, self.size.1];
        sheet.ground(whole, 0.0, ground(self.awake.value));
        let shown = self.shown.value.clamp(0.0, 1.0);
        if let Some(words) = self.trouble {
            let look = style(14.0, Weight::MEDIUM, theme().muted, Align::Center);
            let place = (self.size.0 / 2.0, self.size.1 / 2.0);
            sheet.text(words, place, look, shown);
            return;
        }
        sheet.opacity = shown;
        self.draw_rows(sheet);
        if self.ready {
            self.draw_caret(sheet);
        }
        sheet.opacity = 1.0;
        if let Some((start, share)) = self.scroll.bar() {
            let room = self.room() - 8.0;
            let long = (share * room).max(BAR_LEAST).min(room);
            let way = start / (1.0 - share).max(f32::EPSILON);
            let y = 4.0 + way * (room - long);
            let frame = [self.size.0 - BAR_WIDTH - 4.0, y, BAR_WIDTH, long];
            let shown = 0.3 * self.bar.value;
            sheet.panel(frame, BAR_WIDTH / 2.0, theme().text, shown);
        }
        self.draw_pill(sheet);
        self.draw_finder(sheet);
        if let Some((_, question)) = &self.question {
            question.draw(sheet);
        }
    }

    fn step(&mut self, elapsed: f32) {
        let pull = self.pull();
        if let Some(at) = self.pointer.filter(|_| pull != 0.0) {
            self.scroll.leap(self.scroll.goal() + pull * elapsed);
            self.draft.go(self.at(at), true);
            self.stand(false);
        }
        self.scroll.step(elapsed);
        for spring in [
            &mut self.shown,
            &mut self.bar,
            &mut self.awake,
            &mut self.unsaved,
        ] {
            spring.step(elapsed);
        }
        for spring in &mut self.caret {
            spring.step_pixels(elapsed);
        }
        self.form.step(elapsed);
        self.whisper.step(elapsed);
        if let Some((_, question)) = &mut self.question {
            question.step(elapsed);
        }
        self.question.take_if(|(_, question)| question.closed());
        if let Some(finding) = &mut self.finding {
            finding.field.step(elapsed);
        }
        self.finding.take_if(|finding| finding.field.closed());
    }

    fn settled(&self) -> bool {
        self.pull() == 0.0
            && self.scroll.settled()
            && [&self.shown, &self.bar, &self.awake, &self.unsaved]
                .into_iter()
                .chain(&self.caret)
                .all(Spring::settled)
            && self.form.settled()
            && self.whisper.settled()
            && self.question.as_ref().is_none_or(|(_, it)| it.settled())
            && self.finding.as_ref().is_none_or(|it| it.field.settled())
    }

    fn closed(&self) -> bool {
        self.closed
    }

    fn keeps_drafts(&self) -> bool {
        true
    }

    fn set_aside(&mut self) {
        if self.closed || !self.draft.is_changed() {
            return;
        }
        let text = self.draft.text().to_owned();
        if let Err(error) = pages::rescue(&self.file, text, self.old) {
            log!("the unsaved words are lost: {error}");
        }
    }

    fn may_close(&mut self) -> bool {
        if self.closed || !self.draft.is_changed() {
            return true;
        }
        if self.asking().is_none() {
            let title = "Save your changes?".into();
            let words = "Without saving, everything since the last save is lost.";
            let buttons = &["Keep open", "Discard", "Save"];
            let question = Question::new(title, words, buttons, 2);
            self.question = Some((Asked::Leave, question));
        }
        false
    }

    fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
        self.fit();
        let [x, y, width, height] = self.pill();
        let edge = (height - SAVE.1) / 2.0;
        let frame = [x + width - SAVE.0 - edge, y + edge, SAVE.0, SAVE.1];
        let place = Place::new(frame, SAVE.1 / 2.0).still();
        self.form
            .lay(vec![(Spot::Save, Kind::Button("Save"), place)]);
        let marked = self.marked;
        self.form.open(|_| marked);
    }

    fn activate(&mut self, active: bool) {
        self.awake.set_target(f32::from(active));
    }

    fn title(&mut self) -> Option<String> {
        self.title.take()
    }

    fn hold(&mut self, held: Held) {
        self.shift = held.shift;
    }

    fn hand(&self) -> Hand {
        let free = self.pointer.is_some_and(|at| !self.covered(at));
        if self.ready && free {
            Hand::Text
        } else {
            Hand::Arrow
        }
    }

    fn point(&mut self, at: Option<Point>) {
        self.pointer = at;
        self.bar.set_target(f32::from(at.is_some()));
        if let Some(question) = self.asking() {
            question.point(at);
            return;
        }
        self.form.point(at);
        if let Some(at) = at.filter(|_| self.held) {
            self.draft.go(self.at(at), true);
            self.stand(false);
        }
    }

    fn press(&mut self, at: Point) {
        self.pointer = Some(at);
        if let Some(question) = self.asking() {
            let answer = question.press(at);
            self.answer(answer);
        } else if self.covered(at) {
            if self.form.press(at).is_some() {
                self.save(false);
            } else if let Some(finding) = self.seeking().filter(|it| it.field.holds(at)) {
                finding.field.press(at);
            }
        } else if self.ready {
            if let Some(finding) = self.seeking() {
                finding.field.close();
            }
            self.held = true;
            self.wish = None;
            self.draft.go(self.at(at), self.shift);
            self.stand(false);
        }
    }

    fn press_twice(&mut self, at: Point) {
        if self.covered(at) || !self.ready {
            self.press(at);
            return;
        }
        self.held = false;
        let word = self.draft.word_at(self.at(at));
        self.draft.choose(word.start, word.end);
        self.stand(false);
    }

    fn release(&mut self) {
        if let Some(question) = self.asking() {
            question.release();
        }
        self.form.release();
        self.held = false;
        let chosen = self.draft.chosen();
        if !chosen.is_empty() && self.errand.is_none() {
            let words = self.draft.text()[chosen].to_owned();
            self.errand = Some(Errand::OfferChosen(words));
        }
    }

    fn button(&mut self, button: Button, down: bool, at: Point, _: Mods) -> bool {
        if button != Button::Middle || self.covered(at) || !self.ready {
            return false;
        }
        if down {
            self.go(self.at(at), false);
            self.errand = Some(Errand::FetchChosen);
        }
        true
    }

    fn paste(&mut self, piece: Option<Piece>) {
        let Some((_, words)) = piece.filter(|_| self.ready) else {
            return;
        };
        if let Some(finding) = self.seeking() {
            finding.field.write(&words);
        } else {
            let ours = self.draft.line_break();
            let words = words.replace("\r\n", "\n");
            self.write(&if ours == "\n" {
                words
            } else {
                words.replace('\n', ours)
            });
        }
    }

    fn scroll(&mut self, turn: Turn) {
        if self.question.is_none() {
            self.scroll.turn(turn);
        }
    }

    fn stroke(&mut self, stroke: &Stroke) -> bool {
        let mods = stroke.mods;
        if stroke.phase == Phase::Up || mods.logo || mods.alt || !self.ready {
            return false;
        }
        if self.asking().is_some() {
            return false;
        }
        self.whisper.hush();
        if self.seeking().is_some() {
            return self.find_stroke(stroke);
        }
        let again = stroke.phase == Phase::Again;
        if again && mods.control && matches!(stroke.sign, Keysym::s | Keysym::f | Keysym::v) {
            return true;
        }
        self.walk(stroke.sign, mods) || self.typed(stroke)
    }

    fn key(&mut self, key: Key) {
        if let Some(question) = self.asking() {
            let answer = if key == Key::Close {
                Some(0)
            } else {
                question.key(key)
            };
            self.answer(answer);
        } else if let Some(finding) = self.seeking() {
            finding.field.key(key);
        } else if key == Key::Close {
            let chosen = self.draft.chosen();
            if !chosen.is_empty() {
                self.draft.go(self.draft.caret(), false);
            } else if self.may_close() {
                self.closed = true;
            }
        }
    }

    fn errand(&mut self) -> Option<Errand> {
        self.errand.take()
    }

    fn woken(&mut self) {
        while let Ok(heard) = self.heard.try_recv() {
            match heard {
                Heard::Page(Ok(page)) => {
                    self.draft = Draft::new(page.text);
                    (self.cut, self.old, self.stamp) = (page.cut, page.old, page.stamp);
                    self.ready = true;
                    self.columns = 0;
                    self.fit();
                    self.name();
                    self.shown.set_target(1.0);
                }
                Heard::Page(Err(words)) => {
                    self.trouble = Some(words);
                    self.shown.set_target(1.0);
                }
                Heard::Saved(version, saved) => self.saved(version, saved),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::Arc,
        time::{Duration, Instant},
    };

    use super::*;
    use crate::{config::READER_BYTES, desk::Desk};

    struct Sheets {
        desk: Desk<Reader>,
        file: PathBuf,
    }

    impl Drop for Sheets {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.file);
        }
    }

    impl Sheets {
        fn new(name: &str, content: Option<&[u8]>) -> Self {
            let file =
                std::env::temp_dir().join(format!("euphony-text-{name}-{}", std::process::id()));
            let _ = fs::remove_file(&file);
            if let Some(content) = content {
                fs::write(&file, content).unwrap();
            }
            let desk = Desk::new(Reader::new(Arc::new(|| {}), file.clone()));
            let mut sheets = Self { desk, file };
            sheets.until(|app| app.shown.target() == 1.0);
            sheets
        }

        fn until(&mut self, reached: impl Fn(&Reader) -> bool) {
            let begun = Instant::now();
            while !reached(&self.desk.app) {
                assert!(begun.elapsed() < Duration::from_secs(20));
                thread::sleep(Duration::from_millis(2));
                self.desk.app.woken();
            }
            self.desk.rest();
        }

        fn hit(&mut self, sign: Keysym, words: &str, control: bool, shift: bool) {
            let mods = Mods {
                control,
                shift,
                ..Mods::default()
            };
            let taken = self.desk.app.stroke(&Stroke {
                sign,
                code: 0,
                words,
                mods,
                phase: Phase::Down,
            });
            if !taken {
                let key = match sign {
                    Keysym::Escape => Key::Close,
                    Keysym::Return => Key::Press,
                    _ => Key::Letter(words.chars().next().unwrap()),
                };
                self.desk.app.key(key);
            }
            self.desk.rest();
        }

        fn tap(&mut self, sign: Keysym) {
            self.hit(sign, "", false, false);
        }

        fn control(&mut self, sign: Keysym) {
            self.hit(sign, "", true, false);
        }

        fn write(&mut self, words: &str) {
            for letter in words.chars() {
                let sign = Keysym::from_char(letter);
                self.hit(sign, letter.encode_utf8(&mut [0; 4]), false, false);
            }
        }

        fn text(&self) -> &str {
            self.desk.app.draft.text()
        }

        fn kept(&self) -> String {
            fs::read_to_string(&self.file).unwrap()
        }

        fn place(&self, column: f32, row: f32) -> Point {
            let app = &self.desk.app;
            let (across, tall) = app.cell();
            (app.left() + column * across, TOP + (row + 0.5) * tall)
        }

        fn save(&mut self) {
            self.control(Keysym::s);
            self.until(|app| !app.saving);
        }
    }

    fn rows(text: &str, columns: usize) -> Vec<&str> {
        let starts = wrap(text, columns);
        let ends = starts.iter().skip(1).copied().chain([text.len() as u32]);
        starts
            .iter()
            .zip(ends)
            .map(|(from, to)| &text[*from as usize..to as usize])
            .collect()
    }

    #[test]
    fn lines_break_between_words_and_lose_nothing() {
        assert_eq!(rows("", 10), [""]);
        assert_eq!(rows("one\ntwo\n", 10), ["one\n", "two\n", ""]);
        assert_eq!(rows("one two three", 8), ["one two ", "three"]);
        assert_eq!(rows("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(rows("日本語", 4), ["日本", "語"]);
        assert_eq!(rows("a\tb\tc", 6), ["a\t", "b\tc"]);
        let long = "some words, é and 日本 mixed\r\n".repeat(40);
        for columns in 1..40 {
            assert_eq!(rows(&long, columns).concat(), long);
        }
    }

    #[test]
    fn folding_only_the_edited_lines_gives_the_same_rows() {
        let mut seed = 7_u64;
        let mut dice = |most: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % most as u64) as usize
        };
        let pieces = [
            "",
            "\n",
            "a",
            "two words ",
            "é\n\n日本",
            "\r\n",
            "\t",
            "x\n",
        ];
        let mut draft = Draft::new("some words to fold\nand more\n".repeat(4));
        let mut folded = wrap(draft.text(), 9);
        for _ in 0..4000 {
            let mut edge = |text: &str| text.floor_char_boundary(dice(text.len() + 1));
            let (one, other) = (edge(draft.text()), edge(draft.text()));
            let far = one.min(other) + (one.max(other) - one.min(other)).min(20);
            let far = draft.text().floor_char_boundary(far).max(one.min(other));
            let change = match dice(5) {
                0 => draft.undo(),
                1 => draft.redo(),
                _ => Some(draft.replace(one.min(other)..far, pieces[dice(pieces.len())])),
            };
            if let Some(change) = change {
                rewrap(&mut folded, draft.text(), 9, change);
            }
            assert_eq!(folded, wrap(draft.text(), 9), "{:?}", draft.text());
        }
    }

    #[test]
    fn words_are_chosen_and_copied() {
        let mut sheets = Sheets::new("copy", Some(b"first line\nsecond_word here\n"));
        let places = [(6.0, 0.0), (6.0, 1.0), (3.0, 1.0)].map(|(x, y)| sheets.place(x, y));
        sheets.desk.app.press(places[0]);
        sheets.desk.app.point(Some(places[1]));
        sheets.desk.app.release();
        let chosen = Errand::OfferChosen("line\nsecond".into());
        assert_eq!(sheets.desk.app.errand(), Some(chosen));
        sheets.desk.app.press(places[2]);
        sheets.desk.app.press_twice(places[2]);
        sheets.control(Keysym::c);
        let Some(Errand::Offer(pieces)) = sheets.desk.app.errand() else {
            panic!("nothing was copied");
        };
        assert!(pieces.iter().all(|(_, words)| words == "second_word"));
        sheets.tap(Keysym::Escape);
        assert!(!sheets.desk.app.closed());
        sheets.control(Keysym::c);
        assert_eq!(sheets.desk.app.errand(), None);
        sheets.tap(Keysym::Escape);
        assert!(sheets.desk.app.closed());
    }

    #[test]
    fn typing_is_kept_only_when_it_is_saved() {
        let mut sheets = Sheets::new("save", Some(b"\tone\n"));
        sheets.tap(Keysym::End);
        sheets.tap(Keysym::Return);
        sheets.write("two é");
        assert_eq!(sheets.text(), "\tone\n\ttwo é\n");
        let title = sheets.desk.app.title().unwrap();
        assert!(title.ends_with(" (edited)"), "{title}");
        assert_eq!(sheets.kept(), "\tone\n");
        assert!(!sheets.desk.app.may_close());
        sheets.desk.rest();
        sheets.tap(Keysym::Escape);
        assert!(!sheets.desk.app.closed() && sheets.desk.app.question.is_none());
        sheets.save();
        assert_eq!(sheets.kept(), sheets.text());
        assert!(!sheets.desk.app.title().unwrap().contains("edited"));
        sheets.write("!");
        sheets.control(Keysym::z);
        assert!(sheets.desk.app.may_close());
    }

    #[test]
    fn the_save_button_and_the_question_save_too() {
        let mut sheets = Sheets::new("button", None);
        sheets.write("new");
        assert!(!sheets.file.exists());
        let [x, y, ..] = sheets.desk.app.form.frame(Spot::Save).unwrap();
        sheets.desk.click((x + 10.0, y + 10.0));
        sheets.until(|app| !app.saving);
        assert_eq!(sheets.kept(), "new");
        sheets.write("er");
        assert!(!sheets.desk.app.may_close());
        sheets.desk.rest();
        sheets.tap(Keysym::Return);
        sheets.until(|app| app.closed);
        assert_eq!(sheets.kept(), "newer");
    }

    #[test]
    fn another_program_is_not_overwritten_unasked() {
        let mut sheets = Sheets::new("others", Some(b"one"));
        sheets.write("my ");
        fs::write(&sheets.file, "somebody else").unwrap();
        sheets.save();
        assert_eq!(sheets.kept(), "somebody else");
        sheets.tap(Keysym::Return);
        assert_eq!(sheets.kept(), "somebody else");
        sheets.save();
        sheets.desk.app.key(Key::Right);
        sheets.tap(Keysym::Return);
        sheets.until(|app| !app.saving);
        assert_eq!(sheets.kept(), "my one");
    }

    #[test]
    fn the_caret_walks_like_everywhere_else() {
        let long = "words ".repeat(40);
        let content = format!("{long}\r\nab\r\nlonger line\r\n");
        let mut sheets = Sheets::new("walk", Some(content.as_bytes()));
        let caret = |sheets: &Sheets| sheets.desk.app.draft.caret();
        sheets.tap(Keysym::End);
        let end = caret(&sheets);
        assert!(end > 60 && sheets.desk.app.row_of(end) == 0);
        sheets.tap(Keysym::Home);
        assert_eq!(caret(&sheets), 0);
        sheets.control(Keysym::End);
        assert_eq!(caret(&sheets), content.len());
        sheets.tap(Keysym::Up);
        sheets.tap(Keysym::End);
        let far = caret(&sheets);
        assert!(content[..far].ends_with("longer line"));
        sheets.tap(Keysym::Up);
        assert!(content[..caret(&sheets)].ends_with("\nab"));
        sheets.tap(Keysym::Down);
        assert_eq!(caret(&sheets), far);
        sheets.hit(Keysym::Left, "", true, true);
        assert_eq!(&content[sheets.desk.app.draft.chosen()], "line");
        sheets.write("X");
        assert!(sheets.text().ends_with("longer X\r\n"));
        sheets.tap(Keysym::Return);
        assert!(sheets.text().ends_with("longer X\r\n\r\n"));
        let at = sheets.place(70.0, 5.0);
        sheets.desk.click(at);
        assert!(caret(&sheets) <= sheets.text().len());
    }

    #[test]
    fn clicking_past_the_end_of_a_line_stays_on_it() {
        let mut sheets = Sheets::new("past", Some(b"one\ntwo\n"));
        for (row, end) in [(0.0, 3), (1.0, 7), (2.0, 8), (9.0, 8)] {
            let at = sheets.place(40.0, row);
            sheets.desk.click(at);
            assert_eq!(sheets.desk.app.draft.caret(), end);
        }
    }

    #[test]
    fn words_are_found_one_after_another() {
        let content = "One two one\nTWO éone\n";
        let mut sheets = Sheets::new("find", Some(content.as_bytes()));
        sheets.control(Keysym::f);
        sheets.write("one");
        let chosen = |sheets: &Sheets| sheets.desk.app.draft.chosen();
        let note = |sheets: &Sheets| sheets.desk.app.finding.as_ref().unwrap().note.clone();
        assert_eq!((chosen(&sheets), note(&sheets)), (0..3, "1 of 3".into()));
        sheets.tap(Keysym::Return);
        assert_eq!((chosen(&sheets), note(&sheets)), (8..11, "2 of 3".into()));
        sheets.tap(Keysym::Return);
        sheets.tap(Keysym::Return);
        assert_eq!(chosen(&sheets), 0..3);
        sheets.hit(Keysym::Return, "", false, true);
        assert_eq!(&content[chosen(&sheets)], "one");
        sheets.write("X");
        assert_eq!(note(&sheets), "Nothing found");
        assert_eq!(sheets.text(), content);
        sheets.tap(Keysym::Escape);
        assert!(sheets.desk.app.finding.is_none() && !sheets.desk.app.closed());
        assert_eq!(search("aaaa", "aa"), [0, 2]);
        assert_eq!(search("TWO two", "TWO"), [0]);
    }

    #[test]
    fn pasting_follows_the_file_and_undo_takes_it_back() {
        let mut sheets = Sheets::new("paste", Some(b"a\r\n"));
        let piece = Some((TEXT[0], "x\ny\r\nz".to_owned()));
        sheets.desk.app.paste(piece);
        sheets.desk.rest();
        assert_eq!(sheets.text(), "x\r\ny\r\nza\r\n");
        sheets.control(Keysym::z);
        assert_eq!(sheets.text(), "a\r\n");
        sheets.hit(Keysym::Z, "", true, true);
        assert_eq!(sheets.text(), "x\r\ny\r\nza\r\n");
    }

    #[test]
    fn the_place_is_kept_when_the_window_changes() {
        let line = |index: usize| format!("line {index} {}\n", "with some words ".repeat(8));
        let content: String = (0..400).map(line).collect();
        let mut sheets = Sheets::new("place", Some(content.as_bytes()));
        let desk = &mut sheets.desk;
        desk.app.scroll(Turn::Wheel(40.0));
        desk.rest();
        let top = |app: &Reader| {
            let row = (app.scroll.offset() / app.cell().1) as usize;
            app.rows[row] as usize
        };
        let before = top(&desk.app);
        desk.resize((500, 560));
        assert!(before.abs_diff(top(&desk.app)) < 60);
        sheets.control(Keysym::End);
        let desk = &mut sheets.desk;
        assert!(desk.app.scroll.below() < 1.0);
        desk.app.press((200.0, 300.0));
        desk.app.point(Some((200.0, -40.0)));
        let start = desk.app.scroll.offset();
        for _ in 0..30 {
            desk.frame();
        }
        assert!(desk.app.scroll.offset() < start);
        desk.app.release();
        desk.rest();
    }

    #[test]
    fn what_is_not_text_is_told() {
        let bytes = Sheets::new("bytes", Some(&[1, 0, 2]));
        assert!(bytes.desk.app.trouble.is_some());
        let old = Sheets::new("old", Some(&[b'c', b'a', b'f', 0xe9]));
        assert_eq!(old.text(), "café");
        let long = "é".repeat(READER_BYTES as usize / 2 + 9);
        let mut long = Sheets::new("long", Some(long.as_bytes()));
        assert!(long.desk.app.cut && long.text().len() as u64 == READER_BYTES);
        long.write("x");
        assert!(!long.desk.app.draft.is_changed());
        assert!(long.desk.app.whisper.words().is_some());
        let folder = pages::read(std::path::Path::new("/dev/null"));
        assert_eq!(folder, Err("This is not a file with words"));
    }

    #[test]
    fn typing_stays_quick_in_a_big_file() {
        let content = "a line with some words in it\n".repeat(400_000);
        let mut sheets = Sheets::new("big", Some(content.as_bytes()));
        let begun = Instant::now();
        for _ in 0..20 {
            sheets.desk.app.write("x");
        }
        let letter = begun.elapsed() / 20;
        assert!(letter < Duration::from_millis(100), "{letter:?}");
    }
}
