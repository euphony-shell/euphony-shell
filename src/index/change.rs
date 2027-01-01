use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};

use cosmic_text::Weight;

use super::{EDGE, FOOT, Index, Phrase, Spot, bars::facts_room, name_of};
use crate::{
    app::{Key, Point},
    clip::{Errand, FILES, Load, Piece, TEXT},
    config::{INK_HEAT, INK_REST, PROGRESS_PATIENCE, PROGRESS_PULSE},
    field::Field,
    folder::Shape,
    hands::{Answer, Choice, Deed, Hands, Outcome, Word},
    leaf::Look,
    menu::{Menu, Row},
    paths::stem,
    pictures::{self, Heard},
    question::Question,
    rooms::Room,
    sheet::{Frame, Sheet},
    spring::Spring,
    text::{Align, Text},
    theme::{shade, theme},
    wallpaper,
    widgets::{Icon, icon_sized, style},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Open,
    Rename,
    Copy,
    Cut,
    Paste,
    Details,
    Wallpaper,
    Discard,
    Create,
    Write,
    Undo,
    Restore,
    Erase,
    Empty,
}

struct Naming {
    path: PathBuf,
    field: Field,
}

enum Asked {
    Clash,
    Erase(Vec<PathBuf>),
    Run(PathBuf),
}

enum Pasting {
    Files(PathBuf),
    Name,
}

#[derive(Default)]
struct Progress {
    words: Phrase,
    share: Spring,
    shown: Spring,
    since: Option<Instant>,
    told: Option<(u32, Instant)>,
}

impl Progress {
    fn report(&mut self, name: &str, share: f32) -> Option<String> {
        let now = Instant::now();
        let percent = (share * 100.0) as u32;
        let since = *self.since.get_or_insert(now);
        let news = self.told.is_none_or(|(known, when)| {
            known != percent || now.duration_since(when) >= PROGRESS_PULSE
        });
        if now.duration_since(since) < PROGRESS_PATIENCE || !news {
            return None;
        }
        self.told = Some((percent, now));
        let name: String = name.chars().filter(|letter| !letter.is_control()).collect();
        Some(format!("copying {percent} {name}"))
    }

    fn end(&mut self) -> Option<String> {
        self.since = None;
        self.told.take().map(|_| "copied".into())
    }
}

pub(super) struct Changes {
    pub hands: Hands,
    naming: Option<Naming>,
    menu: Option<Menu<Act>>,
    question: Option<(Question, Asked)>,
    answered: Option<Question>,
    progress: Progress,
    awaited: Option<(Vec<PathBuf>, bool)>,
    pasting: Option<Pasting>,
    pub errand: Option<Errand>,
    pub report: Option<String>,
}

impl Changes {
    pub fn new(hands: Hands) -> Self {
        Self {
            hands,
            naming: None,
            menu: None,
            question: None,
            answered: None,
            progress: Progress::default(),
            awaited: None,
            pasting: None,
            errand: None,
            report: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.progress.shown.target() == 1.0
    }

    pub fn covers(&self) -> bool {
        self.question.is_some() || self.menu.as_ref().is_some_and(Menu::is_open)
    }

    pub fn names_at(&self, at: Point) -> bool {
        let naming = self.naming.as_ref();
        naming.is_some_and(|naming| naming.field.is_open() && naming.field.holds(at))
    }

    pub fn forget(&mut self) {
        self.awaited = None;
    }

    pub fn leave(&mut self) {
        self.forget();
        if let Some(naming) = &mut self.naming {
            naming.field.close();
        }
        if let Some(menu) = &mut self.menu {
            menu.close();
        }
    }

    fn field(&mut self) -> Option<&mut Naming> {
        self.naming.as_mut().filter(|naming| naming.field.is_open())
    }

    pub fn step(&mut self, elapsed: f32) {
        if let Some(naming) = &mut self.naming {
            naming.field.step(elapsed);
        }
        if let Some(menu) = &mut self.menu {
            menu.step(elapsed);
        }
        let question = self.question.as_mut().map(|(question, _)| question);
        for question in question.into_iter().chain(&mut self.answered) {
            question.step(elapsed);
        }
        let Progress {
            words,
            share,
            shown,
            ..
        } = &mut self.progress;
        for spring in [&mut words.shown, share, shown] {
            spring.step(elapsed);
        }
        self.naming.take_if(|naming| naming.field.closed());
        self.menu.take_if(|menu| menu.closed());
        self.answered.take_if(|question| question.closed());
    }

    pub fn settled(&self) -> bool {
        let Progress {
            words,
            share,
            shown,
            ..
        } = &self.progress;
        let question = self.question.as_ref().map(|(question, _)| question);
        let mut questions = question.into_iter().chain(&self.answered);
        [&words.shown, share, shown]
            .into_iter()
            .all(Spring::settled)
            && questions.all(Question::settled)
            && self.menu.as_ref().is_none_or(Menu::settled)
            && self
                .naming
                .as_ref()
                .is_none_or(|naming| naming.field.settled())
    }
}

fn quoted(path: &Path) -> String {
    format!("“{}”", name_of(path))
}

pub(super) fn called(paths: &[PathBuf]) -> String {
    match paths {
        [path] => quoted(path),
        _ => format!("{} items", paths.len()),
    }
}

impl Index {
    pub(super) fn picked_paths(&self) -> Vec<PathBuf> {
        let leaf = self.leaf.iter();
        let picked = leaf.flat_map(|leaf| leaf.picked().into_iter().map(move |item| (leaf, item)));
        picked
            .map(|(leaf, item)| leaf.folder.join(&leaf.items[item].entry.name))
            .collect()
    }

