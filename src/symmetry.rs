use std::{f32::consts::TAU, io, path::Path, sync::mpsc, thread};

use crate::{
    about::{self, Facts},
    app::{App, Key, Point, Screen, Turn, Waker},
    apps,
    book::{Book, Draft, FOOT, LINE, Layer, MARGIN, Names, PAD, Paint, Sketch, Spot, Tone},
    canvas::star,
    clip::{Errand, Piece, TEXT},
    config::{NVIDIA_DRIVER, Rgba},
    form::{Kind, Place},
    keyring::{Keyring, Part},
    modes::{self, Mode},
    person::{self, Person},
    places::with_horizon,
    profile::Profile,
    radios::{self, Band, Radios},
    remote::News,
    rows::{MODE_NAMES, Row},
    screens::Stage,
    settings::{self, Choices, Layout},
    sheet::{Frame, Sheet},
    specs::{self, Specs},
    spring::Spring,
    text::{Align, Text, capitalized},
    theme::theme,
    updates::{self, INSTALL, Report},
    vitals,
    widgets::{self, Icon},
};

const PAGES: Names = &[
    ("Screens", Icon::Screens),
    ("Wi-Fi", Icon::Waves),
    ("Bluetooth", Icon::Rune),
    ("Power", Icon::Moon),
    ("Input", Icon::Mouse),
    ("Shortcuts", Icon::Keys),
    ("Profile", Icon::Person),
    ("About", Icon::Planet),
];
const SCREENS: usize = 0;
const WIFI: usize = 1;
const BLUETOOTH: usize = 2;
const POWER: usize = 3;
const INPUT: usize = 4;
const KEYS: usize = 5;
const PROFILE: usize = 6;
const ABOUT: usize = 7;

const DOORS: [(&str, usize); 4] = [
    ("profile", PROFILE),
    ("shortcuts", KEYS),
    ("wifi", WIFI),
    ("bluetooth", BLUETOOTH),
];

const MARK: f32 = 5.0;
const STAGE: (f32, f32) = (210.0, 330.0);
const SPIN: f32 = 3.2;
const SPEC_NAMES: f32 = 0.34;
const MAIN_ROOM: f32 = 150.0;
const SEATS: [&str; 4] = [""; 4];

struct Card {
    title: &'static str,
    rows: &'static [Row],
}

const POWER_CARDS: [Card; 2] = [
    Card {
        title: "",
        rows: &[Row::Mode, Row::BatteryMode],
    },
    Card {
        title: "While you are away",
        rows: &[
            Row::ScreensOff,
            Row::LockWhenOff,
            Row::Sleep,
            Row::BatterySleep,
        ],
    },
];
const CREED: [(Tone, &str); 2] = [
    (Tone::Title, "Freedom and stability, in one chord."),
    (
        Tone::Label,
        "Everything here is yours to change, and every change has a way back.",
    ),
];
const CREED_LINE: f32 = 26.0;
const SPARING: &str = "Saver is slower and cooler, and keeps applications off the NVIDIA card. \
                       Maximum saves no power and is always ready.";

const INPUT_CARDS: [Card; 3] = [
    Card {
        title: "Mouse",
        rows: &[Row::PointerSpeed, Row::WheelSpeed, Row::MouseNatural],
    },
    Card {
        title: "Touchpad",
        rows: &[Row::TapToClick, Row::TouchpadNatural],
    },
    Card {
        title: "Keyboard",
        rows: &[Row::RepeatDelay, Row::RepeatRate],
    },
];

const PROFILE_CARDS: [Card; 1] = [Card {
    title: "Time",
    rows: &[Row::Clock],
}];
const FORMS: [usize; 3] = [POWER, INPUT, PROFILE];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Id {
    Reset(usize),
    Row(Row),
    Screen(u32),
    Main,
    Horizon(usize),
    Undo,
    Check,
    Keys(Part),
    Radio(radios::Id),
    Person(person::Part),
}

enum Found {
    Facts(Facts),
    Modes(Vec<Mode>),
    Report(Result<Report, String>),
    Apps(Vec<apps::App>),
    Specs(Specs),
}

struct Support {
    battery: bool,
    nvidia: bool,
    modes: Vec<Mode>,
}

impl Support {
    fn has(&self, row: Row) -> bool {
        match row {
            Row::Mode => self.modes.len() > 1,
            Row::BatteryMode => self.battery && self.modes.len() > 1,
            Row::BatterySleep => self.battery,
            _ => true,
        }
    }

    fn kind(&self, row: Row) -> Kind {
        match row {
            Row::Mode | Row::BatteryMode => Kind::Choice(&MODE_NAMES[..self.modes.len()]),
            _ => row.kind(),
        }
    }

    fn hint(&self, row: Row) -> &'static str {
        match row {
            Row::Mode if self.nvidia => SPARING,
            _ => row.hint(),
        }
    }
}

pub struct Symmetry {
    book: Book<Id>,
    support: Support,
    choices: Choices,
    save: fn(&Choices) -> io::Result<()>,
    resets: [Spring; PAGES.len()],
    keys: Keyring,
    radios: Radios,
    person: Person,
    specs: Specs,
    pasting: bool,
    knows_apps: bool,
    undo: Spring,
    stage: Stage,
    facts: Facts,
    report: Option<Result<Report, String>>,
    next_report: Option<Result<Report, String>>,
    report_shown: Spring,
    report_card: Option<(Frame, f32)>,
    report_arrived: bool,
    checking: bool,
    mark: Option<Point>,
    spinner: Spring,
    spin: f32,
    wake: Waker,
    sender: mpsc::Sender<Found>,
    found: mpsc::Receiver<Found>,
}

fn cards_of(page: usize) -> &'static [Card] {
    match page {
        POWER => &POWER_CARDS,
        INPUT => &INPUT_CARDS,
        PROFILE => &PROFILE_CARDS,
        _ => &[],
    }
}

fn page_named(name: &str) -> Option<usize> {
    let mut doors = DOORS.iter();
    doors.find(|(door, _)| *door == name).map(|(_, page)| *page)
}

pub fn door(name: &str) -> Option<&'static str> {
    let mut doors = DOORS.iter();
    doors.find(|(door, _)| *door == name).map(|(door, _)| *door)
}

fn band_of(page: usize) -> Option<Band> {
    match page {
        WIFI => Some(Band::Wifi),
        BLUETOOTH => Some(Band::Bluetooth),
        _ => None,
    }
}

fn megabytes(kilobytes: u64) -> String {
    format!("{} MB", (kilobytes + 512) / 1024)
}

fn spoken(risk: updates::Risk) -> &'static str {
    match risk {
        updates::Risk::Low => "Low risk",
        updates::Risk::Medium => "Medium risk",
        updates::Risk::High => "High risk",
    }
}

