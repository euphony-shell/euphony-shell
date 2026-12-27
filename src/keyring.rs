use std::{env, io, mem};

use cosmic_text::Weight;

use crate::{
    app::Key,
    apps::{self, App},
    book::{LINE, PAD, Sketch, Spot, Tone},
    config::{HOLD_PROGRAM, INK_CHOSEN, INK_HEAT, INK_LINE, INK_REST, Rgba, SHORTCUTS_EACH},
    field::Field,
    form::{Form, Kind, Place},
    question::Question,
    remote::Remote,
    sheet::{Frame, Sheet},
    shortcuts::{self, Action, Chord, Fit, Group, Shortcuts, Slot, Start},
    spring::Spring,
    symmetry::Id,
    text::{Align, Style, Text},
    theme::{shade, theme},
    widgets::{Icon, float, icon_sized, outline, style},
};

const ROW: f32 = 44.0;
const SEARCH: f32 = 36.0;
const SEARCH_LEFT: f32 = 36.0;
const HEADING: f32 = 28.0;
const BETWEEN: f32 = 22.0;
const WRITE: f32 = 32.0;
const CAP: f32 = 24.0;
const CAP_PAD: f32 = 8.0;
const CAP_GAP: f32 = 4.0;
const CAP_ROUND: f32 = 6.0;
const APART: f32 = 12.0;
const TOOL: f32 = 24.0;
const OFFERS: usize = 4;
const LONGEST_QUERY: usize = 60;

const TITLES: [&str; 5] = [
    "Programs",
    "Windows",
    "Workspaces and screens",
    "Your own",
    "Always the same",
];
const OWN: usize = 3;
const FIXED: usize = 4;

const ALWAYS: [(&str, &[&str]); 5] = [
    ("Open The Orbit", &["Super"]),
    ("Move a window", &["Super", "Drag"]),
    ("Resize a window", &["Super", "Right drag"]),
    ("Leave Euphony", &["Ctrl", "Alt", "Backspace"]),
    ("Text screens", &["Ctrl", "Alt", "F1 to F12"]),
];