    fn in_trash(&self) -> bool {
        let trash = self.changes.hands.trash();
        let leaf = self.leaf.as_ref();
        leaf.is_some_and(|leaf| trash.shows(&leaf.folder))
    }

    pub(super) fn can_empty(&self) -> bool {
        let trash = self.changes.hands.trash();
        let leaf = self.leaf.as_ref();
        let top = leaf.filter(|leaf| trash.is_files(&leaf.folder));
        self.may(Act::Empty) && top.is_some_and(|leaf| !leaf.names().is_empty())
    }

    pub(super) fn acts(&self) -> Vec<Row<Act>> {
        let mut rows = self.all_acts();
        rows.retain(|row| self.may(row.id));
        rows
    }

    fn all_acts(&self) -> Vec<Row<Act>> {
        let row = |id, name, key| Row {
            id,
            name,
            key,
            apart: false,
        };
        let apart = |row| Row { apart: true, ..row };
        let trash = self.changes.hands.trash();
        let leaf = self.leaf.as_ref();
        let picked = leaf.map_or(0, |leaf| leaf.sum().count);
        let top = leaf.is_some_and(|leaf| trash.is_files(&leaf.folder));
        let open = row(Act::Open, "Open", "Enter");
        let cut = row(Act::Cut, "Cut", "Ctrl+X");
        let undo = row(Act::Undo, "Undo", "Ctrl+Z");
        let known = self.look.details;
        let words = if known {
            "Hide details"
        } else {
            "Show details"
        };
        let details = self
            .roomy()
            .then(|| apart(row(Act::Details, words, "Ctrl+I")));
        match (self.in_trash(), picked > 0) {
            (false, true) => {
                let copy = row(Act::Copy, "Copy", "Ctrl+C");
                let discard = apart(row(Act::Discard, "Move to Trash", "Del"));
                let mut rows = if picked > 1 {
                    vec![open, apart(copy), cut]
                } else {
                    let rename = apart(row(Act::Rename, "Rename", "F2"));
                    vec![open, rename, copy, cut]
                };
                rows.extend(details);
                if self.picked_picture().is_some() {
                    rows.push(apart(row(Act::Wallpaper, "Use as wallpaper", "")));
                }
                rows.push(discard);
                rows
            }
            (false, false) => vec![
                row(Act::Create, "New folder", "Ctrl+Shift+N"),
                row(Act::Write, "New file", "Ctrl+Shift+F"),
                row(Act::Paste, "Paste", "Ctrl+V"),
                apart(undo),
            ],
            (true, true) => {
                let mut rows = vec![open, apart(cut)];
                if top {
                    rows.insert(1, apart(row(Act::Restore, "Put back", "")));
                    rows[2].apart = false;
                }
                rows.push(apart(row(Act::Erase, "Delete forever", "Del")));
                rows
            }
            (true, false) if top => {
                vec![undo, apart(row(Act::Empty, "Empty Trash", ""))]
            }
            (true, false) => vec![undo],
        }
    }