impl Symmetry {
    pub fn new(wake: Waker, page: Option<&str>) -> Self {
        let (sender, found) = mpsc::channel();
        let mut symmetry = Self {
            book: Book::new(PAGES),
            support: Support {
                battery: vitals::has_battery(),
                nvidia: Path::new(NVIDIA_DRIVER).exists(),
                modes: Vec::new(),
            },
            choices: settings::load(),
            save: Choices::save,
            resets: Default::default(),
            keys: Keyring::load(),
            radios: Radios::new(wake.clone()),
            person: Person::new(Profile::ours(), wake.clone()),
            specs: Specs::new(),
            pasting: false,
            knows_apps: false,
            undo: Spring::default(),
            stage: Stage::default(),
            facts: Facts::default(),
            report: None,
            next_report: None,
            report_shown: Spring::default(),
            report_card: None,
            report_arrived: false,
            checking: false,
            mark: None,
            spinner: Spring::default(),
            spin: 0.0,
            wake,
            sender,
            found,
        };
        symmetry.search(|| Found::Facts(about::gather()));
        symmetry.search(|| Found::Specs(specs::gather()));
        symmetry.search(|| Found::Modes(modes::offered()));
        if let Some(page) = page.and_then(page_named) {
            symmetry.book.start_at(page);
            symmetry.radios.look_at(band_of(page));
        }
        symmetry
    }

    fn all_rows(&self) -> impl Iterator<Item = Row> {
        FORMS.into_iter().flat_map(|page| self.rows(page))
    }

    fn rows(&self, page: usize) -> impl Iterator<Item = Row> {
        let rows = cards_of(page).iter().flat_map(|card| card.rows).copied();
        rows.filter(|row| self.support.has(*row))
    }

    fn search(&self, look: impl FnOnce() -> Found + Send + 'static) {
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        thread::spawn(move || {
            if sender.send(look()).is_ok() {
                wake();
            }
        });
    }

    fn on_page(&self, (x, y): Point) -> Point {
        (x, y + self.book.offset())
    }

    fn reopen(&mut self) {
        let page = self.book.page;
        let resets: [bool; PAGES.len()] = std::array::from_fn(|page| self.can_reset(page));
        let (undo, checking) = (self.stage.can_undo(), self.checking);
        let rows: Vec<Row> = self.rows(page).collect();
        let (keys, radios, person) = (&self.keys, &self.radios, &self.person);
        let many = self.stage.tiles().count() > 1;
        self.book.open(|id| match id {
            Id::Reset(other) => other == page && resets[other],
            Id::Row(row) => rows.contains(&row),
            Id::Screen(_) => page == SCREENS,
            Id::Main | Id::Horizon(_) => page == SCREENS && many,
            Id::Undo => page == SCREENS && undo,
            Id::Check => page == ABOUT && !checking,
            Id::Keys(part) => page == KEYS && keys.is_open(part),
            Id::Person(part) => page == PROFILE && person.is_open(part),
            Id::Radio(id) => {
                let (radios::Id::Switch(band) | radios::Id::Part(band, _)) = id;
                band_of(page) == Some(band) && radios.is_open(id)
            }
        });
        for (shown, can) in self.resets.iter_mut().zip(resets) {
            shown.set_target(f32::from(can));
        }
        self.undo.set_target(f32::from(undo));
    }

    fn can_reset(&self, page: usize) -> bool {
        if page == KEYS {
            return self.keys.can_reset();
        }
        self.usual(page) != self.choices
    }

    fn usual(&self, page: usize) -> Choices {
        let mut choices = self.choices.clone();
        let usual = Choices::default();
        for row in self.rows(page) {
            row.write(&mut choices, row.read(&usual));
        }
        if page == SCREENS {
            let layout = self.stage.layout();
            let names: Vec<&str> = layout.iter().map(|(name, _)| &**name).collect();
            choices.forget_screens(&names);
            choices.main_screen = None;
            choices.without_horizon.clear();
        }
        choices
    }

    fn turn_to(&mut self, page: usize) {
        if !self.book.turn_to(page) {
            return;
        }
        self.keys.leave();
        self.person.leave();
        self.hear_person();
        self.radios.look_at(band_of(page));
        if page == ABOUT {
            self.search(|| Found::Facts(about::gather()));
        }
        self.reopen();
    }

    fn apply(&mut self, choices: Choices) {
        if choices == self.choices {
            return;
        }
        self.choices = choices;
        match (self.save)(&self.choices) {
            Ok(()) => self.book.hush(),
            Err(error) => self.book.tell(format!("Not saved: {error}")),
        }
        self.reopen();
    }

    fn show_choices(&mut self) {
        let rows: Vec<Row> = self.all_rows().collect();
        for row in rows {
            let value = row.read(&self.choices);
            self.book.form.set(Spot::Own(Id::Row(row)), value);
        }
        self.show_main();
    }

    fn main(&self) -> f32 {
        self.stage.main(self.choices.main_screen.as_deref()) as f32
    }

    fn show_main(&mut self) {
        let main = self.main();
        self.book.form.set(Spot::Own(Id::Main), main);
        for (seat, on) in self.horizons().into_iter().enumerate() {
            let spot = Spot::Own(Id::Horizon(seat));
            self.book.form.set(spot, f32::from(on));
        }
    }

    fn horizons(&self) -> Vec<bool> {
        let main = self.choices.main_screen.as_deref();
        with_horizon(&self.choices.without_horizon, main, &self.stage.names())
    }

    fn place_horizon(&mut self, seat: usize, on: bool) {
        let mut chosen = self.horizons();
        let Some(place) = chosen.get_mut(seat) else {
            return;
        };
        *place = on;
        if chosen.contains(&true) {
            let mut choices = self.choices.clone();
            let names = self.stage.names();
            let without = &mut choices.without_horizon;
            without.retain(|name| !names.contains(&&**name));
            let off = names.iter().zip(&chosen).filter(|(_, on)| !**on);
            without.extend(off.map(|(name, _)| (*name).to_owned()));
            self.apply(choices);
        } else {
            self.book.tell("Horizon needs at least one screen.".into());
        }
        self.show_main();
    }

    fn adopt(&mut self, mut choices: Choices) {
        let modes = &self.support.modes;
        for mode in [&mut choices.mode, &mut choices.battery_mode] {
            if !modes.is_empty() && !modes.contains(mode) {
                *mode = Mode::Balanced;
            }
        }
        if choices != self.choices {
            self.choices = choices;
            self.show_choices();
            self.reopen();
        }
    }

    fn change(&mut self, row: Row, value: f32) {
        let mut choices = self.choices.clone();
        row.write(&mut choices, value);
        self.apply(choices);
        let spot = Spot::Own(Id::Row(row));
        if self.book.form.held() != Some(spot) || row.kind() == Kind::Switch {
            self.book.form.set(spot, row.read(&self.choices));
        }
    }

    fn reset(&mut self, page: usize) {
        if page == KEYS {
            self.keys.reset();
            return self.hear_keys();
        }
        if page == SCREENS {
            self.stage.remember();
        }
        self.apply(self.usual(page));
        self.show_choices();
    }

    fn hear_keys(&mut self) {
        let notice = self.keys.notice.take();
        self.hear(notice);
    }

    fn hear_person(&mut self) {
        let notice = self.person.notice.take();
        self.hear(notice);
    }

    fn hear(&mut self, notice: Option<String>) {
        match notice {
            Some(words) if words.is_empty() => self.book.hush(),
            Some(words) => self.book.tell(words),
            None => {}
        }
        self.book.spoil();
    }

    fn place_screens(&mut self, layout: Option<Layout>) {
        self.book.spoil();
        if let Some(layout) = layout {
            let mut choices = self.choices.clone();
            choices.remember_screens(layout);
            self.apply(choices);
        }
    }

