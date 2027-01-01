mod fonts;
mod glaze;
mod grid;
mod walls;

use std::{io, ops::RangeInclusive, path::PathBuf};

use cosmic_text::Weight;

use crate::{
    app::{App, Key, Point, Screen, Turn, Waker},
    book::{Book, Draft, LINE, Layer, Names, PAD, Paint, Sketch, Spot, Tone},
    canvas::{STAR_TURN, star},
    config::{
        CORNERS, LOCK_WALLPAPER_FILE, LOOKS_FOLDER, OPACITIES, PACES, Rgba, SETTINGS_FILE,
        STYLE_FILE, THEME_FILE, WALLPAPER_FILE,
    },
    desktop::Desktop,
    form::{Kind, Place},
    lists,
    material::Finish,
    pictures::Pictures,
    remote::News,
    settings,
    sheet::{Frame, Sheet},
    shelf::Shelf,
    spring::Spring,
    style::{SIDES, Style},
    text::{Align, Text},
    theme::{Choices, DEFAULT, READY, Rgb, Theme, code, color, contrast, readable, shade, theme},
    tint::Tint,
    wallpaper,
    widgets::{Icon, color_slider, outline, style},
};
use fonts::Fonts;
use glaze::{PARTS, Part};
use grid::Grid;
use walls::Walls;

const PAGES: Names = &[
    ("Themes", Icon::Tiles),
    ("Colors", Icon::Drop),
    ("Wallpaper", Icon::Picture),
    ("Shape", Icon::Corner),
    ("Material", Icon::Glass),
    ("Font", Icon::Page),
];
const THEMES: usize = 0;
const COLORS: usize = 1;
const WALLS: usize = 2;
const SHAPE: usize = 3;
const MATERIAL: usize = 4;
const FONTS: usize = 5;

const DOORS: [(&str, usize); 2] = [("wallpaper", WALLS), ("material", MATERIAL)];

const ROLES: [&str; 3] = ["Accent", "Background", "Text"];
const COMFORT: f32 = 4.5;
const CLEAR: f32 = 7.0;
const MEMORY: usize = 100;
const PACE_STEP: u8 = 10;
const WRITE_SECONDS: f32 = 0.06;

const TILE_LEAST: f32 = 150.0;
const TILE_GAP: f32 = 16.0;
const TILE_NAME: f32 = 26.0;
const TILE_RADIUS: f32 = 10.0;
const SWATCH: f32 = 52.0;
const FIELD: (f32, f32) = (112.0, 34.0);
const PREVIEW: f32 = 232.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Id {
    Ready(usize),
    Look(u32),
    Keep,
    Remove,
    Undo(usize),
    Role,
    Code,
    Hue,
    Strength,
    Light,
    Fix,
    Opacity,
    Corners,
    Side,
    Pace,
    Place,
    Sway,
    Wall(usize),
    LetGo(usize),
    Choose,
    Font(usize),
    Glaze(Part),
}

enum Step {
    Look(Choices),
    Style(Style),
    Finish(Finish),
    Wall(usize, Option<PathBuf>),
}

struct Look {
    key: u32,
    name: String,
    choices: Choices,
    shown: Spring,
    slot: (f32, f32),
    away: [Spring; 2],
    gone: bool,
}

pub struct Palette {
    book: Book<Id>,
    file: PathBuf,
    shelf: Shelf,
    choices: Choices,
    tints: [Tint; 3],
    role: usize,
    typed: Option<String>,
    past: Vec<Step>,
    style_file: PathBuf,
    style: Style,
    restyled: bool,
    finish_file: PathBuf,
    finish: Finish,
    reglazed: bool,
    walls: Walls,
    fonts: Fonts,
    wake: Waker,
    gesture: Option<Id>,
    unsaved: bool,
    wait: f32,
    looks: Vec<Look>,
    born: u32,
    corner: (f32, f32),
    tile: (f32, f32),
    shuffle: bool,
    growth: Spring,
    grown: f32,
    undo: Spring,
    keep: Spring,
    remove: Spring,
    fix: Spring,
    caret: Spring,
}

fn page_named(name: &str) -> Option<usize> {
    let mut doors = DOORS.iter();
    doors.find(|(door, _)| *door == name).map(|(_, page)| *page)
}

pub fn door(name: &str) -> Option<&'static str> {
    let mut doors = DOORS.iter();
    doors.find(|(door, _)| *door == name).map(|(door, _)| *door)
}

fn percent(share: f32) -> String {
    format!("{}%", (share * 100.0).round())
}

fn share(value: u8, limits: &RangeInclusive<u8>) -> f32 {
    f32::from(value - limits.start()) / f32::from(limits.end() - limits.start())
}

fn pick(share: f32, limits: &RangeInclusive<u8>) -> u8 {
    let length = f32::from(limits.end() - limits.start());
    limits.start() + (share.clamp(0.0, 1.0) * length).round() as u8
}

fn step(limits: &RangeInclusive<u8>) -> Kind {
    Kind::Slider {
        step: 1.0 / f32::from(limits.end() - limits.start()),
    }
}

fn solid([r, g, b]: Rgb) -> Rgba {
    [r, g, b, 255]
}

impl Look {
    fn new(key: u32, name: String, choices: Choices) -> Self {
        Self {
            key,
            name,
            choices,
            shown: Spring::default(),
            slot: (0.0, 0.0),
            away: Default::default(),
            gone: false,
        }
    }

    fn stand_at(&mut self, slot: (f32, f32), gliding: bool) {
        let before = std::mem::replace(&mut self.slot, slot);
        let moves = [before.0 - slot.0, before.1 - slot.1];
        for (away, by) in self.away.iter_mut().zip(moves) {
            if gliding && self.shown.value > 0.0 {
                away.nudge(by);
            } else {
                away.jump(0.0);
            }
        }
    }

    fn settled(&self) -> bool {
        self.shown.settled() && self.away.iter().all(Spring::settled)
    }
}

impl Palette {
    pub fn new(wake: Waker, page: Option<&str>) -> Self {
        let locate = |name| lists::locate(name).unwrap_or_default();
        let shelf = Shelf::new(locate(LOOKS_FOLDER));
        let pictures = Pictures::new(wake.clone());
        let walls = Walls::new(pictures, [WALLPAPER_FILE, LOCK_WALLPAPER_FILE].map(locate));
        let files = [THEME_FILE, STYLE_FILE, SETTINGS_FILE].map(locate);
        let mut palette = Self::open(files, shelf, walls, wake);
        if let Some(page) = page.and_then(page_named) {
            palette.book.start_at(page);
            palette.visit(page);
        }
        palette
    }

    fn open(files: [PathBuf; 3], shelf: Shelf, walls: Walls, wake: Waker) -> Self {
        let [file, style_file, finish_file] = files;
        let looks: Vec<Look> = (1..)
            .zip(shelf.looks())
            .map(|(key, (name, choices))| {
                let mut look = Look::new(key, name, choices);
                look.shown.jump(1.0);
                look
            })
            .collect();
        Self {
            book: Book::new(PAGES),
            choices: Choices::read(&file).unwrap_or(DEFAULT),
            file,
            shelf,
            tints: Default::default(),
            role: 0,
            typed: None,
            past: Vec::new(),
            style: Style::read(&style_file),
            style_file,
            restyled: false,
            finish: settings::read(&finish_file).finish,
            finish_file,
            reglazed: false,
            walls,
            fonts: Fonts::new(),
            wake,
            gesture: None,
            unsaved: false,
            wait: 0.0,
            born: looks.len() as u32,
            looks,
            corner: (0.0, 0.0),
            tile: (0.0, 0.0),
            shuffle: false,
            growth: Spring::default(),
            grown: 0.0,
            undo: Spring::default(),
            keep: Spring::default(),
            remove: Spring::default(),
            fix: Spring::default(),
            caret: Spring::default(),
        }
    }