    pub(super) fn open_menu(&mut self, at: Option<Point>) {
        self.name_or_leave();
        let acts = self.acts();
        if acts.is_empty() {
            return;
        }
        let [left, top, width, height] = self.stage();
        let leaf = self.leaf.as_ref();
        let icon = leaf.and_then(|leaf| leaf.icon_of(leaf.chosen?));
        let beside = icon.map_or(
            (left + width / 3.0, top + height / 3.0),
            |[x, y, across, down]| (left + x + across / 2.0, top + y + down / 2.0),
        );
        let menu = Menu::new(at.unwrap_or(beside), acts, self.size);
        self.changes.menu = Some(menu);
        self.hover();
    }

    pub(super) fn perform(&mut self, act: Act) {
        if !self.may(act) {
            return;
        }
        let picked = self.picked_paths();
        let folder = self.leaf.as_ref().map(|leaf| leaf.folder.clone());
        let trash = self.in_trash();
        match (act, picked.as_slice(), folder) {
            (Act::Open, ..) => self.open_picked(),
            (Act::Details, ..) if !self.roomy() => {
                self.notice.tell("Details need a wider window".into());
            }
            (Act::Details, ..) => self.change_look(Look {
                details: !self.look.details,
                ..self.look
            }),
            (Act::Wallpaper, ..) => self.hang_picked(),
            (Act::Rename, [_], _) if !trash => self.begin_naming(),
            (Act::Rename, [_, _, ..], _) if !trash => {
                self.notice.tell("Names are changed one at a time".into());
            }
            (Act::Copy | Act::Cut, [_, ..], _) => {
                let cut = act == Act::Cut;
                let name = called(&picked);
                self.notice.tell(match (cut, picked.len()) {
                    (true, 1) => format!("{name} moves to where you paste it"),
                    (true, _) => format!("{name} move to where you paste them"),
                    (false, 1) => format!("{name} is copied"),
                    (false, _) => format!("{name} are copied"),
                });
                let load = Load { paths: picked, cut };
                self.changes.errand = Some(load.offer());
            }
            (Act::Paste, _, Some(folder)) => {
                self.changes.pasting = Some(Pasting::Files(folder));
                self.changes.errand = Some(Errand::Fetch(FILES));
            }
            (Act::Discard | Act::Erase, [_, ..], _) if trash => self.ask_to_erase(picked),
            (Act::Discard, [_, ..], _) => {
                if let Some(peek) = &mut self.peek {
                    peek.close();
                }
                if let Some(leaf) = &mut self.leaf {
                    leaf.step_aside();
                }
                self.changes.forget();
                self.changes.hands.work(Deed::Discard(picked));
            }
            (Act::Create | Act::Write, _, Some(folder)) if !trash => {
                self.search(String::new());
                self.changes.hands.work(match act {
                    Act::Create => Deed::Create(folder),
                    _ => Deed::Write(folder),
                });
            }
            (Act::Undo, ..) => self.changes.hands.work(Deed::Undo),
            (Act::Restore, [_, ..], _) => {
                self.changes.hands.work(Deed::Restore(picked));
            }
            (Act::Empty, _, Some(folder)) => {
                let names = self.leaf.iter().flat_map(|leaf| leaf.names());
                let paths: Vec<PathBuf> = names.map(|name| folder.join(name)).collect();
                if paths.is_empty() {
                    self.notice.tell("Trash is empty".into());
                } else {
                    self.ask_to_erase(paths);
                }
            }
            (Act::Create | Act::Write | Act::Rename, ..) if trash => {
                self.notice.tell("Put it back before changing it".into());
            }
            _ => {}
        }
    }

    fn ask(&mut self, question: Question, asked: Asked) {
        self.changes.leave();
        if let Some(peek) = &mut self.peek {
            peek.close();
        }
        if let Some(leaf) = &mut self.leaf {
            leaf.drop_band();
        }
        self.form.leave();
        self.changes.question = Some((question, asked));
        self.point_question();
        self.hover();
    }

    fn ask_to_erase(&mut self, paths: Vec<PathBuf>) {
        let title = format!("Delete {} forever?", called(&paths));
        let words = "This cannot be undone.";
        let question = Question::new(title, words, &["Cancel", "Delete forever"], 0);
        self.ask(question, Asked::Erase(paths));
    }

    pub(super) fn ask_to_run(&mut self, path: PathBuf) {
        if self.changes.question.is_some() {
            return;
        }
        let title = format!("Run {}?", name_of(&path));
        let words = "It is a program that has not been allowed to run yet. \
                     Run it only if you trust where it came from.";
        let question = Question::new(title, words, &["Cancel", "Run"], 0);
        self.ask(question, Asked::Run(path));
    }