    fn check(&mut self) {
        self.checking = true;
        self.spinner.set_target(1.0);
        self.report_shown.set_target(0.0);
        self.reopen();
        self.search(|| Found::Report(updates::check().map_err(|error| error.to_string())));
    }

    fn act(&mut self, did: Option<(Spot<Id>, f32)>) {
        match did {
            Some((Spot::Page(page), _)) => self.turn_to(page),
            Some((Spot::Own(Id::Reset(page)), _)) => self.reset(page),
            Some((Spot::Own(Id::Row(row)), value)) => self.change(row, value),
            Some((Spot::Own(Id::Main), value)) => {
                let mut choices = self.choices.clone();
                choices.main_screen = self.stage.name(value as usize);
                self.apply(choices);
            }
            Some((Spot::Own(Id::Horizon(seat)), value)) => self.place_horizon(seat, value > 0.5),
            Some((Spot::Own(Id::Undo), _)) => {
                let layout = self.stage.undo();
                self.place_screens(layout);
            }
            Some((Spot::Own(Id::Check), _)) => self.check(),
            Some((Spot::Own(Id::Keys(part)), _)) => {
                self.keys.act(part);
                self.hear_keys();
            }
            Some((Spot::Own(Id::Radio(id)), value)) => {
                self.radios.act(id, value);
                self.book.spoil();
            }
            Some((Spot::Own(Id::Person(part)), _)) => {
                self.person.act(part);
                self.hear_person();
                self.reopen();
            }
            Some((Spot::Own(Id::Screen(_)), _)) | None => {}
        }
    }

    fn draft(&mut self, page: usize, text: &mut Text) -> Draft<Id> {
        let mut sketch = self.book.sketch(text);
        sketch.header(PAGES[page].0);
        match page {
            SCREENS => self.sketch_screens(&mut sketch),
            ABOUT => self.sketch_about(&mut sketch),
            KEYS => self.keys.sketch(&mut sketch),
            PROFILE => self.sketch_profile(&mut sketch),
            _ if let Some(band) = band_of(page) => {
                self.radios.sketch(&mut sketch, band, Id::Radio);
            }
            _ => {
                for card in cards_of(page) {
                    self.sketch_rows(&mut sketch, card);
                }
            }
        }
        if page != ABOUT && band_of(page).is_none() {
            sketch.corner_button(Id::Reset(page), "Reset");
        }
        sketch.done()
    }

    fn sketch_profile(&mut self, sketch: &mut Sketch<Id>) {
        self.person.sketch(sketch, Id::Person);
        for card in &PROFILE_CARDS {
            self.sketch_rows(sketch, card);
        }
        if self.specs.is_empty() {
            return;
        }
        sketch.heading("This computer");
        sketch.card(|sketch| {
            for (index, (name, words)) in self.specs.iter().enumerate() {
                sketch.fact_with(name, words, index == 0, SPEC_NAMES);
            }
        });
    }

    fn sketch_rows(&self, sketch: &mut Sketch<Id>, card: &Card) {
        let support = &self.support;
        let rows = card.rows.iter().filter(|row| support.has(**row));
        let mut rows = rows.peekable();
        if rows.peek().is_none() {
            return;
        }
        sketch.heading(card.title);
        sketch.card(|sketch| {
            for (index, row) in rows.enumerate() {
                if index > 0 {
                    sketch.rule();
                }
                let (kind, hint) = (support.kind(*row), support.hint(*row));
                sketch.setting(Id::Row(*row), kind, row.label(), hint);
            }
        });
    }

    fn sketch_screens(&mut self, sketch: &mut Sketch<Id>) {
        let many = self.stage.tiles().count();
        let alone = many < 2;
        let below = if alone { 0.0 } else { MAIN_ROOM };
        let left = self.book.size.1 - sketch.y - MARGIN - FOOT - below;
        let height = left.clamp(STAGE.0, STAGE.1).round();
        let stage = [sketch.left, sketch.y, sketch.width, height];
        self.stage.resize(stage);
        sketch.card(|sketch| {
            sketch.y += height;
            for (key, frame) in self.stage.tiles() {
                sketch.control(Id::Screen(key), Kind::Drawn, Place::new(frame, 9.0));
            }
            sketch.rule();
            let words = if alone {
                "Connect another screen to arrange them."
            } else {
                "Drag a screen to where it stands on your desk."
            };
            sketch.offer(words, Id::Undo, "Undo");
        });
        if alone {
            return;
        }
        sketch.heading("");
        sketch.card(|sketch| {
            let seats = Kind::Choice(&SEATS[..many.min(SEATS.len())]);
            let hint = "The lock and login screens ask for the password here. \
                        While it is unplugged, the laptop takes over.";
            sketch.setting(Id::Main, seats, "Main screen", hint);
        });
        sketch.heading("Horizon");
        sketch.card(|sketch| {
            for (seat, title) in self.stage.titles().into_iter().enumerate() {
                if seat > 0 {
                    sketch.rule();
                }
                let hint = if seat == 0 {
                    "Without it, minimized windows fly to the nearest screen that has it."
                } else {
                    ""
                };
                sketch.setting(Id::Horizon(seat), Kind::Switch, title, hint);
            }
        });
    }

    fn sketch_about(&mut self, sketch: &mut Sketch<Id>) {
        let height = widgets::MARK.1 * MARK;
        self.mark = Some((sketch.left + sketch.width / 2.0, sketch.y + height / 2.0));
        sketch.y += height + PAD * 2.0;
        let middle = sketch.left + sketch.width / 2.0;
        for (tone, words) in CREED {
            let look = tone.style(Align::Center);
            for words in sketch.text.wrap(words, look, sketch.inside(), 3) {
                let at = (middle, sketch.y + CREED_LINE / 2.0);
                sketch.line(
                    words,
                    at,
                    (tone, Align::Center),
                    f32::INFINITY,
                    Layer::Always,
                );
                sketch.y += CREED_LINE;
            }
            sketch.y += PAD / 2.0;
        }
        sketch.y += PAD;
        let facts = &self.facts;
        sketch.heading("Versions");
        sketch.card(|sketch| {
            if facts.versions.is_empty() {
                sketch.fact("No version is saved yet", "", true);
            }
            for (index, (name, words)) in facts.versions.iter().enumerate() {
                sketch.fact(name, words, index == 0);
            }
        });
        sketch.heading("Memory");
        sketch.card(|sketch| {
            for (index, (name, kilobytes)) in facts.memory.iter().enumerate() {
                sketch.fact(name, &megabytes(*kilobytes), index == 0);
            }
            let total = facts.memory.iter().map(|(_, kilobytes)| kilobytes).sum();
            sketch.fact("Together", &megabytes(total), facts.memory.is_empty());
        });
        sketch.heading("System updates");
        let mut closed = 0.0;
        let frame = sketch.card(|sketch| {
            let top = sketch.y;
            let words = "Shows what apt would change. Nothing is installed.";
            sketch.offer(words, Id::Check, "Check");
            closed = sketch.y - top;
            if let Some(report) = &self.report {
                sketch_report(sketch, report);
            }
        });
        self.report_card = Some((frame, closed));
    }
}