    fn current(&self) -> Option<usize> {
        let same = |look: &Look| !look.gone && look.choices == self.choices;
        self.looks.iter().position(same)
    }

    fn contrast(&self) -> f32 {
        contrast(self.choices.text, self.choices.base)
    }

    fn with_role(&self, color: Rgb) -> Choices {
        let mut colors = self.choices.colors();
        colors[self.role] = color;
        self.choices.painted(colors)
    }

    fn shown_tint(&self) -> Tint {
        let shown = |id| self.book.form.shown(Spot::Own(id)).clamp(0.0, 1.0);
        Tint {
            hue: shown(Id::Hue),
            strength: shown(Id::Strength),
            light: shown(Id::Light),
        }
    }

    fn values(&self) -> Vec<(Spot<Id>, f32)> {
        let tint = self.tints[self.role];
        let mut values = vec![
            (Id::Role, self.role as f32),
            (Id::Hue, tint.hue),
            (Id::Strength, tint.strength),
            (Id::Light, tint.light),
            (Id::Opacity, share(self.choices.opacity, &OPACITIES)),
            (Id::Corners, share(self.choices.corners, &CORNERS)),
        ];
        let paces = f32::from(PACES.end() - PACES.start());
        let pace = f32::from(self.style.pace - PACES.start()) / paces;
        let sways = f32::from(self.style.sway[self.walls.place]);
        values.extend([
            (Id::Side, self.style.side as f32),
            (Id::Pace, pace),
            (Id::Sway, sways),
        ]);
        values.extend(PARTS.map(|part| (Id::Glaze(part), part.read(&self.finish))));
        values.extend(self.walls.values());
        values.extend(self.font_values());
        let now = self.choices.colors();
        for (index, (_, ready)) in READY.iter().enumerate() {
            values.push((Id::Ready(index), f32::from(*ready == now)));
        }
        for look in &self.looks {
            let same = look.choices == self.choices;
            values.push((Id::Look(look.key), f32::from(same)));
        }
        let own = |(id, value)| (Spot::Own(id), value);
        values.into_iter().map(own).collect()
    }

    fn refresh(&mut self) {
        for (tint, color) in self.tints.iter_mut().zip(self.choices.colors()) {
            *tint = Tint::of(color, *tint);
        }
        let held = self.book.form.held();
        for (spot, value) in self.values() {
            if held != Some(spot) {
                self.book.form.set(spot, value);
            }
        }
        self.reopen();
    }

    fn reopen(&mut self) {
        let page = self.book.page;
        let undo = !self.past.is_empty();
        let kept = self.current().is_some();
        let faint = self.contrast() < COMFORT;
        let walls = &self.walls;
        self.book.open(|id| match id {
            Id::Ready(_) | Id::Look(_) => page == THEMES,
            Id::Keep => page == THEMES && !kept,
            Id::Remove => page == THEMES && kept,
            Id::Undo(other) => page == other && undo,
            Id::Fix => page == COLORS && faint,
            Id::Role | Id::Code | Id::Hue | Id::Strength | Id::Light => page == COLORS,
            Id::Opacity | Id::Corners | Id::Side | Id::Pace => page == SHAPE,
            Id::Place | Id::Sway | Id::Wall(_) | Id::Choose => page == WALLS,
            Id::LetGo(index) => page == WALLS && walls.lets_go(index),
            Id::Font(_) => page == FONTS,
            Id::Glaze(_) => page == MATERIAL,
        });
        self.undo.set_target(f32::from(undo));
        self.keep.set_target(f32::from(!kept));
        self.remove.set_target(f32::from(kept));
        self.fix.set_target(f32::from(faint));
        self.caret.set_target(f32::from(self.typed.is_some()));
    }

    fn turn_to(&mut self, page: usize) {
        if self.book.turn_to(page) {
            self.visit(page);
            self.typed = None;
            self.reopen();
        }
    }

    fn visit(&mut self, page: usize) {
        match page {
            WALLS => self.walls.look(),
            FONTS => self.fonts.look(&self.wake),
            _ => {}
        }
    }

    fn reglaze(&mut self, finish: Finish, by: Id) {
        if finish == self.finish {
            return;
        }
        if self.gesture != Some(by) {
            self.remember(Step::Finish(self.finish));
            self.gesture = Some(by);
        }
        self.wear_finish(finish);
    }

    fn wear_finish(&mut self, finish: Finish) {
        self.finish = finish;
        self.reglazed = true;
        if self.wait == 0.0 {
            self.write();
        }
        self.refresh();
    }

    fn is_unsaved(&self) -> bool {
        self.unsaved || self.restyled || self.reglazed
    }

    fn apply(&mut self, choices: Choices, by: Id) {
        if choices == self.choices {
            return;
        }
        if self.gesture != Some(by) {
            self.remember(Step::Look(self.choices));
            self.gesture = Some(by);
        }
        self.wear(choices);
    }

    fn restyle(&mut self, style: Style, by: Id) {
        if style == self.style {
            return;
        }
        if self.gesture != Some(by) {
            self.remember(Step::Style(self.style.clone()));
            self.gesture = Some(by);
        }
        self.wear_style(style);
    }

    fn wear_style(&mut self, style: Style) {
        self.style = style;
        self.restyled = true;
        if self.wait == 0.0 {
            self.write();
        }
        self.refresh();
    }

    fn remember(&mut self, step: Step) {
        if self.past.len() == MEMORY {
            self.past.remove(0);
        }
        self.past.push(step);
    }

    fn wear(&mut self, choices: Choices) {
        self.choices = choices;
        self.unsaved = true;
        if self.wait == 0.0 {
            self.write();
        }
        self.refresh();
    }

    fn go_back(&mut self) {
        let Some(before) = self.past.pop() else {
            return;
        };
        self.gesture = None;
        match before {
            Step::Look(choices) => self.wear(choices),
            Step::Style(style) => self.wear_style(style),
            Step::Finish(finish) => self.wear_finish(finish),
            Step::Wall(place, wall) => self.wear_wall(place, wall),
        }
    }

    fn write(&mut self) {
        self.wait = WRITE_SECONDS;
        if std::mem::take(&mut self.unsaved) {
            let saved = self.choices.save(&self.file);
            self.told("Not saved", saved);
        }
        if std::mem::take(&mut self.restyled) {
            let saved = self.style.save(&self.style_file);
            self.told("Not saved", saved);
        }
        if std::mem::take(&mut self.reglazed) {
            let mut choices = settings::read(&self.finish_file);
            choices.finish = self.finish;
            let saved = choices.save_to(&self.finish_file);
            self.told("Not saved", saved);
        }
    }

    fn told(&mut self, problem: &str, outcome: io::Result<()>) -> bool {
        match &outcome {
            Ok(()) => self.book.hush(),
            Err(error) => self.book.tell(format!("{problem}: {error}")),
        }
        outcome.is_ok()
    }