const TAKEN: &[&str] = &["Cancel", "Use them here"];
const LENT: &[&str] = &["Cancel", "Use them anyway"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Find,
    Row(Slot),
    Chord(Slot, usize),
    More(Slot),
    Undo(Action),
    Drop(usize),
    Add,
    Write,
    Offer(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Name {
    Slot(Slot),
    Fixed(usize),
    Offer(usize),
    Write,
    Add,
    Gone,
}

struct Pill {
    place: usize,
    caps: Vec<(String, f32)>,
    waits: bool,
    left: Spring,
    shown: Spring,
}

struct Line {
    name: Name,
    card: usize,
    label: String,
    note: &'static str,
    pills: Vec<Pill>,
    y: Spring,
    shown: Spring,
    near: Spring,
    undo: Spring,
}

struct Card {
    top: Spring,
    height: Spring,
    shown: Spring,
}

struct Wish {
    name: Name,
    card: usize,
    label: String,
    note: &'static str,
    chords: Vec<(Vec<String>, bool)>,
    y: f32,
}

pub struct Keyring {
    pub shortcuts: Shortcuts,
    pub notice: Option<String>,
    pub shows: Option<Frame>,
    pub save: fn(&Shortcuts) -> io::Result<()>,
    pub listen: fn() -> io::Result<Option<Remote>>,
    apps: Vec<App>,
    can_hold: bool,
    query: String,
    asked: String,
    sought: Spring,
    empty: Spring,
    learning: Option<(Slot, usize, &'static str)>,
    remote: Option<Remote>,
    question: Option<(Question, Slot, usize, Chord)>,
    field: Option<Field>,
    offers: Vec<(String, &'static str, Start)>,
    chosen: usize,
    lines: Vec<Line>,
    cards: [Card; TITLES.len()],
    frame: Frame,
    laid: bool,
}

fn cap_style() -> Style {
    style(12.0, Weight::SEMIBOLD, theme().text, Align::Center)
}

fn query_style(color: Rgba) -> Style {
    style(13.0, Weight::MEDIUM, color, Align::Start)
}

fn listen() -> io::Result<Option<Remote>> {
    let mut remote = Remote::connect()?;
    remote.ask("learn")?;
    Ok(Some(remote))
}

fn is_there(program: &str) -> bool {
    let folders = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&folders).any(|folder| folder.join(program).is_file())
}

fn card_of(action: Action) -> usize {
    match action.group() {
        Group::Programs => 0,
        Group::Windows => 1,
        Group::Places => 2,
    }
}

fn matches(label: &str, chords: &[(Vec<String>, bool)], query: &str) -> bool {
    let label = label.to_lowercase();
    let mut words = query
        .split([' ', '+'])
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase);
    words.all(|word| {
        let short = word.chars().count() == 1;
        let mut names = label.split(' ');
        names.any(|name| name.starts_with(&word))
            || !short && label.contains(&word)
            || chords.iter().flat_map(|(caps, _)| caps).any(|cap| {
                let cap = cap.to_lowercase();
                cap == word || !short && cap.starts_with(&word)
            })
    })
}

impl Pill {
    fn width(&self) -> f32 {
        let gaps = self.caps.len().saturating_sub(1) as f32 * CAP_GAP;
        self.caps.iter().map(|(_, width)| width).sum::<f32>() + gaps
    }

    fn says(&self, caps: &[String], waits: bool) -> bool {
        let same = |(own, _): &(String, f32), cap: &String| own == cap;
        self.waits == waits
            && self.caps.len() == caps.len()
            && self.caps.iter().zip(caps).all(|(own, cap)| same(own, cap))
    }

    fn draw(&self, sheet: &mut Sheet, middle: f32, heat: f32, still: bool) {
        let theme = theme();
        let shown = self.shown.value.clamp(0.0, 1.0);
        if shown <= 0.0 {
            return;
        }
        let ground = shade(theme.card, theme.text, INK_HEAT * heat);
        let edge = shade(ground, theme.text, INK_CHOSEN);
        let mut x = self.left.value;
        for (words, width) in &self.caps {
            let frame = [x, middle - CAP / 2.0, *width, CAP];
            let center = (x + width / 2.0, middle);
            if self.waits {
                sheet.panel(frame, CAP_ROUND, theme.accent, 0.14 * shown);
                let line = outline(frame, CAP_ROUND);
                sheet.path(line, Some(1.5), theme.accent, shown);
                sheet.text(words, center, cap_style(), shown);
            } else {
                sheet.panel(frame, CAP_ROUND, edge, shown);
                let inside = [x + 1.0, frame[1] + 1.0, width - 2.0, CAP - 2.0];
                sheet.panel(inside, CAP_ROUND - 1.0, ground, shown);
                let color = if still { theme.muted } else { theme.text };
                let look = style(12.0, Weight::SEMIBOLD, color, Align::Center);
                sheet.text(words, center, look, shown);
            }
            x += width + CAP_GAP;
        }
    }
}

impl Line {
    fn new(wish: &Wish) -> Self {
        let mut line = Self {
            name: wish.name,
            card: wish.card,
            label: wish.label.clone(),
            note: wish.note,
            pills: Vec::new(),
            y: Spring::default(),
            shown: Spring::default(),
            near: Spring::default(),
            undo: Spring::default(),
        };
        line.y.jump(wish.y);
        line
    }

    fn springs_mut(&mut self) -> [&mut Spring; 3] {
        [&mut self.shown, &mut self.near, &mut self.undo]
    }

    fn settled(&self) -> bool {
        let springs = [&self.y, &self.shown, &self.near, &self.undo];
        let pills = self.pills.iter();
        springs.into_iter().all(Spring::settled)
            && pills
                .flat_map(|pill| [&pill.left, &pill.shown])
                .all(Spring::settled)
    }

    fn say(&mut self, text: &mut Text, wish: &Wish, right: f32, first: bool) -> Vec<Frame> {
        let look = cap_style();
        let mut frames = Vec::new();
        for pill in &mut self.pills {
            let stays = wish
                .chords
                .get(pill.place)
                .is_some_and(|(caps, waits)| pill.says(caps, *waits));
            pill.shown.set_target(f32::from(stays));
        }
        let mut edge = right;
        for (place, (caps, waits)) in wish.chords.iter().enumerate().rev() {
            let known = self
                .pills
                .iter()
                .position(|pill| pill.place == place && pill.says(caps, *waits));
            let index = known.unwrap_or_else(|| {
                let cap = |words: &String| {
                    let width = text.width(words, look) + CAP_PAD * 2.0;
                    (words.clone(), width.max(CAP).round())
                };
                let mut pill = Pill {
                    place,
                    caps: caps.iter().map(cap).collect(),
                    waits: *waits,
                    left: Spring::default(),
                    shown: Spring::default(),
                };
                pill.left.jump(edge - pill.width());
                pill.shown.set_target(1.0);
                if first {
                    pill.shown.jump(1.0);
                }
                self.pills.push(pill);
                self.pills.len() - 1
            });
            let pill = &mut self.pills[index];
            let width = pill.width();
            pill.left.set_target(edge - width);
            if first {
                pill.left.jump(edge - width);
            }
            frames.insert(0, [edge - width, 0.0, width, CAP]);
            edge -= width + APART;
        }
        frames
    }
}

impl Default for Card {
    fn default() -> Self {
        let mut shown = Spring::default();
        shown.jump(1.0);
        Self {
            top: Spring::default(),
            height: Spring::default(),
            shown,
        }
    }
}

impl Keyring {
    pub fn load() -> Self {
        let (shortcuts, problems) = shortcuts::load();
        Self {
            shortcuts,
            notice: complaint(problems),
            shows: None,
            save: Shortcuts::save,
            listen,
            apps: Vec::new(),
            can_hold: is_there(HOLD_PROGRAM),
            query: String::new(),
            asked: String::new(),
            sought: Spring::default(),
            empty: Spring::default(),
            learning: None,
            remote: None,
            question: None,
            field: None,
            offers: Vec::new(),
            chosen: 0,
            lines: Vec::new(),
            cards: Default::default(),
            frame: [0.0; 4],
            laid: false,
        }
    }

    pub fn meet(&mut self, apps: Vec<App>) {
        self.apps = apps;
        self.seek();
    }

    pub fn reload(&mut self) {
        let (shortcuts, problems) = shortcuts::load();
        if shortcuts != self.shortcuts {
            self.shortcuts = shortcuts;
            self.question = None;
            self.notice = complaint(problems);
        }
    }

    pub fn can_reset(&self) -> bool {
        Action::all().any(|action| self.shortcuts.is_changed(action))
    }

    pub fn reset(&mut self) {
        self.shortcuts.restore_all();
        self.keep();
    }

    fn keep(&mut self) {
        if let Err(error) = (self.save)(&self.shortcuts) {
            self.notice = Some(format!("Not saved: {error}"));
        }
    }

    pub fn is_open(&self, part: Part) -> bool {
        let many = |slot| self.shortcuts.chords(slot).len();
        let listens = |slot| self.learning.is_some_and(|(own, ..)| own == slot);
        match part {
            Part::More(slot) if listens(slot) => false,
            Part::More(slot @ Slot::Action(_)) => many(slot) < SHORTCUTS_EACH,
            Part::More(slot) => many(slot) == 0,
            Part::Undo(action) => self.shortcuts.is_changed(action),
            _ => true,
        }
    }

    pub fn is_writing(&self) -> bool {
        self.field.as_ref().is_some_and(Field::is_open)
    }

    pub fn is_learning(&self) -> bool {
        self.learning.is_some()
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    #[cfg(test)]
    pub fn hides_something(&self) -> bool {
        let seen = |name| {
            let mut lines = self.lines.iter().filter(|line| line.name == name);
            lines.next().is_some_and(|line| line.shown.rests_at(true)) && lines.next().is_none()
        };
        let wishes = self.wishes();
        wishes.len() != self.lines.len() || !wishes.iter().all(|wish| seen(wish.name))
    }

    #[cfg(test)]
    pub fn offers_count(&self) -> usize {
        self.offers.len()
    }

    fn is_asking(&self) -> bool {
        self.question
            .as_ref()
            .is_some_and(|(question, ..)| question.is_open())
    }

    pub fn leave(&mut self) {
        self.stop_learning();
        self.stop_writing();
    }

    fn stop_learning(&mut self) {
        self.learning = None;
        self.remote = None;
    }

    fn stop_writing(&mut self) {
        if let Some(field) = &mut self.field {
            field.close();
        }
        self.offers.clear();
    }

    fn learn(&mut self, slot: Slot, place: usize, says: &'static str) {
        self.stop_learning();
        match (self.listen)() {
            Ok(remote) => {
                self.remote = remote;
                self.learning = Some((slot, place, says));
                self.notice = Some("Backspace removes it, Esc leaves it as it was".into());
            }
            Err(_) => self.notice = Some("Shortcuts can only be changed inside Euphony".into()),
        }
    }

    pub fn learned(&mut self, words: &str) {
        let Some((slot, place, _)) = self.learning.take() else {
            return;
        };
        self.remote = None;
        self.notice = Some(String::new());
        let action = match slot {
            Slot::Action(action) => Some(action),
            Slot::Own(_) => None,
        };
        match words {
            "Esc" => return,
            "Backspace" => {
                self.shortcuts.set(slot, place, None);
                return self.keep();
            }
            _ => {}
        }
        let wants = action.map_or("Press the keys", Action::wants);
        let Some(chord) = Chord::parse(words) else {
            return self.learn(slot, place, "Another key, please");
        };
        let Some(chord) = action.map_or(Some(chord), |action| action.fit(chord)) else {
            return self.learn(slot, place, wants);
        };
        let fit = slot.judge(chord);
        if fit == Fit::Never {
            let turned = action == Some(Action::Switch) && chord.held.shift;
            let says = if turned {
                "Without Shift"
            } else {
                "Hold Super, Ctrl or Alt"
            };
            return self.learn(slot, place, says);
        }
        let own = self.shortcuts.chords(slot);
        if own.contains(&chord) {
            return;
        }
        let question = if let Some(owner) = self.shortcuts.owner(chord, slot) {
            Question::new(
                format!("{} is taken by “{}”", chord.words(), self.label(owner)),
                "It loses these keys if you use them here.",
                TAKEN,
                0,
            )
        } else if fit == Fit::Borrowed {
            Question::new(
                format!("Applications use {} too", chord.words()),
                "They no longer receive these keys once you use them here.",
                LENT,
                0,
            )
        } else {
            self.shortcuts.set(slot, place, Some(chord));
            return self.keep();
        };
        self.question = Some((question, slot, place, chord));
    }

    fn answer(&mut self, button: Option<usize>) {
        let Some((question, slot, place, chord)) = &mut self.question else {
            return;
        };
        match button {
            Some(1) => {
                question.close();
                self.shortcuts.set(*slot, *place, Some(*chord));
                self.keep();
            }
            Some(_) => question.close(),
            None => {}
        }
    }

    fn label(&self, slot: Slot) -> String {
        match slot {
            Slot::Action(action) => action.label().into(),
            Slot::Own(index) => match self.shortcuts.own().get(index).map(|own| &own.start) {
                Some(Start::App(id)) => self
                    .apps
                    .iter()
                    .find(|app| app.id == *id)
                    .map_or_else(|| App::unknown(id).name, |app| app.name.clone()),
                Some(Start::Command(command)) => command.clone(),
                None => String::new(),
            },
        }
    }

    fn seek(&mut self) {
        let Some(field) = self.field.as_ref().filter(|field| field.is_open()) else {
            return;
        };
        let words = field.words().trim().to_owned();
        let found = apps::search(&self.apps, &words, OFFERS).into_iter();
        self.offers = found
            .map(|index| &self.apps[index])
            .map(|app| (app.name.clone(), "Application", Start::App(app.id.clone())))
            .collect();
        if !words.is_empty() {
            let command = Start::Command(words.clone());
            self.offers
                .push((format!("Run “{words}”"), "Command", command));
        }
        self.chosen = 0;
    }

    fn take_offer(&mut self, index: usize) {
        let Some((_, _, start)) = self.offers.get(index).cloned() else {
            return;
        };
        self.stop_writing();
        match self.shortcuts.add(start) {
            Some(own) => {
                self.keep();
                self.learn(Slot::Own(own), 0, "Press the keys");
            }
            None => self.notice = Some("There is no room for another shortcut".into()),
        }
    }

    fn drop_own(&mut self, index: usize) {
        self.stop_learning();
        self.shortcuts.drop_own(index);
        for line in &mut self.lines {
            if let Name::Slot(Slot::Own(own)) = &mut line.name {
                match (*own).cmp(&index) {
                    std::cmp::Ordering::Less => {}
                    std::cmp::Ordering::Equal => line.name = Name::Gone,
                    std::cmp::Ordering::Greater => *own -= 1,
                }
            }
        }
        self.keep();
    }

    pub fn act(&mut self, part: Part) {
        let place = |slot| self.shortcuts.chords(slot).len();
        match part {
            Part::Find | Part::Write => {}
            Part::Row(slot) => self.learn(slot, 0, wants(slot)),
            Part::Chord(slot, place) => self.learn(slot, place, wants(slot)),
            Part::More(slot) => self.learn(slot, place(slot), wants(slot)),
            Part::Undo(action) => {
                self.stop_learning();
                self.shortcuts.restore(action);
                self.keep();
            }
            Part::Drop(index) => self.drop_own(index),
            Part::Add => {
                self.stop_learning();
                self.field = Some(Field::new(String::new(), 0).for_any_words());
                self.seek();
            }
            Part::Offer(index) => self.take_offer(index),
        }
    }

    pub fn press(&mut self, at: (f32, f32), up: f32) -> bool {
        if let Some((question, ..)) = &mut self.question
            && question.is_open()
        {
            let button = question.press(at);
            self.answer(button);
            return true;
        }
        self.stop_learning();
        let place = (at.0, at.1 + up);
        if let Some(field) = self.field.as_mut().filter(|field| field.is_open())
            && field.holds(place)
        {
            field.press(place);
            return true;
        }
        false
    }

    pub fn point(&mut self, at: Option<(f32, f32)>) -> bool {
        let asking = self.is_asking();
        if let Some((question, ..)) = &mut self.question {
            question.point(at.filter(|_| asking));
        }
        asking
    }

    pub fn release(&mut self) {
        if let Some((question, ..)) = &mut self.question {
            question.release();
        }
    }

    pub fn paste(&mut self, words: &str) {
        if let Some(field) = self.field.as_mut().filter(|field| field.is_open()) {
            field.write(words);
            self.seek();
        }
    }

    pub fn key(&mut self, key: Key, on_control: bool) -> bool {
        if let Some((question, ..)) = &mut self.question
            && question.is_open()
        {
            let button = match key {
                Key::Close => Some(0),
                _ => question.key(key),
            };
            self.answer(button);
            return true;
        }
        if self.learning.is_some() && key == Key::Close {
            self.stop_learning();
            return true;
        }
        if let Some(field) = self.field.as_mut().filter(|field| field.is_open()) {
            let last = self.offers.len().saturating_sub(1);
            match key {
                Key::Close => self.stop_writing(),
                Key::Press => self.take_offer(self.chosen),
                Key::Up => self.chosen = self.chosen.saturating_sub(1),
                Key::Down => self.chosen = (self.chosen + 1).min(last),
                Key::Next | Key::Previous => {}
                _ => {
                    field.key(key);
                    self.seek();
                }
            }
            return true;
        }
        match key {
            Key::Letter(letter) if self.query.len() < LONGEST_QUERY => self.query.push(letter),
            Key::Space if !on_control && !self.query.is_empty() => self.query.push(' '),
            Key::Erase => {
                self.query.pop();
            }
            Key::Close if !self.query.is_empty() => self.query.clear(),
            _ => return false,
        }
        true
    }

    fn wishes(&self) -> Vec<Wish> {
        let mut wishes = Vec::new();
        let mut wish = |name, card, label: String, note, chords| {
            wishes.push(Wish {
                name,
                card,
                label,
                note,
                chords,
                y: 0.0,
            });
        };
        let chords = |slot: Slot| {
            let chords = self.shortcuts.chords(slot).iter();
            let mut chords: Vec<_> = chords.map(|chord| (chord.caps(), false)).collect();
            if let Some((own, place, says)) = self.learning
                && own == slot
            {
                let waits = (vec![says.to_owned()], true);
                if place < chords.len() {
                    chords[place] = waits;
                } else {
                    chords.push(waits);
                }
            }
            chords
        };
        let seen = |label: &str, chords: &[(Vec<String>, bool)]| {
            matches(label, chords, &self.query) || chords.iter().any(|(_, waits)| *waits)
        };
        let own = (0..self.shortcuts.own().len()).map(Slot::Own);
        for slot in Action::all().map(Slot::Action).chain(own) {
            if slot == Slot::Action(Action::Hold) && !self.can_hold {
                continue;
            }
            let (label, chords) = (self.label(slot), chords(slot));
            if seen(&label, &chords) {
                let card = match slot {
                    Slot::Action(action) => card_of(action),
                    Slot::Own(_) => OWN,
                };
                wish(Name::Slot(slot), card, label, "", chords);
            }
        }
        if self.is_writing() {
            wish(Name::Write, OWN, String::new(), "", Vec::new());
            for (index, (label, note, _)) in self.offers.iter().enumerate() {
                wish(Name::Offer(index), OWN, label.clone(), note, Vec::new());
            }
        } else if self.query.is_empty() {
            let label = "Open an application or run a command";
            wish(Name::Add, OWN, label.into(), "", Vec::new());
        }
        for (index, (label, caps)) in ALWAYS.into_iter().enumerate() {
            let caps = caps.iter().map(|cap| (*cap).to_owned()).collect();
            let chords = vec![(caps, false)];
            if seen(label, &chords) {
                wish(Name::Fixed(index), FIXED, label.into(), "", chords);
            }
        }
        wishes
    }

    pub fn sketch(&mut self, sketch: &mut Sketch<Id>) {
        let (left, width) = (sketch.left, sketch.width);
        let right = left + width - PAD;
        let mut wishes = self.wishes();
        let first = !mem::replace(&mut self.laid, true) || self.frame[2] != width;
        self.frame = [left, sketch.y, width, SEARCH];
        let find = Place::new(self.frame, SEARCH / 2.0);
        sketch.control(Id::Keys(Part::Find), Kind::Drawn, find);
        sketch.y += SEARCH + BETWEEN;
        let writing = self.is_writing();
        for (index, card) in self.cards.iter_mut().enumerate() {
            let rows = wishes.iter_mut().filter(|wish| wish.card == index);
            let start = sketch.y + HEADING;
            let mut count = 0;
            for wish in rows {
                wish.y = start + ROW * count as f32;
                count += 1;
            }
            let shown = count > 0;
            let height = ROW * count as f32;
            card.shown.set_target(f32::from(shown));
            card.height.set_target(height);
            if shown || first {
                card.top.set_target(start);
            }
            if first || card.shown.value <= 0.0 {
                card.top.jump(start);
                card.height.jump(height);
            }
            if first {
                card.shown.jump(f32::from(shown));
            }
            if shown {
                sketch.y = start + height + BETWEEN;
            }
        }
        self.empty.set_target(f32::from(wishes.is_empty()));
        if wishes.is_empty() {
            sketch.y += ROW * 2.0;
        }
        for line in &mut self.lines {
            let stays = wishes.iter().any(|wish| wish.name == line.name);
            line.shown.set_target(f32::from(stays));
        }
        self.shows = None;
        for wish in &wishes {
            let known = self.lines.iter().position(|line| line.name == wish.name);
            let index = known.unwrap_or_else(|| {
                self.lines.push(Line::new(wish));
                self.lines.len() - 1
            });
            let line = &mut self.lines[index];
            if known.is_some() && line.shown.value <= 0.0 {
                line.y.jump(wish.y);
            }
            line.shown.set_target(1.0);
            line.y.set_target(wish.y);
            if first {
                line.y.jump(wish.y);
                line.shown.jump(1.0);
            }
            if line.label != wish.label {
                line.label.clone_from(&wish.label);
            }
            line.note = wish.note;
            let slot = match wish.name {
                Name::Slot(slot) => Some(slot),
                _ => None,
            };
            let changed = match slot {
                Some(Slot::Action(action)) => self.shortcuts.is_changed(action),
                Some(Slot::Own(_)) => true,
                None => false,
            };
            line.undo.set_target(f32::from(changed));
            if first {
                line.undo.jump(f32::from(changed));
            }
            let edge = if changed { right - TOOL - 6.0 } else { right };
            let frames = line.say(sketch.text, wish, edge, first);
            let middle = wish.y + ROW / 2.0;
            let whole = [left + 4.0, wish.y + 2.0, width - 8.0, ROW - 4.0];
            let row = Place::new(whole, 8.0);
            let tool = |x: f32| {
                let frame = [x, middle - TOOL / 2.0, TOOL, TOOL];
                Place::new(frame, TOOL / 2.0)
            };
            let mut control = |part, place| sketch.control(Id::Keys(part), Kind::Drawn, place);
            match wish.name {
                Name::Slot(slot) => {
                    control(Part::Row(slot), row);
                    let start = frames.first().map_or(edge, |frame| frame[0]);
                    let gap = if frames.is_empty() { 0.0 } else { 6.0 };
                    control(Part::More(slot), tool(start - TOOL - gap));
                    for (place, [x, _, across, _]) in frames.into_iter().enumerate() {
                        let frame = [x, middle - CAP / 2.0, across, CAP];
                        let reach = [x - 4.0, wish.y + 4.0, across + 8.0, ROW - 8.0];
                        let place_on = Place::new(frame, CAP_ROUND).reaching(reach);
                        control(Part::Chord(slot, place), place_on);
                    }
                    let last = tool(right - TOOL + 4.0);
                    match slot {
                        Slot::Action(action) => control(Part::Undo(action), last),
                        Slot::Own(index) => control(Part::Drop(index), last),
                    }
                    if self.learning.is_some_and(|(own, ..)| own == slot) {
                        self.shows = Some(whole);
                    }
                }
                Name::Add => control(Part::Add, row),
                Name::Offer(index) => control(Part::Offer(index), row),
                Name::Write => {
                    let inside = [
                        left + PAD - 6.0,
                        middle - WRITE / 2.0,
                        width - PAD * 2.0 + 12.0,
                    ];
                    let frame = [inside[0], inside[1], inside[2], WRITE];
                    control(Part::Write, Place::new(frame, 8.0));
                    let tall = ROW * (1 + self.offers.len()) as f32;
                    self.shows = Some([left, wish.y, width, tall]);
                    if let Some(field) = &mut self.field {
                        field.arrange(sketch.text, frame);
                    }
                }
                Name::Fixed(_) | Name::Gone => {}
            }
        }
        if !writing && let Some(field) = &mut self.field {
            let frame = field.frame();
            field.arrange(sketch.text, frame);
        }
        if !self.query.is_empty() {
            self.asked.clone_from(&self.query);
        }
        self.sought.set_target(f32::from(!self.query.is_empty()));
    }

    pub fn arrange(&mut self, text: &mut Text, size: (f32, f32)) {
        if let Some((question, ..)) = &mut self.question {
            question.arrange(text, size);
        }
    }

    pub fn step(&mut self, elapsed: f32, form: &Form<Spot<Id>>) {
        let heat = |part| form.heat(Spot::Own(Id::Keys(part)));
        for line in &mut self.lines {
            if let Name::Slot(slot) = line.name {
                let tool = match slot {
                    Slot::Action(action) => Part::Undo(action),
                    Slot::Own(index) => Part::Drop(index),
                };
                let parts = [
                    Part::Row(slot),
                    Part::More(slot),
                    Part::Chord(slot, 0),
                    Part::Chord(slot, 1),
                    tool,
                ];
                let focus = parts.map(|part| Some(Spot::Own(Id::Keys(part))));
                let near =
                    parts.into_iter().any(|part| heat(part) > 0.4) || focus.contains(&form.focus());
                line.near.set_target(f32::from(near));
            }
            for spring in line.springs_mut() {
                spring.step(elapsed);
            }
            line.y.step_pixels(elapsed);
            for pill in &mut line.pills {
                pill.left.step_pixels(elapsed);
                pill.shown.step(elapsed);
            }
            line.pills.retain(|pill| !pill.shown.rests_at(false));
        }
        self.lines.retain(|line| !line.shown.rests_at(false));
        for card in &mut self.cards {
            card.top.step_pixels(elapsed);
            card.height.step_pixels(elapsed);
            card.shown.step(elapsed);
        }
        self.sought.step(elapsed);
        self.empty.step(elapsed);
        if let Some(field) = &mut self.field {
            field.step(elapsed);
        }
        self.field.take_if(|field| field.closed());
        if let Some((question, ..)) = &mut self.question {
            question.step(elapsed);
        }
        self.question.take_if(|(question, ..)| question.closed());
    }

    pub fn settled(&self) -> bool {
        self.sought.settled()
            && self.empty.settled()
            && self.lines.iter().all(Line::settled)
            && self
                .cards
                .iter()
                .all(|card| card.top.settled() && card.height.settled() && card.shown.settled())
            && self.field.as_ref().is_none_or(Field::settled)
            && self
                .question
                .as_ref()
                .is_none_or(|(question, ..)| question.settled())
    }

    pub fn draw_question(&self, sheet: &mut Sheet) {
        if let Some((question, ..)) = &self.question {
            question.draw(sheet);
        }
    }

    fn draw_search(&self, sheet: &mut Sheet, heat: f32, around: Rgba) {
        let theme = theme();
        let [x, y, width, height] = self.frame;
        let sought = self.sought.value.clamp(0.0, 1.0);
        let warm = INK_REST + INK_HEAT * (heat * 0.6).max(sought);
        sheet.panel(self.frame, height / 2.0, theme.text, warm);
        let middle = y + height / 2.0;
        let color = shade(around, theme.text, 0.6 + 0.4 * sought);
        icon_sized(sheet, Icon::Find, (x + 18.0, middle), 0.9, (color, 1.0));
        let left = x + SEARCH_LEFT;
        let waiting = (1.0 - sought * 2.0).max(0.0);
        sheet.text(
            "Type to search",
            (left, middle),
            query_style(theme.muted),
            waiting,
        );
        let look = query_style(theme.text);
        let across = sheet.width(&self.asked, look);
        let room = width - SEARCH_LEFT - 18.0;
        let start = left - (across - room).max(0.0);
        let shown = (sought * 2.0 - 1.0).max(0.0);
        sheet.within([left - 2.0, y, room + 5.0, height], |sheet| {
            sheet.text(&self.asked, (start, middle), look, shown);
            let caret = [start + across + 1.0, middle - 8.0, 1.5, 16.0];
            sheet.panel(caret, 0.75, theme.accent, shown);
        });
    }

    pub fn draw(&self, sheet: &mut Sheet, form: &Form<Spot<Id>>, around: Rgba) {
        let theme = theme();
        let heat = |part| form.heat(Spot::Own(Id::Keys(part)));
        self.draw_search(sheet, heat(Part::Find), around);
        let [left, y, width, height] = self.frame;
        let empty = self.empty.value.clamp(0.0, 1.0);
        let middle = y + height + BETWEEN + ROW;
        let look = style(13.0, Weight::MEDIUM, theme.muted, Align::Center);
        sheet.text("Nothing matches", (left + width / 2.0, middle), look, empty);
        let whole = sheet.opacity;
        for (index, card) in self.cards.iter().enumerate() {
            let shown = card.shown.value.clamp(0.0, 1.0);
            if shown <= 0.0 {
                continue;
            }
            sheet.opacity = whole * shown;
            let (top, height) = (card.top.value, card.height.value.max(1.0));
            let look = Tone::Heading.style(Align::Start);
            let at = (left + 2.0, top - HEADING + LINE / 2.0);
            sheet.text(TITLES[index], at, look, 1.0);
            let frame = [left, top, width, height];
            float(sheet, frame, around);
            let inside = [left + 1.0, top + 1.0, width - 2.0, (height - 2.0).max(0.0)];
            sheet.within(inside, |sheet| {
                let lines = self.lines.iter().filter(|line| line.card == index);
                for line in lines {
                    self.draw_line(sheet, form, line, top);
                }
                if index == OWN
                    && let Some(field) = &self.field
                {
                    field.draw(sheet);
                }
            });
        }
        sheet.opacity = whole;
    }

    fn draw_line(&self, sheet: &mut Sheet, form: &Form<Spot<Id>>, line: &Line, top: f32) {
        let theme = theme();
        let heat = |part| form.heat(Spot::Own(Id::Keys(part))).clamp(0.0, 1.0);
        let [left, _, width, _] = self.frame;
        let (y, shown) = (line.y.value, line.shown.value.clamp(0.0, 1.0));
        let before = sheet.opacity;
        sheet.opacity *= shown;
        let middle = y + ROW / 2.0;
        let edge = ((y - top) / 4.0).clamp(0.0, 1.0);
        let rule = [left + PAD, y, width - PAD * 2.0, 1.0];
        sheet.panel(rule, 0.0, theme.text, INK_LINE * edge);
        let whole = [left + 4.0, y + 3.0, width - 8.0, ROW - 6.0];
        let warm = match line.name {
            Name::Slot(slot) => heat(Part::Row(slot)),
            Name::Add => heat(Part::Add),
            Name::Offer(index) if index == self.chosen => 1.6,
            Name::Offer(index) => heat(Part::Offer(index)),
            _ => 0.0,
        };
        sheet.panel(whole, 7.0, theme.text, INK_HEAT * 0.7 * warm);
        let start = line
            .pills
            .iter()
            .filter(|pill| pill.shown.target() > 0.0)
            .map(|pill| pill.left.value)
            .fold(left + width - PAD - TOOL, f32::min);
        let inset = if line.name == Name::Add { 24.0 } else { 0.0 };
        if line.name == Name::Add {
            let color = shade(theme.muted, theme.text, warm.min(1.0));
            icon_sized(
                sheet,
                Icon::Plus,
                (left + PAD + 6.0, middle),
                0.9,
                (color, 1.0),
            );
        }
        let note = if line.note.is_empty() { 0.0 } else { 84.0 };
        let room = start - left - PAD - TOOL - 14.0 - inset - note;
        let look = Tone::Label.style(Align::Start);
        let at = (left + PAD + inset, middle);
        sheet.text_within(&line.label, at, look, room.max(20.0), 1.0);
        let look = Tone::Value.style(Align::End);
        sheet.text(line.note, (left + width - PAD, middle), look, 1.0);
        let still = matches!(line.name, Name::Fixed(_));
        for pill in &line.pills {
            let warm = match line.name {
                Name::Slot(slot) => heat(Part::Chord(slot, pill.place)),
                _ => 0.0,
            };
            pill.draw(sheet, middle, warm, still);
        }
        if let Name::Slot(slot) = line.name {
            let mut tool = |part, icon, shown: f32| {
                let Some([x, _, across, tall]) = form.frame(Spot::Own(Id::Keys(part))) else {
                    return;
                };
                let frame = [x, middle - tall / 2.0, across, tall];
                sheet.panel(
                    frame,
                    tall / 2.0,
                    theme.text,
                    INK_HEAT * 1.5 * heat(part) * shown,
                );
                let color = shade(theme.muted, theme.text, heat(part));
                let center = (x + across / 2.0, middle);
                icon_sized(sheet, icon, center, 0.85, (color, shown));
            };
            let bare = line.pills.iter().all(|pill| pill.shown.target() == 0.0);
            let near = line.near.value.clamp(0.0, 1.0);
            let seen = if bare { near.max(0.6) } else { near };
            let ready = form.ready(Spot::Own(Id::Keys(Part::More(slot))));
            tool(Part::More(slot), Icon::Plus, seen * ready);
            let undo = line.undo.value.clamp(0.0, 1.0);
            match slot {
                Slot::Action(action) => tool(Part::Undo(action), Icon::Undo, undo),
                Slot::Own(index) => tool(Part::Drop(index), Icon::Halt, undo * near.max(0.4)),
            }
        }
        sheet.opacity = before;
    }
}

fn wants(slot: Slot) -> &'static str {
    match slot {
        Slot::Action(action) => action.wants(),
        Slot::Own(_) => "Press the keys",
    }
}

fn complaint(problems: usize) -> Option<String> {
    let lines = match problems {
        0 => return None,
        1 => "1 line".into(),
        many => format!("{many} lines"),
    };
    Some(format!("{lines} in the shortcuts file could not be read"))
}