fn sketch_report(sketch: &mut Sketch<Id>, report: &Result<Report, String>) {
    let room = sketch.inside();
    let layer = Layer::Late;
    let report = match report {
        Ok(report) => report,
        Err(problem) => {
            sketch.wrapped(problem, Tone::Hint, room, 6, layer);
            sketch.y += PAD;
            return;
        }
    };
    let pair = |sketch: &mut Sketch<Id>, words: &str, value: &str| {
        sketch.pair(words, value, sketch.y + LINE / 2.0, 0.7, layer);
        sketch.y += LINE + 4.0;
    };
    if report.count == 0 {
        pair(sketch, "No updates are waiting", "");
    } else {
        let waiting = match report.count {
            1 => "1 package is waiting".into(),
            count => format!("{count} packages are waiting"),
        };
        pair(sketch, &waiting, spoken(report.risk));
        sketch.wrapped(report.risk.advice(), Tone::Hint, room, 6, layer);
        for reason in &report.reasons {
            sketch.y += 14.0;
            pair(sketch, &capitalized(reason.area), spoken(reason.risk));
            if !reason.removed.is_empty() {
                let words = format!("Will be removed: {}", reason.removed);
                sketch.wrapped(&words, Tone::Hint, room, 4, layer);
            }
            if !reason.changed.is_empty() {
                sketch.wrapped(&reason.changed, Tone::Hint, room, 4, layer);
            }
        }
        sketch.y += 14.0;
        let words = format!(
            "This is an estimate from the kind of packages. To install them, run {INSTALL} \
             in a terminal."
        );
        sketch.wrapped(&words, Tone::Hint, room, 4, layer);
    }
    for note in &report.notes {
        sketch.y += 6.0;
        sketch.wrapped(note, Tone::Hint, room, 4, layer);
    }
    sketch.y += PAD;
}

impl Paint for Symmetry {
    type Id = Id;

    fn words(&self, id: Id) -> String {
        match id {
            Id::Row(row) => row.words(&self.choices),
            _ => String::new(),
        }
    }

    fn shown(&self, id: Id) -> f32 {
        match id {
            Id::Reset(page) => self.resets[page].value,
            Id::Undo => self.undo.value,
            Id::Check => 1.0 - 0.5 * self.spinner.value,
            _ => 1.0,
        }
    }

    fn late(&self) -> f32 {
        ((self.report_shown.value - 0.4) / 0.6).clamp(0.0, 1.0)
    }

    fn card(&self, page: usize, frame: Frame) -> Frame {
        let [x, y, width, height] = frame;
        match self.report_card {
            Some((card, closed)) if page == ABOUT && card == frame => {
                let shown = self.report_shown.value.clamp(0.0, 1.0);
                [x, y, width, closed + (height - closed) * shown]
            }
            _ => frame,
        }
    }

    fn on_card(&self, sheet: &mut Sheet, page: usize, _: Frame) {
        if page == SCREENS {
            self.stage.draw_sky(sheet);
        }
    }

    fn control(&self, sheet: &mut Sheet, id: Id, _: Rgba) -> bool {
        if id == Id::Main
            && let Some(frame) = self.book.form.frame(Spot::Own(id))
        {
            let shown = self.book.form.shown(Spot::Own(id));
            widgets::choice(sheet, frame, &self.stage.titles(), shown);
            return true;
        }
        if id == Id::Check
            && let Some([x, y, _, height]) = self.book.form.frame(Spot::Own(id))
        {
            let shown = self.spinner.value.clamp(0.0, 1.0);
            let center = (x - 18.0, y + height / 2.0);
            let shape = star(center, 7.0 * shown.max(0.1), self.spin);
            sheet.path(shape, None, theme().accent, shown);
        }
        false
    }

    fn on_page(&self, sheet: &mut Sheet, page: usize, ground: Rgba, around: Rgba) {
        if page == KEYS {
            self.keys.draw(sheet, &self.book.form, around);
        }
        if page == PROFILE {
            self.person.draw(sheet);
        }
        if let Some(band) = band_of(page) {
            let heat = |id| self.book.form.heat(Spot::Own(Id::Radio(id)));
            self.radios.draw(sheet, band, heat, around);
        }
        if page == SCREENS {
            let heat = |key| self.book.form.heat(Spot::Own(Id::Screen(key)));
            self.stage.draw(sheet, ground, heat);
        }
        if page == ABOUT
            && let Some(center) = self.mark
        {
            sheet.path(widgets::mark(center, MARK), None, theme().text, 1.0);
        }
    }
}

impl App for Symmetry {
    fn arrange(&mut self, text: &mut Text) {
        self.keys.arrange(text, self.book.size);
        self.person.arrange(text);
        if self.book.page == KEYS && !std::mem::replace(&mut self.knows_apps, true) {
            self.search(|| Found::Apps(apps::installed()));
        }
        if !self.book.take_stale() {
            return;
        }
        let drafts = (0..PAGES.len()).map(|page| self.draft(page, text));
        let drafts = drafts.collect();
        let rows = self.all_rows();
        let spots = rows.map(|row| (Spot::Own(Id::Row(row)), row.read(&self.choices)));
        let switches = Band::ALL.into_iter().filter_map(|band| {
            let on = f32::from(self.radios.on(band)?);
            Some((Spot::Own(Id::Radio(radios::Id::Switch(band))), on))
        });
        let main = [(Spot::Own(Id::Main), self.main())];
        let horizons = self.horizons().into_iter().enumerate();
        let horizons = horizons.map(|(seat, on)| (Spot::Own(Id::Horizon(seat)), f32::from(on)));
        let new: Vec<_> = spots
            .chain(switches)
            .chain(main)
            .chain(horizons)
            .filter(|(spot, _)| self.book.form.frame(*spot).is_none())
            .collect();
        self.book.lay(drafts);
        self.person.arrange(text);
        for (spot, value) in new {
            self.book.form.start(spot, value);
        }
        if std::mem::take(&mut self.report_arrived)
            && let Some((frame, _)) = self.report_card
        {
            self.book.reveal(ABOUT, frame);
        }
        if let Some(frame) = self.keys.shows.take() {
            self.book.reveal(KEYS, frame);
        }
        self.reopen();
    }

    fn draw(&self, sheet: &mut Sheet) {
        self.book.draw(sheet, self);
        self.keys.draw_question(sheet);
    }

    fn step(&mut self, elapsed: f32) {
        self.book.step(elapsed);
        self.stage.step(elapsed);
        self.keys.step(elapsed, &self.book.form);
        self.radios.step(elapsed);
        self.person.step(elapsed);
        self.undo.step(elapsed);
        self.report_shown.step(elapsed);
        self.spinner.step(elapsed);
        for shown in &mut self.resets {
            shown.step(elapsed);
        }
        if !self.spinner.rests_at(false) {
            self.spin = (self.spin + SPIN * elapsed) % TAU;
        }
        if self.report_shown.value <= 0.02
            && let Some(report) = self.next_report.take()
        {
            self.report = Some(report);
            self.report_shown.set_target(1.0);
            self.report_arrived = true;
            self.book.spoil();
        }
    }

    fn settled(&self) -> bool {
        self.book.settled()
            && self.stage.settled()
            && self.keys.settled()
            && self.radios.settled(band_of(self.book.page))
            && self.person.settled()
            && self.undo.settled()
            && self.report_shown.settled()
            && self.next_report.is_none()
            && self.spinner.rests_at(false)
            && self.resets.iter().all(Spring::settled)
    }