    fn keep_look(&mut self) {
        let kept = self.shelf.keep(self.choices);
        let name = kept.as_ref().ok().cloned();
        if self.told("Not kept", kept.map(|_| ())) {
            self.born += 1;
            let mut look = Look::new(self.born, name.unwrap_or_default(), self.choices);
            look.shown.set_target(1.0);
            self.looks.push(look);
            self.rearrange(Id::Keep, Id::Remove);
        }
    }

    fn remove_look(&mut self) {
        let Some(index) = self.current() else { return };
        let removed = match self.shelf.remove(&self.looks[index].name) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
        if self.told("Not removed", removed) {
            self.looks[index].gone = true;
            self.looks[index].shown.set_target(0.0);
            self.rearrange(Id::Remove, Id::Keep);
        }
    }

    fn rearrange(&mut self, from: Id, to: Id) {
        self.shuffle = true;
        self.book.spoil();
        self.book.form.pass_focus(Spot::Own(from), Spot::Own(to));
        self.reopen();
    }

    fn act(&mut self, did: Option<(Spot<Id>, f32)>) {
        let (id, value) = match did {
            Some((Spot::Own(id), value)) => (id, value),
            Some((Spot::Page(page), _)) => return self.turn_to(page),
            None => return,
        };
        self.typed = (id == Id::Code).then(String::new);
        let mut choices = self.choices;
        match id {
            Id::Keep | Id::Remove if !self.keep.settled() => return,
            Id::Keep => return self.keep_look(),
            Id::Remove => return self.remove_look(),
            Id::Undo(_) => return self.go_back(),
            Id::Code => return self.reopen(),
            Id::Role => {
                self.role = value as usize;
                return self.refresh();
            }
            Id::Ready(index) => choices = choices.painted(READY[index].1),
            Id::Look(key) => {
                if let Some(look) = self.looks.iter().find(|look| look.key == key) {
                    choices = look.choices;
                }
            }
            Id::Hue | Id::Strength | Id::Light => {
                let tint = &mut self.tints[self.role];
                match id {
                    Id::Hue => tint.hue = value,
                    Id::Strength => tint.strength = value,
                    _ => tint.light = value,
                }
                let color = tint.color();
                choices = self.with_role(color);
            }
            Id::Fix => choices.text = readable(choices.text, choices.base, CLEAR),
            Id::Opacity => choices.opacity = pick(value, &OPACITIES),
            Id::Corners => choices.corners = pick(value, &CORNERS),
            Id::Place => {
                self.walls.turn_to(value as usize);
                return self.refresh();
            }
            Id::Wall(index) => return self.choose_wall(index),
            Id::LetGo(index) => return self.let_go_of_wall(index),
            Id::Choose => return self.pick_wall(),
            Id::Glaze(part) => {
                let mut finish = self.finish;
                part.write(&mut finish, value);
                return self.reglaze(finish, id);
            }
            Id::Side | Id::Pace | Id::Font(_) | Id::Sway => {
                let mut style = self.style.clone();
                match id {
                    Id::Side => style.side = value as usize,
                    Id::Sway => style.sway[self.walls.place] = value > 0.5,
                    Id::Pace => {
                        style.pace = (pick(value, &PACES) + PACE_STEP / 2) / PACE_STEP * PACE_STEP
                    }
                    Id::Font(index) => style.font.clone_from(&self.fonts.list[index].family),
                    _ => {}
                }
                return self.restyle(style, id);
            }
        }
        self.apply(choices, id);
    }

    fn type_letter(&mut self, letter: char) {
        if letter == '#' {
            self.typed = Some(String::new());
        } else if letter.is_ascii_hexdigit() {
            let typed = self.typed.get_or_insert_default();
            typed.push(letter.to_ascii_lowercase());
        } else {
            return;
        }
        self.book.form.focus_on(Spot::Own(Id::Code));
        self.book.show_focus();
        let typed = self.typed.as_deref().unwrap_or_default();
        if let Some(color) = color(&format!("#{typed}")) {
            self.typed = None;
            self.gesture = None;
            self.apply(self.with_role(color), Id::Code);
        }
        self.reopen();
    }

    fn draft(&mut self, page: usize, text: &mut Text) -> Draft<Id> {
        let mut sketch = self.book.sketch(text);
        sketch.header(PAGES[page].0);
        match page {
            THEMES => self.sketch_themes(&mut sketch),
            COLORS => sketch_colors(&mut sketch),
            WALLS => self.walls.sketch(&mut sketch),
            FONTS => self.fonts.sketch(&mut sketch),
            MATERIAL => glaze::sketch(&mut sketch),
            _ => sketch_shape(&mut sketch),
        }
        sketch.corner_button(Id::Undo(page), "Undo");
        sketch.done()
    }

    fn sketch_themes(&mut self, sketch: &mut Sketch<Id>) {
        let grid = Grid::new(sketch.inside());
        self.tile = grid.tile;
        sketch.heading("Ready-made");
        sketch.card(|sketch| {
            let corner = (sketch.left + PAD, sketch.y + PAD);
            for index in 0..READY.len() {
                let place = grid.place(corner, grid.slot(index));
                sketch.control(Id::Ready(index), Kind::Drawn, place);
            }
            sketch.y += grid.height(READY.len());
        });
        sketch.heading("Yours");
        sketch.card(|sketch| {
            self.corner = (sketch.left + PAD, sketch.y + PAD);
            let staying = self.looks.iter_mut().filter(|look| !look.gone);
            let mut count = 0;
            for look in staying {
                look.stand_at(grid.slot(count), self.shuffle);
                let place = grid.place(self.corner, look.slot);
                sketch.control(Id::Look(look.key), Kind::Drawn, place);
                count += 1;
            }
            let height = grid.height(count);
            if self.shuffle {
                self.growth.set_target(height);
            } else {
                self.growth.jump(height);
            }
            sketch.y += self.growth.value;
            let words = "Keep the look you have now to come back to it, or remove the marked one.";
            let place = sketch.offer(words, Id::Keep, "Keep");
            sketch.control(Id::Remove, Kind::Button("Remove"), place);
        });
    }

    fn draw_looks(&self, sheet: &mut Sheet) {
        let before = sheet.opacity;
        for look in &self.looks {
            let spot = Spot::Own(Id::Look(look.key));
            let frame = [
                self.corner.0 + look.slot.0 + look.away[0].value,
                self.corner.1 + look.slot.1 + look.away[1].value,
                self.tile.0,
                self.tile.1,
            ];
            let form = &self.book.form;
            let (heat, mark) = (form.heat(spot), form.shown(spot));
            sheet.opacity = before * look.shown.value.clamp(0.0, 1.0);
            draw_tile(sheet, frame, &look.name, look.choices, (heat, mark));
        }
        sheet.opacity = before;
    }