    fn answer(&mut self, button: Option<usize>) {
        let Some((mut question, asked)) = self.changes.question.take() else {
            return;
        };
        question.close();
        match asked {
            Asked::Clash => {
                let choices = [Choice::Both, Choice::Replace, Choice::Skip];
                let choice = button.map_or(Choice::Stop, |button| choices[button]);
                let always = question.always();
                self.changes.hands.answer(Answer { choice, always });
            }
            Asked::Run(path) => {
                if button == Some(1) {
                    self.scout.unlock(path);
                }
            }
            Asked::Erase(paths) => {
                if button == Some(1) {
                    if let Some(leaf) = &mut self.leaf {
                        leaf.step_aside();
                    }
                    self.changes.hands.work(Deed::Erase(paths));
                }
            }
        }
        self.changes.answered = Some(question);
        self.hover();
    }

    fn point_question(&mut self) {
        if let Some((question, _)) = &mut self.changes.question {
            question.point(self.pointer);
        }
    }

    pub(super) fn picked_picture(&self) -> Option<PathBuf> {
        let leaf = self.leaf.as_ref()?;
        let [item] = *leaf.picked() else { return None };
        let entry = &leaf.items[item].entry;
        let fits = entry.shape == Shape::File && pictures::is_picture(entry.name.as_ref());
        fits.then(|| leaf.folder.join(&entry.name))
    }

    fn hang_picked(&mut self) {
        if let (Some(picture), Some(file)) = (self.picked_picture(), &self.wall) {
            let name = name_of(&picture);
            self.notice
                .tell(format!("{name} is becoming the wallpaper"));
            self.pictures.hang(Some(picture), self.screen, file);
        }
    }

    pub(super) fn hear_pictures(&mut self) {
        let Some(file) = &self.wall else {
            return;
        };
        while let Some(heard) = self.pictures.news() {
            let Heard::Hung(done) = heard else { continue };
            let kept = done.and_then(|()| match wallpaper::source_of(file) {
                Some(picture) => pictures::keep(file, &picture),
                None => Ok(()),
            });
            if let Err(error) = kept {
                self.notice.tell(format!("Not used as wallpaper: {error}"));
            }
        }
    }

    pub(super) fn hear_hands(&mut self) {
        while let Some(word) = self.changes.hands.news() {
            match word {
                Word::Progress { name, share } => {
                    let progress = &mut self.changes.progress;
                    if progress.shown.target() == 0.0 {
                        progress.share.jump(0.0);
                        progress.shown.set_target(1.0);
                        self.stale = true;
                    }
                    progress.share.set_target(share);
                    let report = progress.report(&name, share);
                    progress.words.say(name);
                    self.changes.report = report.or(self.changes.report.take());
                }
                Word::Clash { name, more } => {
                    let words = "Keep both gives the new one another name. \
                                 Replace moves the old one to Trash.";
                    let buttons = &["Keep both", "Replace", "Skip"];
                    let title = format!("“{name}” is already here");
                    let question = Question::new(title, words, buttons, 0);
                    self.ask(question.with_more(more), Asked::Clash);
                }
                Word::Done(outcome) => self.finish(outcome),
            }
        }
    }

    fn finish(&mut self, outcome: Outcome) {
        let progress = &mut self.changes.progress;
        if progress.shown.target() == 1.0 {
            progress.shown.set_target(0.0);
            self.stale = true;
        }
        self.changes.report = progress.end().or(self.changes.report.take());
        if let Some(words) = outcome.words {
            self.notice.tell(words);
        }
        if let Some((from, to)) = outcome.renamed {
            self.follow_name(&from, to);
        }
        if !outcome.landed.is_empty() {
            self.changes.awaited = Some((outcome.landed, outcome.fresh));
            self.look_for_awaited();
        }
        self.show_trash();
    }

    fn follow_name(&mut self, from: &Path, to: PathBuf) {
        let leaf = self.leaf.as_mut();
        let leaf = leaf.filter(|leaf| from.parent() == Some(&leaf.folder));
        if let Some((leaf, name)) = leaf.zip(to.file_name())
            && let Some(item) = from.file_name().and_then(|name| leaf.find(name))
            && leaf.find(name).is_none()
        {
            leaf.rename(item, name.into(), &self.kinds);
            self.dress();
        }
        if let Some(naming) = &mut self.changes.naming
            && naming.path == from
        {
            naming.path = to;
        }
    }