    fn closed(&self) -> bool {
        self.book.closed
    }

    fn resize(&mut self, size: (f32, f32)) {
        self.book.resize(size);
    }

    fn style_changed(&mut self) {
        self.book.spoil();
    }

    fn activate(&mut self, active: bool) {
        self.book.activate(active);
        if !active && self.keys.is_learning() {
            self.keys.leave();
            self.book.hush();
            self.book.spoil();
        }
    }

    fn point(&mut self, at: Option<Point>) {
        if self.keys.point(at) {
            return self.book.form.point(None);
        }
        match (self.book.form.held(), at) {
            (Some(Spot::Own(Id::Screen(_))), Some(at)) => self.stage.drag(self.on_page(at)),
            (Some(_), Some(at)) => {
                let did = self.book.form.drag(at);
                self.act(did);
            }
            (Some(_), None) => {}
            (None, at) => self.book.form.point(at),
        }
    }

    fn press(&mut self, at: Point) {
        if self.book.page == KEYS {
            let taken = self.keys.press(at, self.book.offset());
            self.hear_keys();
            if taken {
                return;
            }
        }
        if self.book.page == PROFILE && self.person.press(self.on_page(at)) {
            return;
        }
        let did = self.book.form.press(at);
        if self.person.is_writing()
            && did.is_none_or(|(spot, _)| spot != Spot::Own(Id::Person(person::Part::Name)))
        {
            self.person.leave();
            self.hear_person();
        }
        if let Some((Spot::Own(Id::Screen(key)), _)) = did {
            self.stage.grab(key, self.on_page(at));
        }
        self.act(did);
    }

    fn release(&mut self) {
        self.keys.release();
        match self.book.form.release() {
            Some(spot @ Spot::Own(Id::Row(row))) => {
                self.book.form.set(spot, row.read(&self.choices));
            }
            Some(Spot::Own(Id::Screen(_))) => {
                let layout = self.stage.drop();
                self.place_screens(layout);
            }
            _ => {}
        }
    }

    fn scroll(&mut self, turn: Turn) {
        self.book.scroll(turn);
    }

    fn key(&mut self, key: Key) {
        let focus = self.book.form.focus();
        if self.book.page == WIFI && self.radios.is_writing() {
            if key == Key::Control('v') {
                self.pasting = true;
                return;
            }
            if self.radios.key(key) {
                self.book.spoil();
                return;
            }
        }
        if self.book.page == PROFILE && self.person.is_writing() {
            if key == Key::Control('v') {
                self.pasting = true;
                return;
            }
            if self.person.key(key) {
                return self.hear_person();
            }
        }
        if self.book.page == KEYS {
            if key == Key::Control('v') && self.keys.is_writing() {
                self.pasting = true;
                return;
            }
            let before = self.keys.query().len();
            if self.keys.key(key, matches!(focus, Some(Spot::Own(_)))) {
                if self.keys.query().len() != before {
                    self.book.form.leave();
                    self.book.rise();
                }
                return self.hear_keys();
            }
            if focus.is_none() && key == Key::Down {
                self.book.enter();
                return;
            }
        }
        if let Some(spot @ Spot::Own(Id::Screen(tile))) = focus
            && matches!(key, Key::Up | Key::Down | Key::Left | Key::Right)
        {
            let layout = self.stage.push(tile, key);
            self.place_screens(layout);
            self.book.form.focus_on(spot);
            return;
        }
        let did = self.book.key(key);
        self.act(did);
    }

    fn screens_changed(&mut self, screens: &[Screen]) {
        self.stage.update(screens);
        self.show_main();
        self.book.spoil();
    }

    fn settings_changed(&mut self) {
        self.adopt(settings::load());
    }

    fn errand(&mut self) -> Option<Errand> {
        std::mem::take(&mut self.pasting).then_some(Errand::Fetch(TEXT))
    }

    fn paste(&mut self, piece: Option<Piece>) {
        if let Some((_, words)) = piece {
            if self.book.page == WIFI {
                self.radios.write(words.trim_end_matches(['\r', '\n']));
            } else if self.book.page == PROFILE {
                self.person.write(&words);
            } else {
                self.keys.paste(&words);
            }
            self.book.spoil();
        }
    }

    fn told(&mut self, news: &News) {
        match news {
            News::Shortcuts => self.keys.reload(),
            News::Learned(words) => self.keys.learned(words),
            News::Turn(page) => {
                if let Some(page) = page_named(page) {
                    self.turn_to(page);
                }
            }
            _ => return,
        }
        self.hear_keys();
    }