    fn draw_code(&self, sheet: &mut Sheet, frame: Frame, heat: f32) {
        let theme = theme();
        let [x, y, width, height] = frame;
        let middle = y + height / 2.0;
        let swatch = [x - 14.0 - SWATCH, middle - SWATCH / 2.0, SWATCH, SWATCH];
        let color = solid(self.shown_tint().color());
        sheet.panel(swatch, 12.0, color, 1.0);
        sheet.path(outline(swatch, 12.0), Some(1.0), theme.text, 0.25);
        sheet.panel([x, y, width, height], 10.0, theme.text, 0.08 + 0.05 * heat);
        let words = match &self.typed {
            Some(typed) => format!("#{typed}"),
            None => code(self.choices.colors()[self.role]),
        };
        let look = style(14.0, Weight::SEMIBOLD, theme.text, Align::Start);
        let end = x + 16.0 + sheet.width(&words, look);
        sheet.text(&words, (x + 14.0, middle), look, 1.0);
        let shown = self.caret.value.clamp(0.0, 1.0);
        sheet.panel([end, middle - 8.0, 2.0, 16.0], 1.0, theme.accent, shown);
    }

    fn draw_track(&self, sheet: &mut Sheet, id: Id, frame: Frame, heat: f32, ground: Rgba) {
        let tint = self.shown_tint();
        let ends = |change: fn(Tint, f32) -> Tint| {
            [0.0, 1.0]
                .map(|end| solid(change(tint, end).color()))
                .into()
        };
        let pure = |hue| solid(tint_of(hue).color());
        let stops: Vec<Rgba> = match id {
            Id::Hue => (0..=6_u8).map(|hue| pure(f32::from(hue) / 6.0)).collect(),
            Id::Strength => ends(|tint, strength| Tint { strength, ..tint }),
            _ => ends(|tint, light| Tint { light, ..tint }),
        };
        let color = match id {
            Id::Hue => pure(tint.hue),
            _ => solid(tint.color()),
        };
        let at = match id {
            Id::Hue => tint.hue,
            Id::Strength => tint.strength,
            _ => tint.light,
        };
        color_slider(sheet, frame, at, heat, (ground, color), &stops);
    }

    fn draw_preview(&self, sheet: &mut Sheet, [x, y, width, _]: Frame) {
        let shown = |id| self.book.form.shown(Spot::Own(id)).clamp(0.0, 1.0);
        let between = |limits: &RangeInclusive<u8>, share: f32| {
            let (least, most) = (f32::from(*limits.start()), f32::from(*limits.end()));
            least + (most - least) * share
        };
        let mut look = theme();
        look.corners = between(&CORNERS, shown(Id::Corners));
        look.panel[3] = (between(&OPACITIES, shown(Id::Opacity)) * 2.55).round() as u8;
        let frame = [x + PAD, y + PAD, width - PAD * 2.0, PREVIEW - PAD * 2.0];
        Desktop::open(frame, &look).draw(sheet);
    }
}

fn tint_of(hue: f32) -> Tint {
    Tint {
        hue,
        strength: 1.0,
        light: 1.0,
    }
}

fn sketch_colors(sketch: &mut Sketch<Id>) {
    sketch.card(|sketch| {
        let (left, inside) = (sketch.left + PAD, sketch.inside());
        sketch.y += PAD;
        let role = [left, sketch.y, inside, FIELD.1];
        let place = Place::new(role, FIELD.1 / 2.0);
        sketch.control(Id::Role, Kind::Choice(&ROLES), place);
        sketch.y += FIELD.1 + PAD;
        let middle = sketch.y + SWATCH / 2.0;
        let start = left + SWATCH + 14.0;
        let field = [start, middle - FIELD.1 / 2.0, FIELD.0, FIELD.1];
        sketch.control(Id::Code, Kind::Drawn, Place::new(field, 10.0));
        let start = start + FIELD.0 + 16.0;
        let look = (Tone::Hint, Align::Start);
        let words = "Move the sliders, or type a code such as #d6a0eb.";
        let room = left + inside - start;
        let lines = sketch.text.wrap(words, look.0.style(look.1), room, 3);
        let first = middle - (lines.len() as f32 - 1.0) * LINE / 2.0;
        for (index, words) in lines.into_iter().enumerate() {
            let at = (start, first + index as f32 * LINE);
            sketch.line(words, at, look, f32::INFINITY, Layer::Always);
        }
        sketch.y += SWATCH + PAD;
        for (id, label) in [
            (Id::Hue, "Hue"),
            (Id::Strength, "Strength"),
            (Id::Light, "Light"),
        ] {
            sketch.rule();
            sketch.setting(id, Kind::Slider { step: 0.01 }, label, "");
        }
    });
    sketch.heading("Readability");
    sketch.card(|sketch| {
        let (left, right) = (sketch.left + PAD, sketch.left + PAD + sketch.inside());
        let middle = sketch.y + 15.0 + LINE / 2.0;
        let look = (Tone::Label, Align::Start);
        let room = sketch.inside() * 0.7;
        let words = "Text on the background";
        sketch.line(words, (left, middle), look, room, Layer::Always);
        sketch.value(Id::Fix, (right, middle));
        sketch.y += 15.0 + LINE - 8.0;
        let words = "Small letters are comfortable to read from 4.5 up.";
        sketch.offer(words, Id::Fix, "Fix");
    });
}

fn sketch_shape(sketch: &mut Sketch<Id>) {
    sketch.card(|sketch| {
        sketch.y += PREVIEW;
        sketch.rule();
        let hint = "How solid Horizon and Orbit are.";
        sketch.setting(Id::Opacity, step(&OPACITIES), "Panels", hint);
        sketch.rule();
        sketch.setting(Id::Corners, step(&CORNERS), "Window corners", "");
    });
    sketch.heading("Notch and motion");
    sketch.card(|sketch| {
        let hint = "It returns to the middle while a window fills the screen.";
        sketch.setting(Id::Side, Kind::Choice(&SIDES), "Notch", hint);
        sketch.rule();
        let steps = f32::from((PACES.end() - PACES.start()) / PACE_STEP);
        let kind = Kind::Slider { step: 1.0 / steps };
        let hint = "How fast everything of Euphony moves.";
        sketch.setting(Id::Pace, kind, "Animation speed", hint);
    });
}

fn draw_tile(
    sheet: &mut Sheet,
    [x, y, width, height]: Frame,
    name: &str,
    choices: Choices,
    (heat, mark): (f32, f32),
) {
    let grown = 2.0 * heat;
    let frame = [
        x - grown,
        y - grown,
        width + grown * 2.0,
        height + grown * 2.0,
    ];
    let look: Theme = choices.theme();
    Desktop::small(frame, TILE_RADIUS, &look).draw(sheet);
    draw_ring(
        sheet,
        [x, y, width, height],
        name,
        look.backdrop,
        (heat, mark),
    );
}

fn draw_ring(
    sheet: &mut Sheet,
    [x, y, width, height]: Frame,
    name: &str,
    ground: Rgba,
    (heat, mark): (f32, f32),
) {
    let theme = theme();
    let mark = mark.clamp(0.0, 1.0);
    let grown = 2.0 * heat;
    let frame = [
        x - grown,
        y - grown,
        width + grown * 2.0,
        height + grown * 2.0,
    ];
    let ring = shade(shade(ground, theme.text, 0.2), theme.accent, mark);
    sheet.path(
        outline(frame, TILE_RADIUS),
        Some(1.0 + 1.5 * mark),
        ring,
        1.0,
    );
    let middle = y + height + TILE_NAME / 2.0 + 2.0;
    let shape = star((x + 7.0, middle), 5.0 * mark.max(0.1), mark * STAR_TURN);
    sheet.path(shape, None, theme.accent, mark);
    let color = shade(theme.muted, theme.text, mark.max(heat));
    let look = style(13.0, Weight::MEDIUM, color, Align::Start);
    let start = x + 2.0 + 15.0 * mark;
    sheet.text_within(name, (start, middle), look, width - 18.0, 1.0);
}