    pub(super) fn look_for_awaited(&mut self) {
        let Some((paths, fresh)) = &self.changes.awaited else {
            return;
        };
        let Some(leaf) = &mut self.leaf else { return };
        let here = |path: &&PathBuf| path.parent() == Some(&leaf.folder);
        let here = paths.iter().filter(here);
        let names: HashSet<_> = here.filter_map(|path| path.file_name()).collect();
        let mut found = leaf.named(&names);
        if found.len() < names.len() {
            return;
        }
        let fresh = *fresh;
        self.changes.forget();
        found.retain(|item| leaf.shows(*item));
        if !found.is_empty() {
            leaf.pick(&found, true);
            if fresh {
                self.begin_naming();
            }
        }
    }

    fn show_trash(&mut self) {
        let files = self.changes.hands.trash().files();
        if self.rooms.iter().any(|room| room.path == files) || !files.is_dir() {
            return;
        }
        let disk = |room: &Room| room.icon == Icon::Disk;
        let place = self.rooms.iter().position(disk);
        let place = place.unwrap_or(self.rooms.len());
        self.rooms.insert(place, Room::new(files, Icon::Trash));
        if let Some(leaf) = &self.leaf {
            self.star.set_target(self.nearest_room(&leaf.folder));
        }
        self.stale = true;
    }

    fn begin_naming(&mut self) {
        let Some(leaf) = &mut self.leaf else { return };
        let Some(chosen) = leaf.chosen else { return };
        leaf.choose(Some(chosen), true);
        let entry = &leaf.items[chosen].entry;
        let path = leaf.folder.join(&entry.name);
        let words = entry.name.to_string_lossy().into_owned();
        let until = stem(words.as_ref(), entry.shape == Shape::Folder);
        let field = Field::new(words, until);
        self.form.leave();
        self.stop_seeking();
        self.changes.naming = Some(Naming { path, field });
    }

    fn name_it(&mut self) {
        let Some(Naming { path, field }) = self.changes.field() else {
            return;
        };
        let words = field.words().trim().to_owned();
        let same = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy() == words);
        if words.is_empty() || same {
            return field.close();
        }
        let taken = self
            .leaf
            .as_ref()
            .and_then(|leaf| leaf.find(words.as_ref()));
        if [".", ".."].contains(&&*words) || taken.is_some() {
            let words = if taken.is_some() {
                format!("There is already a “{words}” here")
            } else {
                "That name cannot be used".into()
            };
            return self.notice.tell(words);
        }
        field.close();
        let deed = Deed::Rename(path.clone(), words.into());
        self.changes.hands.work(deed);
    }

    fn name_or_leave(&mut self) {
        self.name_it();
        if let Some(naming) = self.changes.field() {
            naming.field.close();
        }
    }

    pub(super) fn take_paste(&mut self, piece: Option<Piece>) {
        match (self.changes.pasting.take(), piece) {
            (Some(Pasting::Name), Some((_, words))) => {
                if let Some(naming) = self.changes.field() {
                    naming.field.write(words.lines().next().unwrap_or_default());
                }
            }
            (Some(Pasting::Files(into)), piece) => match piece.as_ref().and_then(Load::read) {
                Some(Load { paths, cut: true }) => {
                    self.changes.hands.work(Deed::Move(paths, into));
                }
                Some(Load { paths, .. }) => self.changes.hands.work(Deed::Copy(paths, into)),
                None => self.notice.tell("There are no files to paste".into()),
            },
            _ => {}
        }
    }

    pub(super) fn key_for_changes(&mut self, key: Key) -> bool {
        if let Some((question, _)) = &mut self.changes.question {
            if key == Key::Close {
                self.answer(None);
            } else if let Some(button) = question.key(key) {
                self.answer(Some(button));
            }
            return true;
        }
        if let Some(menu) = self.changes.menu.as_mut().filter(|menu| menu.is_open()) {
            if let Some(act) = menu.key(key) {
                self.perform(act);
            }
            self.hover();
            return true;
        }
        let Some(Naming { field, .. }) = self.changes.field() else {
            return false;
        };
        match key {
            Key::Press | Key::Next | Key::Previous => self.name_it(),
            Key::Close => field.close(),
            Key::Control('v') => {
                self.changes.pasting = Some(Pasting::Name);
                self.changes.errand = Some(Errand::Fetch(TEXT));
            }
            _ => field.key(key),
        }
        true
    }