    fn woken(&mut self) {
        let before = Band::ALL.map(|band| self.radios.on(band));
        if self.radios.learn() {
            for (band, before) in Band::ALL.into_iter().zip(before) {
                let on = self.radios.on(band);
                if on != before {
                    let spot = Spot::Own(Id::Radio(radios::Id::Switch(band)));
                    self.book.form.set(spot, f32::from(on == Some(true)));
                }
            }
            self.book.spoil();
        }
        if self.person.learn() {
            self.hear_person();
        }
        while let Ok(found) = self.found.try_recv() {
            match found {
                Found::Facts(facts) => {
                    self.facts = facts;
                    self.book.spoil();
                }
                Found::Specs(specs) => {
                    self.specs = specs;
                    self.book.spoil();
                }
                Found::Modes(modes) => {
                    self.support.modes = modes;
                    self.adopt(self.choices.clone());
                    self.book.spoil();
                }
                Found::Apps(apps) => {
                    self.keys.meet(apps);
                    self.book.spoil();
                }
                Found::Report(report) => {
                    self.next_report = Some(report);
                    self.checking = false;
                    self.spinner.set_target(0.0);
                    self.reopen();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use super::*;
    use crate::{
        bluetooth::Ether,
        desk::Desk,
        modes::MODES,
        places::Area,
        roster,
        shortcuts::{Action, Chord, Shortcuts, Slot, Start},
        wifi::{Air, Guard, Stage, pretended},
    };

    const SOON: Duration = Duration::from_millis(300);

    fn desk() -> Desk<Symmetry> {
        let mut symmetry = Symmetry::new(Arc::new(|| {}), None);
        symmetry.radios.still = true;
        symmetry.person = Person::new(None, Arc::new(|| {}));
        symmetry.support = Support {
            battery: true,
            nvidia: true,
            modes: MODES.into(),
        };
        symmetry.choices = Choices::default();
        symmetry.save = |_| Ok(());
        let screen = |name: &str, x| Screen {
            name: name.into(),
            area: Area::new((x, 0), (1920, 1080)),
        };
        symmetry.screens_changed(&[screen("HDMI-A-1", 0), screen("eDP-1", 1920)]);
        Desk::new(symmetry)
    }

    fn frame(desk: &Desk<Symmetry>, id: Id) -> Frame {
        desk.app.book.form.frame(Spot::Own(id)).unwrap()
    }

    fn click(desk: &mut Desk<Symmetry>, id: Id) {
        let [x, y, width, height] = frame(desk, id);
        let up = desk.app.book.offset();
        desk.click((x + width / 2.0, y + height / 2.0 - up));
    }

    fn open(desk: &mut Desk<Symmetry>, page: usize) {
        let place = desk.app.book.form.frame(Spot::Page(page));
        let [x, y, width, height] = place.unwrap();
        desk.click((x + width / 2.0, y + height / 2.0));
        assert_eq!(desk.app.book.page, page);
    }

    #[test]
    fn everything_works_with_the_keyboard_alone() {
        let mut desk = desk();
        desk.keys(&[Key::Down, Key::Down, Key::Down]);
        assert_eq!(desk.app.book.page, POWER);
        desk.keys(&[Key::Right, Key::Right]);
        assert_eq!(desk.app.choices.mode, Mode::Maximum);
        desk.keys(&[Key::Down, Key::Left, Key::Left]);
        assert_eq!(desk.app.choices.battery_mode, Mode::Saver);
        desk.keys(&[Key::Down, Key::Right]);
        assert_eq!(desk.app.choices.screens_off, Some(20));
        desk.keys(&[Key::Down, Key::Press]);
        assert!(desk.app.choices.lock_when_off);
        desk.keys(&[Key::Down, Key::Left, Key::Down, Key::Left]);
        let sleep = (desk.app.choices.sleep, desk.app.choices.battery_sleep);
        assert_eq!(sleep, (Some(120), Some(15)));
        desk.keys(&[Key::Next, Key::Press]);
        assert_eq!(desk.app.choices, Choices::default());
        desk.keys(&[Key::Next, Key::Down, Key::Next, Key::Left, Key::Left]);
        assert_eq!(desk.app.book.page, INPUT);
        assert_eq!(desk.app.choices.pointer_speed, -0.2);
        desk.keys(&[Key::Previous, Key::Up]);
        desk.keys(&[Key::Up; 5]);
        desk.keys(&[Key::Next, Key::Up]);
        assert_eq!(desk.app.book.page, SCREENS);
        let layout = &desk.app.choices.screens[0];
        assert_eq!((layout[0].1, layout[1].1), ((0, 0), (0, 1080)));
        desk.keys(&[Key::Close]);
        assert!(desk.app.closed());
    }

    #[test]
    fn the_mouse_changes_and_resets_what_it_clicks() {
        let mut desk = desk();
        open(&mut desk, INPUT);
        click(&mut desk, Id::Row(Row::TapToClick));
        assert!(!desk.app.choices.tap_to_click);
        click(&mut desk, Id::Row(Row::WheelSpeed));
        assert_eq!(desk.app.choices.wheel_speed, 2.25);
        assert_eq!(desk.app.resets[INPUT].value, 1.0);
        assert_eq!(desk.app.resets[POWER].value, 0.0);
        click(&mut desk, Id::Reset(INPUT));
        assert_eq!(desk.app.choices, Choices::default());
        assert_eq!(desk.app.resets[INPUT].value, 0.0);
    }

    fn at_the_radios() -> (Desk<Symmetry>, [mpsc::Receiver<String>; 2]) {
        let mut desk = desk();
        let air = Air::pretended(&[
            pretended("Home", 80, Guard::Password, Stage::Joined),
            pretended("Cafe", 60, Guard::Open, Stage::Idle),
            pretended("Next", 60, Guard::Password, Stage::Idle),
        ]);
        let wishes = desk.app.radios.pretend(air, Ether::default());
        desk.app.woken();
        open(&mut desk, WIFI);
        (desk, wishes)
    }

    fn told(wishes: &mpsc::Receiver<String>) -> Option<String> {
        wishes.recv_timeout(SOON).ok()
    }

    #[test]
    fn a_password_is_asked_for_only_where_it_is_needed() {
        let (mut desk, [wifi, _]) = at_the_radios();
        let line = |key| Id::Radio(radios::Id::Part(Band::Wifi, roster::Part::Line(key)));
        click(&mut desk, line(2));
        assert_eq!(told(&wifi).as_deref(), Some("join Cafe "));
        click(&mut desk, line(3));
        desk.keys(&"short".chars().map(Key::Letter).collect::<Vec<_>>());
        desk.keys(&[Key::Press]);
        assert_eq!(told(&wifi), None);
        desk.keys(&[Key::Erase, Key::Space, Key::Letter('é')]);
        desk.keys(&[Key::Letter('1'), Key::Letter('2'), Key::Press]);
        assert_eq!(told(&wifi).as_deref(), Some("join Next shor é12"));
        assert!(!desk.app.radios.is_writing() && !desk.app.closed());
        click(&mut desk, line(3));
        assert!(desk.app.radios.is_writing());
        desk.keys(&[Key::Letter('a'), Key::Close]);
        assert!(!desk.app.radios.is_writing() && !desk.app.closed());
        desk.keys(&[Key::Close]);
        assert!(desk.app.closed());
    }

    #[test]
    fn the_radios_can_be_turned_off_and_left() {
        let (mut desk, [wifi, _]) = at_the_radios();
        let part = |part| Id::Radio(radios::Id::Part(Band::Wifi, part));
        click(&mut desk, part(roster::Part::Leave(1)));
        assert_eq!(told(&wifi).as_deref(), Some("leave"));
        click(&mut desk, Id::Radio(radios::Id::Switch(Band::Wifi)));
        assert_eq!(told(&wifi).as_deref(), Some("switch false"));
        assert_eq!(desk.show(), [0; 4]);
        open(&mut desk, BLUETOOTH);
        assert_eq!(desk.show(), [0; 4]);
    }

    #[test]
    fn dragging_a_slider_rests_on_a_step() {
        let mut desk = desk();
        open(&mut desk, INPUT);
        let row = Row::PointerSpeed;
        let [x, y, width, _] = frame(&desk, Id::Row(row));
        desk.app.press((x + width * 0.3, y + 10.0));
        for step in 0..30 {
            let at = (x + width * 0.3 + step as f32 * 3.1, y - 40.0);
            desk.app.point(Some(at));
            desk.frame();
        }
        desk.app.release();
        desk.rest();
        let speed = desk.app.choices.pointer_speed;
        assert_eq!((speed * 20.0).round() / 20.0, speed);
        let shown = desk.app.book.form.shown(Spot::Own(Id::Row(row)));
        assert_eq!(shown, row.read(&desk.app.choices));
    }

    #[test]
    fn a_dragged_screen_is_saved_and_can_be_undone() {
        let mut desk = desk();
        let (laptop, [x, y, width, height]) = desk.app.stage.tiles().nth(1).unwrap();
        let start = (x + width / 2.0, y + height / 2.0);
        desk.app.press(start);
        for step in 1..=20 {
            let share = step as f32 / 20.0;
            let at = (start.0 - width * share, start.1 + height * share);
            desk.app.point(Some(at));
            desk.frame();
        }
        let held = desk.app.book.form.held();
        assert_eq!(held, Some(Spot::Own(Id::Screen(laptop))));
        assert!(desk.app.choices.screens.is_empty());
        desk.app.release();
        desk.rest();
        let layout = desk.app.choices.screens[0].clone();
        assert_eq!(layout[1], ("eDP-1".into(), (0, 1080)));
        assert_eq!(desk.app.undo.value, 1.0);
        click(&mut desk, Id::Undo);
        assert_eq!(desk.app.choices.screens[0][1].1, (1920, 0));
        assert_eq!(desk.app.undo.value, 0.0);
        click(&mut desk, Id::Reset(SCREENS));
        assert!(desk.app.choices.screens.is_empty());
    }

    #[test]
    fn the_main_screen_is_chosen_and_the_laptop_stands_in() {
        let mut desk = desk();
        let shown = |desk: &Desk<Symmetry>| desk.app.book.form.shown(Spot::Own(Id::Main));
        assert_eq!((desk.app.main(), shown(&desk)), (1.0, 1.0));
        let [x, y, width, height] = frame(&desk, Id::Main);
        let up = desk.app.book.offset();
        desk.click((x + width * 0.25, y + height / 2.0 - up));
        assert_eq!(desk.app.choices.main_screen.as_deref(), Some("HDMI-A-1"));
        assert_eq!(shown(&desk), 0.0);
        let screen = |name: &str, x| Screen {
            name: name.into(),
            area: Area::new((x, 0), (1920, 1080)),
        };
        desk.app.screens_changed(&[screen("eDP-1", 0)]);
        desk.rest();
        assert!(desk.app.book.form.frame(Spot::Own(Id::Main)).is_none());
        assert_eq!(desk.app.choices.main_screen.as_deref(), Some("HDMI-A-1"));
        let both = [screen("HDMI-A-1", 0), screen("eDP-1", 1920)];
        desk.app.screens_changed(&both);
        desk.rest();
        assert_eq!(shown(&desk), 0.0);
        click(&mut desk, Id::Reset(SCREENS));
        assert_eq!(desk.app.choices.main_screen, None);
        assert_eq!(shown(&desk), 1.0);
    }

    #[test]
    fn horizon_leaves_a_screen_but_never_the_last_one() {
        let mut desk = desk();
        let shown = |desk: &Desk<Symmetry>| {
            [0, 1].map(|seat| desk.app.book.form.shown(Spot::Own(Id::Horizon(seat))))
        };
        assert_eq!(shown(&desk), [1.0, 1.0]);
        click(&mut desk, Id::Horizon(1));
        assert_eq!(desk.app.choices.without_horizon, ["eDP-1"]);
        assert_eq!(shown(&desk), [1.0, 0.0]);
        click(&mut desk, Id::Horizon(0));
        assert_eq!(desk.app.choices.without_horizon, ["eDP-1"]);
        assert_eq!(shown(&desk), [1.0, 0.0]);
        click(&mut desk, Id::Horizon(1));
        assert!(desk.app.choices.without_horizon.is_empty());
        click(&mut desk, Id::Horizon(0));
        click(&mut desk, Id::Reset(SCREENS));
        assert_eq!(shown(&desk), [1.0, 1.0]);
    }

    #[test]
    fn a_name_is_changed_by_clicking_and_typing() {
        let folder = std::env::temp_dir().join(format!("euphony-person-{}", std::process::id()));
        let profile = Profile::within(folder.clone());
        let mut desk = desk();
        desk.app.person = Person::new(Some(profile.clone()), Arc::new(|| {}));
        open(&mut desk, PROFILE);
        let rename = Id::Person(person::Part::Name);
        let write = |desk: &mut Desk<Symmetry>, words: &str| {
            desk.keys(&[Key::Control('a')]);
            let letters: Vec<Key> = words.chars().map(Key::Letter).collect();
            desk.keys(&letters);
        };
        click(&mut desk, rename);
        write(&mut desk, "Moon");
        desk.keys(&[Key::Press]);
        assert_eq!(profile.name().as_deref(), Some("Moon"));
        click(&mut desk, rename);
        write(&mut desk, "Sun");
        desk.keys(&[Key::Close]);
        assert_eq!(profile.name().as_deref(), Some("Moon"));
        click(&mut desk, rename);
        write(&mut desk, "Star");
        click(&mut desk, rename);
        assert_eq!(profile.name().as_deref(), Some("Star"));
        click(&mut desk, rename);
        write(&mut desk, "Comet");
        desk.click((850.0, 550.0));
        assert_eq!(profile.name().as_deref(), Some("Comet"));
        click(&mut desk, rename);
        write(&mut desk, "Nova");
        open(&mut desk, ABOUT);
        assert_eq!(profile.name().as_deref(), Some("Nova"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_clock_is_chosen_on_the_profile_page() {
        let mut desk = desk();
        open(&mut desk, PROFILE);
        let row = Id::Row(Row::Clock);
        let [x, y, width, height] = frame(&desk, row);
        let up = desk.app.book.offset();
        desk.click((x + width * 0.75, y + height / 2.0 - up));
        assert!(desk.app.choices.twelve_hour && desk.app.can_reset(PROFILE));
        desk.app.reset(PROFILE);
        assert!(!desk.app.choices.twelve_hour);
    }

    #[test]
    fn a_resting_window_draws_nothing() {
        let mut desk = desk();
        for page in [ABOUT, POWER, SCREENS, INPUT] {
            open(&mut desk, page);
            assert_eq!(desk.show(), [0; 4]);
        }
    }

    #[test]
    fn every_size_keeps_the_controls_inside() {
        let mut desk = desk();
        for (width, height) in [(1, 1), (480, 360), (610, 400), (860, 560), (1920, 1080)] {
            desk.resize((width, height));
            for page in 0..PAGES.len() {
                desk.app.turn_to(page);
                desk.rest();
            }
            if width < 400 {
                continue;
            }
            let side = desk.app.book.side();
            for row in desk.app.all_rows() {
                let [x, _, across, _] = frame(&desk, Id::Row(row));
                assert!(x > side && x + across < width as f32, "{row:?} {width}");
            }
        }
    }

    #[test]
    fn only_what_the_computer_can_do_is_shown() {
        let mut desk = desk();
        let hidden = |desk: &Desk<Symmetry>, row| {
            let spot = Spot::Own(Id::Row(row));
            desk.app.book.form.frame(spot).is_none()
        };
        let tell = |desk: &mut Desk<Symmetry>, modes: &[Mode]| {
            let news = Found::Modes(modes.into());
            while desk.app.found.recv_timeout(SOON).is_ok() {}
            desk.app.sender.send(news).unwrap();
            desk.app.woken();
            desk.rest();
        };
        open(&mut desk, POWER);
        click(&mut desk, Id::Row(Row::Sleep));
        assert_eq!(desk.app.choices.sleep, Some(60));
        desk.app.choices.mode = Mode::Maximum;

        desk.app.support.battery = false;
        tell(&mut desk, &MODES[..2]);
        assert!(!hidden(&desk, Row::Mode) && !hidden(&desk, Row::Sleep));
        assert!(hidden(&desk, Row::BatteryMode) && hidden(&desk, Row::BatterySleep));
        assert_eq!(desk.app.choices.mode, Mode::Balanced);
        assert_eq!(desk.app.book.form.shown(Spot::Own(Id::Row(Row::Mode))), 1.0);
        desk.app.choices.battery_mode = Mode::Saver;
        click(&mut desk, Id::Reset(POWER));
        assert_eq!(desk.app.choices.sleep, None);
        assert_eq!(desk.app.choices.battery_mode, Mode::Saver);
        assert_eq!(desk.app.resets[POWER].value, 0.0);

        tell(&mut desk, &[]);
        assert!(hidden(&desk, Row::Mode) && !hidden(&desk, Row::ScreensOff));
        tell(&mut desk, &MODES);
        let mode = Spot::Own(Id::Row(Row::Mode));
        assert_eq!(desk.app.book.form.shown(mode), 1.0);
    }

    #[test]
    fn a_report_comes_into_view() {
        let mut desk = desk();
        open(&mut desk, ABOUT);
        let report = Report {
            count: 3,
            notes: vec!["A long note about the list. ".repeat(20); 9],
            ..Report::default()
        };
        desk.app.next_report = Some(Ok(report));
        desk.rest();
        let ([_, y, _, height], closed) = desk.app.report_card.unwrap();
        assert!(height > closed + 300.0);
        let offset = desk.app.book.offset();
        assert!(offset > 0.0 && (y - offset) < 100.0, "{y} {offset}");
        assert_eq!(desk.app.report_shown.value, 1.0);
    }

    #[test]
    fn a_failed_save_is_told_and_forgotten_after_a_good_one() {
        let mut desk = desk();
        desk.app.save = |_| Err(io::Error::other("the disk is full"));
        open(&mut desk, POWER);
        click(&mut desk, Id::Row(Row::LockWhenOff));
        let (words, shown) = desk.app.book.notice();
        assert_eq!((words, shown), ("Not saved: the disk is full", 1.0));
        desk.app.save = |_| Ok(());
        click(&mut desk, Id::Row(Row::LockWhenOff));
        assert_eq!(desk.app.book.notice().1, 0.0);
    }

    fn keys_desk() -> Desk<Symmetry> {
        let mut desk = desk();
        desk.app.keys.shortcuts = Shortcuts::default();
        desk.app.keys.notice = None;
        desk.app.keys.save = |_| Ok(());
        desk.app.keys.listen = || Ok(None);
        open(&mut desk, KEYS);
        desk
    }

    fn write(desk: &mut Desk<Symmetry>, words: &str) {
        for letter in words.chars() {
            desk.keys(&[match letter {
                ' ' => Key::Space,
                letter => Key::Letter(letter),
            }]);
        }
    }

    fn learn(desk: &mut Desk<Symmetry>, words: &str) {
        desk.app.told(&News::Learned(words.into()));
        desk.rest();
    }

    fn words(desk: &Desk<Symmetry>, slot: Slot) -> Vec<String> {
        let chords = desk.app.keys.shortcuts.chords(slot).iter();
        chords.map(Chord::words).collect()
    }

    fn there(desk: &Desk<Symmetry>, part: Part) -> bool {
        desk.app
            .book
            .form
            .frame(Spot::Own(Id::Keys(part)))
            .is_some()
    }

    #[test]
    fn a_shortcut_is_changed_with_a_click_and_the_new_keys() {
        let mut desk = keys_desk();
        let close = Slot::Action(Action::Close);
        click(&mut desk, Id::Keys(Part::Chord(close, 1)));
        assert!(desk.app.keys.is_learning());
        learn(&mut desk, "T");
        assert!(desk.app.keys.is_learning());
        learn(&mut desk, "Super+W");
        assert!(!desk.app.keys.is_learning());
        assert_eq!(words(&desk, close), ["Super+Q", "Super+W"]);
        click(&mut desk, Id::Keys(Part::Chord(close, 0)));
        learn(&mut desk, "Esc");
        assert_eq!(words(&desk, close), ["Super+Q", "Super+W"]);
        click(&mut desk, Id::Keys(Part::Chord(close, 0)));
        learn(&mut desk, "Backspace");
        assert_eq!(words(&desk, close), ["Super+W"]);
        click(&mut desk, Id::Keys(Part::Undo(Action::Close)));
        assert_eq!(words(&desk, close), ["Super+Q", "Alt+F4"]);
    }

    #[test]
    fn taken_keys_move_only_after_a_yes() {
        let mut desk = keys_desk();
        let (film, browser) = (Slot::Action(Action::Film), Slot::Action(Action::Browser));
        click(&mut desk, Id::Keys(Part::Row(film)));
        learn(&mut desk, "Super+B");
        assert_eq!(words(&desk, browser), ["Super+B"]);
        desk.keys(&[Key::Close]);
        assert_eq!(words(&desk, film), ["Super+Ctrl+R"]);
        click(&mut desk, Id::Keys(Part::Row(film)));
        learn(&mut desk, "Super+B");
        desk.keys(&[Key::Right, Key::Press]);
        assert_eq!(words(&desk, film), ["Super+B"]);
        assert!(words(&desk, browser).is_empty());
        assert!(desk.app.can_reset(KEYS));
        desk.app.reset(KEYS);
        desk.rest();
        assert_eq!(desk.app.keys.shortcuts, Shortcuts::default());
    }

    #[test]
    fn typing_finds_a_shortcut_by_name_and_by_keys() {
        let mut desk = keys_desk();
        let (film, close) = (Slot::Action(Action::Film), Slot::Action(Action::Close));
        write(&mut desk, "record");
        assert!(there(&desk, Part::Row(film)));
        assert!(!there(&desk, Part::Row(close)));
        desk.keys(&[Key::Close]);
        write(&mut desk, "alt+f4");
        assert!(there(&desk, Part::Row(close)));
        assert!(!there(&desk, Part::Row(film)));
        desk.keys(&[Key::Close]);
        write(&mut desk, "nothing like this");
        assert!(!there(&desk, Part::Row(close)));
        desk.keys(&[Key::Close]);
        assert!(there(&desk, Part::Row(film)));
        assert!(!desk.app.keys.hides_something());
        assert_eq!(desk.app.book.page, KEYS);
    }

    #[test]
    fn own_shortcuts_come_and_go() {
        let mut desk = keys_desk();
        for (index, command) in ["first thing", "second"].into_iter().enumerate() {
            click(&mut desk, Id::Keys(Part::Add));
            write(&mut desk, command);
            assert!(!desk.app.keys.hides_something());
            let last = desk.app.keys.offers_count() - 1;
            click(&mut desk, Id::Keys(Part::Offer(last)));
            assert!(!desk.app.keys.hides_something());
            learn(&mut desk, &format!("Super+F{}", index + 1));
            let own = &desk.app.keys.shortcuts.own()[index];
            assert_eq!(own.start, Start::Command(command.into()));
            assert_eq!(
                words(&desk, Slot::Own(index)),
                [format!("Super+F{}", index + 1)]
            );
        }
        click(&mut desk, Id::Keys(Part::Drop(0)));
        assert!(!desk.app.keys.hides_something());
        assert_eq!(desk.app.keys.shortcuts.own().len(), 1);
        assert_eq!(words(&desk, Slot::Own(0)), ["Super+F2"]);
        click(&mut desk, Id::Keys(Part::Add));
        desk.keys(&[Key::Close]);
        assert!(there(&desk, Part::Add));
    }

    #[test]
    fn listening_ends_when_the_window_is_left() {
        let mut desk = keys_desk();
        let film = Slot::Action(Action::Film);
        click(&mut desk, Id::Keys(Part::Row(film)));
        desk.app.activate(false);
        desk.rest();
        assert!(!desk.app.keys.is_learning());
        learn(&mut desk, "Super+W");
        assert_eq!(words(&desk, film), ["Super+Ctrl+R"]);
        desk.app.keys.listen = || Err(io::ErrorKind::NotFound.into());
        click(&mut desk, Id::Keys(Part::Row(film)));
        assert!(!desk.app.keys.is_learning());
    }
}