impl Paint for Palette {
    type Id = Id;

    fn words(&self, id: Id) -> String {
        let tint = self.tints[self.role];
        match id {
            Id::Hue => format!("{}°", (tint.hue * 360.0).round() % 360.0),
            Id::Strength => percent(tint.strength),
            Id::Light => percent(tint.light),
            Id::Opacity => format!("{}%", self.choices.opacity),
            Id::Corners => format!("{} px", self.choices.corners),
            Id::Pace => format!("{}%", self.style.pace),
            Id::Fix => format!("{:.1} : 1", self.contrast()),
            Id::Glaze(part) => part.words(&self.finish),
            _ => String::new(),
        }
    }

    fn shown(&self, id: Id) -> f32 {
        match id {
            Id::Undo(_) => self.undo.value,
            Id::Keep => self.keep.value,
            Id::Remove => self.remove.value,
            Id::Fix => self.fix.value,
            _ => 1.0,
        }
    }

    fn on_card(&self, sheet: &mut Sheet, page: usize, frame: Frame) {
        if page == SHAPE && frame[3] > PREVIEW {
            self.draw_preview(sheet, frame);
        }
    }

    fn control(&self, sheet: &mut Sheet, id: Id, ground: Rgba) -> bool {
        let (form, spot) = (&self.book.form, Spot::Own(id));
        let Some(frame) = form.frame(spot) else {
            return true;
        };
        let heat = form.heat(spot);
        match id {
            Id::Ready(index) => {
                let (name, ready) = READY[index];
                let look = self.choices.painted(ready);
                draw_tile(sheet, frame, name, look, (heat, form.shown(spot)));
            }
            Id::Code => self.draw_code(sheet, frame, heat),
            Id::Hue | Id::Strength | Id::Light => {
                self.draw_track(sheet, id, frame, heat, ground);
            }
            Id::Wall(index) => {
                let look = (heat, form.shown(spot));
                self.walls.draw(sheet, index, frame, look, theme().card);
            }
            Id::LetGo(index) => {
                let near = heat.max(form.heat(Spot::Own(Id::Wall(index))));
                self.walls
                    .draw_cross(sheet, frame, (near * form.ready(spot), heat));
            }
            Id::Font(index) => self
                .fonts
                .draw(sheet, index, frame, (heat, form.shown(spot))),
            Id::Look(_) => {}
            _ => return false,
        }
        true
    }

    fn on_page(&self, sheet: &mut Sheet, page: usize, _: Rgba, _: Rgba) {
        if page == THEMES {
            self.draw_looks(sheet);
        }
    }
}

impl App for Palette {
    fn arrange(&mut self, text: &mut Text) {
        if !self.book.take_stale() {
            return;
        }
        let drafts = (0..PAGES.len()).map(|page| self.draft(page, text));
        let drafts = drafts.collect();
        if self.book.lay(drafts) {
            for (tint, color) in self.tints.iter_mut().zip(self.choices.colors()) {
                *tint = Tint::of(color, *tint);
            }
            for (spot, value) in self.values() {
                self.book.form.start(spot, value);
            }
        }
        let before = std::mem::replace(&mut self.grown, self.growth.value);
        if self.shuffle
            && let Some(button) = self.book.form.frame(Spot::Own(Id::Keep))
        {
            let grown = self.growth.value - before;
            self.book.follow(THEMES, button, grown);
        }
        self.refresh();
    }

    fn draw(&self, sheet: &mut Sheet) {
        self.book.draw(sheet, self);
    }

    fn step(&mut self, elapsed: f32) {
        self.book.step(elapsed);
        self.wait = (self.wait - elapsed).max(0.0);
        let growing = [self.walls.step(elapsed), self.fonts.step(elapsed)];
        if growing.contains(&true) {
            self.book.spoil();
        }
        if self.is_unsaved() && self.wait == 0.0 {
            self.write();
        }
        for shown in [
            &mut self.undo,
            &mut self.keep,
            &mut self.remove,
            &mut self.fix,
            &mut self.caret,
        ] {
            shown.step(elapsed);
        }
        for look in &mut self.looks {
            look.shown.step(elapsed);
            for away in &mut look.away {
                away.step_pixels(elapsed);
            }
        }
        self.looks
            .retain(|look| !look.gone || !look.shown.settled());
        if !self.growth.settled() {
            self.growth.step_pixels(elapsed);
            self.book.spoil();
        } else if self.looks.iter().all(Look::settled) {
            self.shuffle = false;
        }
    }

    fn settled(&self) -> bool {
        self.book.settled()
            && !self.is_unsaved()
            && self.walls.settled()
            && self.fonts.settled()
            && !self.shuffle
            && self.growth.settled()
            && self.undo.settled()
            && self.keep.settled()
            && self.remove.settled()
            && self.fix.settled()
            && self.caret.settled()
            && self.looks.iter().all(Look::settled)
    }

    fn closed(&self) -> bool {
        self.book.closed
    }

    fn resize(&mut self, size: (f32, f32)) {
        self.shuffle = false;
        self.book.resize(size);
    }

    fn activate(&mut self, active: bool) {
        self.book.activate(active);
        if active {
            self.check_wall();
        }
    }

    fn woken(&mut self) {
        self.hear_walls();
        self.hear_fonts();
    }

    fn screens_changed(&mut self, screens: &[Screen]) {
        self.walls.size = wallpaper::size_for(screens.iter().map(|screen| screen.area));
    }

    fn style_changed(&mut self) {
        self.book.spoil();
        if self.restyled || self.book.form.held().is_some() {
            return;
        }
        let style = Style::read(&self.style_file);
        if style != self.style {
            self.remember(Step::Style(self.style.clone()));
            self.gesture = None;
            self.style = style;
            self.refresh();
        }
    }

    fn settings_changed(&mut self) {
        if self.reglazed || self.book.form.held().is_some() {
            return;
        }
        let finish = settings::read(&self.finish_file).finish;
        if finish != self.finish {
            self.remember(Step::Finish(self.finish));
            self.gesture = None;
            self.finish = finish;
            self.refresh();
        }
    }

    fn told(&mut self, news: &News) {
        if let News::Turn(page) = news
            && let Some(page) = page_named(page)
        {
            self.turn_to(page);
        }
    }

    fn point(&mut self, at: Option<Point>) {
        match (self.book.form.held(), at) {
            (Some(_), Some(at)) => {
                if let Some(did) = self.book.form.drag(at) {
                    self.act(Some(did));
                }
            }
            (Some(_), None) => {}
            (None, at) => self.book.form.point(at),
        }
    }

    fn press(&mut self, at: Point) {
        self.gesture = None;
        self.typed = None;
        let did = self.book.form.press(at);
        self.act(did);
        self.reopen();
    }

    fn release(&mut self) {
        self.book.form.release();
        if self.is_unsaved() {
            self.write();
        }
        self.refresh();
    }

    fn scroll(&mut self, turn: Turn) {
        self.book.scroll(turn);
    }