    pub(super) fn press_for_changes(&mut self, at: Point) -> bool {
        if let Some((question, _)) = &mut self.changes.question {
            if let Some(button) = question.press(at) {
                self.answer(Some(button));
            }
            return true;
        }
        if let Some(menu) = self.changes.menu.as_mut().filter(|menu| menu.is_open()) {
            if let Some(act) = menu.press(at) {
                self.perform(act);
            }
            self.hover();
            return true;
        }
        if let Some(Naming { field, .. }) = self.changes.field() {
            if field.holds(at) {
                field.press(at);
                return true;
            }
            self.name_or_leave();
        }
        false
    }

    pub(super) fn point_for_changes(&mut self) {
        self.point_question();
        let menu = self.changes.menu.as_mut();
        if let Some((menu, at)) = menu.filter(|menu| menu.is_open()).zip(self.pointer) {
            menu.point(at);
        }
    }

    pub(super) fn release_for_changes(&mut self) {
        if let Some((question, _)) = &mut self.changes.question {
            question.release();
        }
    }

    pub(super) fn arrange_changes(&mut self, text: &mut Text) {
        let [left, top, ..] = self.stage();
        if let Some(Naming { path, field }) = &mut self.changes.naming
            && let Some(leaf) = &self.leaf
        {
            let name = path.file_name();
            let item = name.and_then(|name| leaf.find(name));
            let item = item.filter(|_| path.parent() == Some(&leaf.folder));
            let needs = field.needs(text);
            match item.and_then(|item| leaf.name_frame(item, needs)) {
                Some([x, y, width, height]) => {
                    field.arrange(text, [x + left, y + top, width, height]);
                }
                None => field.close(),
            }
        }
        if let Some((question, _)) = &mut self.changes.question {
            question.arrange(text, self.size);
        }
    }

    pub(super) fn draw_naming(&self, sheet: &mut Sheet, stage: Frame) {
        if let Some(naming) = &self.changes.naming {
            sheet.within(stage, |sheet| naming.field.draw(sheet));
        }
    }

    pub(super) fn draw_over(&self, sheet: &mut Sheet) {
        if let Some(menu) = &self.changes.menu {
            menu.draw(sheet);
        }
        let question = self.changes.question.as_ref();
        let question = question.map(|(question, _)| question);
        for question in self.changes.answered.iter().chain(question) {
            question.draw(sheet);
        }
    }

    pub(super) fn draw_progress(&self, sheet: &mut Sheet, [x, _, width, _]: Frame) -> f32 {
        let Progress {
            words,
            share,
            shown,
            ..
        } = &self.changes.progress;
        let shown = shown.value.clamp(0.0, 1.0);
        if shown > 0.0 {
            let theme = theme();
            let (top, middle) = (self.size.1 - FOOT, self.size.1 - FOOT / 2.0);
            let across = (width - EDGE * 2.0) * share.value.clamp(0.0, 1.0);
            sheet.panel([x + EDGE, top - 1.0, across, 3.0], 1.5, theme.accent, shown);
            let heat = self.form.heat(Spot::Halt);
            let center = (x + width - EDGE - 12.0, middle);
            let button = [center.0 - 12.0, middle - 12.0, 24.0, 24.0];
            sheet.panel(
                button,
                12.0,
                theme.text,
                (INK_REST + INK_HEAT * heat) * shown,
            );
            let color = shade(theme.muted, theme.text, heat);
            icon_sized(sheet, Icon::Halt, center, 0.9, (color, shown));
            let look = style(12.5, Weight::MEDIUM, theme.text, Align::End);
            let at = (x + width - EDGE - 32.0, middle);
            let done = format!("{:.0} %", share.value.clamp(0.0, 1.0) * 100.0);
            sheet.text(&done, at, look, shown);
            let look = style(12.5, Weight::MEDIUM, theme.muted, Align::End);
            let (at, room) = ((at.0 - 46.0, middle), facts_room(width) - 78.0);
            words.draw(sheet, at, look, room, shown);
        }
        1.0 - shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_long_copy_is_told_and_its_end_too() {
        let mut progress = Progress::default();
        assert_eq!(progress.report("a", 0.1), None);
        assert_eq!(progress.end(), None);
        progress.since = Instant::now().checked_sub(PROGRESS_PATIENCE);
        let told = progress.report("big\nfile.iso", 0.425);
        assert_eq!(told.as_deref(), Some("copying 42 bigfile.iso"));
        assert_eq!(progress.report("big", 0.429), None);
        assert_eq!(
            progress.report("big", 0.43).as_deref(),
            Some("copying 43 big")
        );
        assert_eq!(progress.end().as_deref(), Some("copied"));
        assert_eq!(progress.end(), None);
    }
}