    fn key(&mut self, key: Key) {
        let on_tile = matches!(
            self.book.form.focus(),
            Some(Spot::Own(
                Id::Ready(_) | Id::Look(_) | Id::Wall(_) | Id::Font(_)
            ))
        );
        match key {
            Key::Letter(letter) if self.book.page == COLORS => return self.type_letter(letter),
            Key::Erase => {
                if let Some(typed) = &mut self.typed {
                    typed.pop();
                }
                return;
            }
            Key::Close if self.typed.take().is_some() => return self.reopen(),
            Key::Up | Key::Down | Key::Left | Key::Right if on_tile => {
                if let Some(next) = self.book.form.toward(key) {
                    self.book.form.focus_on(next);
                    return self.book.show_focus();
                }
            }
            _ => {}
        }
        let did = self.book.key(key);
        self.act(did);
    }

    fn theme_changed(&mut self) {
        if self.unsaved || self.book.form.held().is_some() {
            return;
        }
        let choices = Choices::read(&self.file).unwrap_or(DEFAULT);
        if choices != self.choices {
            self.remember(Step::Look(self.choices));
            self.gesture = None;
            self.choices = choices;
            self.refresh();
        }
    }
}

impl Drop for Palette {
    fn drop(&mut self) {
        if self.is_unsaved() {
            self.write();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::Path,
        sync::atomic::{AtomicU32, Ordering},
        time::{Duration, Instant},
    };

    use super::*;
    use crate::{
        desk::Desk,
        image::Image,
        material::{Material, Place},
        pictures, pngs,
        text::Text,
    };

    struct Room(PathBuf);

    impl Drop for Room {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl Room {
        fn new() -> Self {
            static NUMBER: AtomicU32 = AtomicU32::new(0);
            let number = NUMBER.fetch_add(1, Ordering::Relaxed);
            let name = format!("euphony-canvas-{}-{number}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }

        fn file(&self) -> PathBuf {
            self.0.join("theme")
        }

        fn desk(&self) -> Desk<Palette> {
            let shelf = Shelf::new(self.0.join("themes"));
            let wake: Waker = std::sync::Arc::new(|| {});
            let walls = Walls::new(
                Pictures::new(wake.clone()),
                ["wallpaper", "wallpaper-lock"].map(|name| self.0.join(name)),
            );
            let files = [self.file(), self.0.join("style"), self.0.join("settings")];
            Desk::new(Palette::open(files, shelf, walls, wake))
        }

        fn saved(&self) -> Option<Choices> {
            Choices::read(&self.file())
        }
    }

    fn click(desk: &mut Desk<Palette>, id: Id) {
        let frame = desk.app.book.form.frame(Spot::Own(id)).unwrap();
        desk.app.book.reveal(desk.app.book.page, frame);
        desk.rest();
        let [x, y, width, height] = frame;
        let up = desk.app.book.offset();
        desk.click((x + width / 2.0, y + height / 2.0 - up));
    }

    fn open(desk: &mut Desk<Palette>, page: usize) {
        let [x, y, ..] = desk.app.book.form.frame(Spot::Page(page)).unwrap();
        desk.click((x + 20.0, y + 10.0));
        assert_eq!(desk.app.book.page, page);
    }

    fn drag(desk: &mut Desk<Palette>, id: Id, file: &Path) -> usize {
        let frame = desk.app.book.form.frame(Spot::Own(id)).unwrap();
        let [x, y, width, height] = frame;
        let at = |share: f32| (x + width * share, y + height / 2.0);
        desk.app.press(at(0.1));
        let mut written = Vec::new();
        for step in 0..72 {
            desk.app.point(Some(at(0.1 + step as f32 * 0.01)));
            desk.frame();
            written.push(fs::read_to_string(file).unwrap());
        }
        desk.app.release();
        desk.rest();
        written.dedup();
        written.len()
    }

    #[test]
    fn a_ready_made_theme_changes_the_colors_and_nothing_else() {
        let room = Room::new();
        let shaped = Choices {
            opacity: 55,
            corners: 3,
            ..DEFAULT
        };
        shaped.save(&room.file()).unwrap();
        let mut desk = room.desk();
        assert_eq!(desk.app.undo.value, 0.0);
        click(&mut desk, Id::Ready(3));
        assert_eq!(room.saved(), Some(shaped.painted(READY[3].1)));
        assert_eq!(desk.app.book.form.shown(Spot::Own(Id::Ready(3))), 1.0);
        assert_eq!(desk.app.book.form.shown(Spot::Own(Id::Ready(0))), 0.0);
        click(&mut desk, Id::Ready(3));
        click(&mut desk, Id::Ready(7));
        assert_eq!(desk.app.past.len(), 2);
        click(&mut desk, Id::Undo(THEMES));
        assert_eq!(room.saved(), Some(shaped.painted(READY[3].1)));
        click(&mut desk, Id::Undo(THEMES));
        assert_eq!(room.saved(), Some(shaped));
        assert_eq!(desk.app.undo.value, 0.0);
    }

    fn paint(file: &Path, color: [u8; 4]) {
        let image = Image {
            pixels: vec![color; 64 * 40],
            width: 64,
            height: 40,
        };
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        pngs::write(fs::File::create(file).unwrap(), &image, &[]).unwrap();
    }

    fn until(desk: &mut Desk<Palette>, reached: impl Fn(&Palette) -> bool) {
        let begun = Instant::now();
        while !reached(&desk.app) {
            assert!(begun.elapsed().as_secs() < 8, "never happened");
            std::thread::sleep(Duration::from_millis(2));
            desk.app.woken();
            desk.frame();
        }
        desk.rest();
    }

    #[test]
    fn a_wallpaper_is_chosen_changed_and_taken_back() {
        let room = Room::new();
        let picture = |name: &str| room.0.join("pictures").join(name);
        paint(&picture("one.png"), [200, 40, 40, 255]);
        paint(&picture("two.png"), [40, 40, 200, 255]);
        let mut desk = room.desk();
        desk.app.walls.size = (64, 40);
        open(&mut desk, WALLS);
        let has = |app: &Palette, index| app.book.form.frame(Spot::Own(Id::Wall(index))).is_some();
        let marks = |app: &Palette, index| app.book.form.shown(Spot::Own(Id::Wall(index)));
        until(&mut desk, |app| has(app, 0));
        assert!(!has(&desk.app, 1));
        desk.app.keep_wall(picture("two.png"));
        until(&mut desk, |app| {
            has(app, 1) && !app.walls.pictures.is_busy()
        });
        assert_eq!(marks(&desk.app, 1), 1.0);
        let hung = wallpaper::source_of(&desk.app.walls.files[0]);
        assert_eq!(hung, Some(picture("two.png")));
        click(&mut desk, Id::LetGo(1));
        assert!(has(&desk.app, 1));
        click(&mut desk, Id::Undo(WALLS));
        until(&mut desk, |app| !app.walls.pictures.is_busy());
        click(&mut desk, Id::LetGo(1));
        until(&mut desk, |app| !has(app, 1));
        pictures::keep(&desk.app.walls.files[0], &picture("two.png")).unwrap();
        pictures::keep(&desk.app.walls.files[0], &picture("one.png")).unwrap();
        desk.app.activate(true);
        until(&mut desk, |app| has(app, 2));
        assert_eq!(desk.app.book.form.shown(Spot::Own(Id::Wall(0))), 1.0);
        let worn = |app: &Palette| wallpaper::source_of(&app.walls.files[0]);
        click(&mut desk, Id::Wall(1));
        assert_eq!(desk.app.book.form.shown(Spot::Own(Id::Wall(1))), 1.0);
        until(&mut desk, |app| !app.walls.pictures.is_busy());
        let first = worn(&desk.app).unwrap();
        click(&mut desk, Id::Wall(2));
        click(&mut desk, Id::Wall(0));
        click(&mut desk, Id::Wall(2));
        until(&mut desk, |app| !app.walls.pictures.is_busy());
        let second = worn(&desk.app).unwrap();
        assert_ne!(first, second);
        assert_eq!(desk.app.past.len(), 4);
        for _ in 0..3 {
            click(&mut desk, Id::Undo(WALLS));
        }
        until(&mut desk, |app| !app.walls.pictures.is_busy());
        assert_eq!(worn(&desk.app), Some(first));
        click(&mut desk, Id::Undo(WALLS));
        until(&mut desk, |app| !app.walls.pictures.is_busy());
        assert_eq!(worn(&desk.app), None);
        assert_eq!(desk.app.undo.value, 0.0);
        fs::write(picture("two.png"), "nothing").unwrap();
        let spoiled = (1..=2).find(|index| {
            let path = desk.app.walls.path(*index);
            path == Some(picture("two.png"))
        });
        click(&mut desk, Id::Wall(spoiled.unwrap()));
        until(&mut desk, |app| !app.walls.pictures.is_busy());
        assert_eq!(desk.app.book.form.shown(Spot::Own(Id::Wall(0))), 1.0);
    }

    #[test]
    fn the_lock_has_a_picture_of_its_own_only_when_it_is_picked() {
        let room = Room::new();
        let picture = |name: &str| room.0.join("pictures").join(name);
        paint(&picture("one.png"), [200, 40, 40, 255]);
        paint(&picture("two.png"), [40, 40, 200, 255]);
        let mut desk = room.desk();
        desk.app.walls.size = (64, 40);
        open(&mut desk, WALLS);
        let rest = |desk: &mut Desk<Palette>, count: usize| {
            until(desk, |app| {
                let spot = Spot::Own(Id::Wall(count));
                app.book.form.frame(spot).is_some() && !app.walls.pictures.is_busy()
            });
        };
        let worn = |app: &Palette| {
            [0, 1].map(|place| {
                let from = wallpaper::source_of(&app.walls.files[place])?;
                Some(from.file_name()?.to_string_lossy().into_owned())
            })
        };
        let some = |name: &str| Some(name.to_owned());
        desk.app.keep_wall(picture("one.png"));
        rest(&mut desk, 1);
        assert_eq!(worn(&desk.app), [some("one.png"), None]);
        desk.app.act(Some((Spot::Own(Id::Place), 1.0)));
        desk.rest();
        assert_eq!(desk.app.book.form.shown(Spot::Own(Id::Wall(0))), 1.0);
        desk.app.keep_wall(picture("two.png"));
        rest(&mut desk, 2);
        assert_eq!(worn(&desk.app), [some("one.png"), some("two.png")]);
        assert!((1..=2).all(|index| !desk.app.walls.lets_go(index)));
        desk.app.act(Some((Spot::Own(Id::Place), 0.0)));
        desk.rest();
        click(&mut desk, Id::Wall(0));
        desk.app.act(Some((Spot::Own(Id::Place), 1.0)));
        click(&mut desk, Id::Wall(0));
        rest(&mut desk, 0);
        assert_eq!(worn(&desk.app), [None, None]);
        click(&mut desk, Id::Undo(WALLS));
        rest(&mut desk, 0);
        assert_eq!(
            (worn(&desk.app), desk.app.walls.place),
            ([None, some("two.png")], 1)
        );
        click(&mut desk, Id::Undo(WALLS));
        rest(&mut desk, 0);
        let both = [some("one.png"), some("two.png")];
        assert_eq!((worn(&desk.app), desk.app.walls.place), (both, 0));
    }

    #[test]
    fn the_notch_the_speed_and_the_font_are_kept() {
        let room = Room::new();
        let mut desk = room.desk();
        let saved = || Style::read(&room.0.join("style"));
        open(&mut desk, SHAPE);
        desk.app.act(Some((Spot::Own(Id::Side), 2.0)));
        desk.rest();
        assert_eq!(saved().side, 2);
        for (value, pace) in [(0.0_f32, 50), (1.0, 200), (0.34, 100), (0.49, 120)] {
            desk.app.act(Some((Spot::Own(Id::Pace), value)));
            desk.rest();
            assert_eq!(saved().pace, pace);
        }
        assert_eq!(desk.app.past.len(), 2);
        open(&mut desk, FONTS);
        until(&mut desk, |app| app.fonts.list.len() > 1);
        click(&mut desk, Id::Font(1));
        let font = saved().font.unwrap();
        assert!(Text::open(Some(&font)).unwrap().family() == font.name);
        click(&mut desk, Id::Font(0));
        assert_eq!(saved().font, None);
        for _ in 0..4 {
            click(&mut desk, Id::Undo(FONTS));
        }
        assert_eq!(saved(), Style::default());
    }

    #[test]
    fn the_material_is_chosen_without_touching_other_settings() {
        let room = Room::new();
        let file = room.0.join("settings");
        let before = settings::Choices {
            twelve_hour: true,
            ..Default::default()
        };
        before.save_to(&file).unwrap();
        let mut desk = room.desk();
        open(&mut desk, MATERIAL);
        desk.app
            .act(Some((Spot::Own(Id::Glaze(Part::Material)), 2.0)));
        drag(&mut desk, Id::Glaze(Part::Tint), &file);
        assert_ne!(settings::read(&file).finish.tint, 50);
        click(&mut desk, Id::Glaze(Part::On(Place::Lock)));
        let saved = settings::read(&file);
        assert!(saved.twelve_hour && saved.finish.material == Material::Liquid);
        assert_eq!(saved.finish.places, [true, true, false]);
        assert_eq!(desk.app.past.len(), 3);
        for _ in 0..3 {
            click(&mut desk, Id::Undo(MATERIAL));
        }
        assert_eq!(settings::read(&file), before);
        saved.save_to(&file).unwrap();
        desk.app.settings_changed();
        desk.rest();
        let shown = |part| desk.app.book.form.shown(Spot::Own(Id::Glaze(part)));
        assert_eq!(
            (shown(Part::Material), shown(Part::On(Place::Lock))),
            (2.0, 0.0)
        );
    }

    #[test]
    fn one_drag_is_one_step_back_and_few_writes() {
        let room = Room::new();
        DEFAULT.save(&room.file()).unwrap();
        let mut desk = room.desk();
        open(&mut desk, COLORS);
        let written = drag(&mut desk, Id::Hue, &room.file());
        assert!((4..=10).contains(&written), "{written}");
        let first = room.saved().unwrap();
        assert_eq!(first, desk.app.choices);
        assert_ne!(first.accent, DEFAULT.accent);
        drag(&mut desk, Id::Strength, &room.file());
        assert_ne!(room.saved(), Some(first));
        click(&mut desk, Id::Undo(COLORS));
        assert_eq!(room.saved(), Some(first));
        click(&mut desk, Id::Undo(COLORS));
        assert_eq!(room.saved(), Some(DEFAULT));
        open(&mut desk, SHAPE);
        drag(&mut desk, Id::Corners, &room.file());
        drag(&mut desk, Id::Opacity, &room.file());
        let shaped = room.saved().unwrap();
        assert_eq!((shaped.corners, shaped.opacity), (20, 87));
        assert_eq!(shaped.colors(), DEFAULT.colors());
    }

    #[test]
    fn grey_keeps_its_place_on_the_hue_slider() {
        let room = Room::new();
        let mut desk = room.desk();
        open(&mut desk, COLORS);
        let hue = desk.app.tints[0].hue;
        let mut set = |id, value| {
            desk.app.act(Some((Spot::Own(id), value)));
            desk.rest();
            desk.app.tints[0]
        };
        assert_eq!(set(Id::Strength, 0.0).hue, hue);
        assert_eq!(set(Id::Light, 0.0).hue, hue);
        let back = set(Id::Light, 0.5);
        assert_eq!((back.hue, back.strength), (hue, 0.0));
        assert_eq!(room.saved().unwrap().accent, [128; 3]);
    }

    #[test]
    fn a_code_is_typed_corrected_and_cancelled() {
        let room = Room::new();
        let mut desk = room.desk();
        let letters = |words: &str| words.chars().map(Key::Letter).collect::<Vec<_>>();
        desk.keys(&letters("abc123"));
        assert_eq!((room.saved(), &desk.app.typed), (None, &None));
        open(&mut desk, COLORS);
        desk.app.act(Some((Spot::Own(Id::Role), 1.0)));
        desk.keys(&letters("#12xz3"));
        assert_eq!(desk.app.typed.as_deref(), Some("123"));
        assert_eq!(desk.app.caret.value, 1.0);
        desk.keys(&[Key::Erase]);
        desk.keys(&letters("AbcD"));
        assert_eq!(room.saved().unwrap().base, [0x12, 0xab, 0xcd]);
        assert_eq!((&desk.app.typed, desk.app.caret.value), (&None, 0.0));
        desk.keys(&letters("99"));
        desk.keys(&[Key::Close]);
        assert!(!desk.app.closed() && desk.app.typed.is_none());
        assert_eq!(desk.app.past.len(), 1);
        desk.keys(&[Key::Close]);
        assert!(desk.app.closed());
    }

    #[test]
    fn looks_are_kept_worn_and_removed_without_a_jump() {
        let room = Room::new();
        let mut desk = room.desk();
        let offers = |desk: &Desk<Palette>| (desk.app.keep.value, desk.app.remove.value);
        assert_eq!(offers(&desk), (1.0, 0.0));
        click(&mut desk, Id::Keep);
        assert_eq!(offers(&desk), (0.0, 1.0));
        click(&mut desk, Id::Ready(5));
        assert_eq!(offers(&desk), (1.0, 0.0));
        let button = |desk: &Desk<Palette>| {
            let frame = desk.app.book.form.frame(Spot::Own(Id::Keep));
            frame.unwrap()[1] - desk.app.book.offset()
        };
        let frame = desk.app.book.form.frame(Spot::Own(Id::Keep)).unwrap();
        desk.app.book.reveal(THEMES, frame);
        desk.rest();
        let place = button(&desk);
        for _ in 0..2 {
            desk.app.act(Some((Spot::Own(Id::Keep), 1.0)));
            desk.frame();
        }
        for _ in 0..60 {
            let before = button(&desk);
            desk.frame();
            assert!((button(&desk) - before).abs() < 3.0);
        }
        desk.rest();
        assert!((button(&desk) - place).abs() < 1.0);
        let names = |desk: &Desk<Palette>| {
            let names = desk.app.looks.iter().map(|look| look.name.clone());
            names.collect::<Vec<_>>()
        };
        assert_eq!(names(&desk), ["Look 1", "Look 2"]);
        let kept = desk.app.choices;
        click(&mut desk, Id::Look(1));
        assert_eq!(room.saved(), Some(DEFAULT));
        desk.app.act(Some((Spot::Own(Id::Remove), 1.0)));
        desk.frame();
        assert_eq!(desk.app.looks.len(), 2);
        assert!(desk.app.looks[1].away[0].value > 100.0);
        desk.rest();
        assert_eq!(names(&desk), ["Look 2"]);
        let again = room.desk();
        assert_eq!(names(&again), ["Look 2"]);
        assert_eq!(again.app.looks[0].choices, kept);
    }

    #[test]
    fn text_that_cannot_be_read_can_be_fixed() {
        let room = Room::new();
        let mut desk = room.desk();
        open(&mut desk, COLORS);
        assert_eq!(desk.app.fix.value, 0.0);
        let grey = DEFAULT.painted([DEFAULT.accent, [128; 3], [120; 3]]);
        grey.save(&room.file()).unwrap();
        desk.app.theme_changed();
        desk.rest();
        assert_eq!((desk.app.choices, desk.app.fix.value), (grey, 1.0));
        click(&mut desk, Id::Fix);
        assert!(desk.app.contrast() >= COMFORT);
        assert_eq!(desk.app.fix.value, 0.0);
        assert_eq!(desk.app.choices.colors()[..2], grey.colors()[..2]);
        click(&mut desk, Id::Undo(COLORS));
        click(&mut desk, Id::Undo(COLORS));
        assert_eq!(room.saved(), Some(DEFAULT));
    }

    #[test]
    fn the_keyboard_reaches_everything() {
        let room = Room::new();
        let mut desk = room.desk();
        let focus = |desk: &Desk<Palette>| desk.app.book.form.focus();
        desk.keys(&[Key::Next, Key::Right, Key::Right, Key::Down]);
        assert_eq!(focus(&desk), Some(Spot::Own(Id::Ready(4))));
        desk.keys(&[Key::Press]);
        assert_eq!(room.saved(), Some(DEFAULT.painted(READY[4].1)));
        desk.keys(&[Key::Left, Key::Down, Key::Down]);
        assert_eq!(focus(&desk), Some(Spot::Own(Id::Ready(7))));
        desk.keys(&[Key::Down, Key::Down, Key::Press]);
        assert_eq!(focus(&desk), Some(Spot::Own(Id::Remove)));
        desk.keys(&[Key::Next, Key::Press]);
        assert_eq!(room.saved(), Some(DEFAULT));
        assert_eq!(focus(&desk), None);
    }

    #[test]
    fn a_resting_window_draws_nothing_and_every_size_fits() {
        let room = Room::new();
        let mut desk = room.desk();
        for (width, height) in [(1, 1), (480, 360), (700, 500), (860, 560), (1920, 1080)] {
            desk.resize((width, height));
            for page in 0..PAGES.len() {
                desk.app.turn_to(page);
                desk.rest();
                assert_eq!(desk.show(), [0; 4], "{width} {page}");
            }
            if width < 400 {
                continue;
            }
            let side = desk.app.book.side();
            for id in [Id::Ready(8), Id::Keep, Id::Code, Id::Role, Id::Fix, Id::Hue] {
                let place = desk.app.book.form.frame(Spot::Own(id));
                let [x, _, across, _] = place.unwrap();
                assert!(x > side && x + across < width as f32, "{id:?} {width}");
            }
        }
    }
}
