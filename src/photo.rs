use std::{
    f32::consts::FRAC_PI_2,
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use cosmic_text::Weight;

use crate::{
    app::{App, Hand, Key, Point, Screen, Turn, Waker},
    config::{INK_CHOSEN, PHOTO_DETAIL, PHOTO_ROOM, PHOTO_STEP, PHOTO_ZOOM},
    darkroom::{self, Darkroom, Grade, Print},
    facts::sides,
    folder::natural,
    form::{Form, Kind, Place},
    image::Picture,
    pictures::is_picture,
    question::Question,
    sheet::{Frame, Sheet},
    spring::Spring,
    text::{Align, Text},
    theme::{ground, theme},
    trim::{Cutter, Step, changes, has_cut, mirrored},
    whisper::Whisper,
    widgets::{self, Icon, holds, icon_sized, lift, style},
};

const EDGE: f32 = 16.0;
const SIDE: f32 = 40.0;
const REACH: f32 = 76.0;
const FOOT: f32 = 44.0;
const COUNT: f32 = 148.0;
const TOOL: f32 = 34.0;
const BUTTON: f32 = 30.0;
const GAP: f32 = 10.0;
const CHANGED: f32 = 226.0;
const CUTTING: f32 = 176.0;
const INSET: f32 = 26.0;
const DIM: f32 = 0.62;
const LEAST: f32 = 36.0;
const CORNER: (f32, f32) = (18.0, 3.0);
const LOW: f32 = 18.0;
const TURN: f32 = 28.0;
const ENDINGS: [&str; 6] = ["gif", "heic", "heif", "ico", "svg", "tif"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Spot {
    Before,
    After,
    TurnLeft,
    TurnRight,
    Mirror,
    Crop,
    Undo,
    Save,
    Cancel,
    Cut,
}

const TOOLS: [(Spot, Icon); 4] = [
    (Spot::TurnLeft, Icon::TurnLeft),
    (Spot::TurnRight, Icon::TurnRight),
    (Spot::Mirror, Icon::Mirror),
    (Spot::Crop, Icon::Crop),
];

#[derive(Debug, Clone, PartialEq)]
enum Then {
    Close,
    Show(PathBuf),
}

struct Seam {
    picture: Picture,
    place: Frame,
    over: bool,
}

struct View {
    size: (u32, u32),
    picture: Option<Picture>,
    first: Option<Picture>,
}

pub struct Photo {
    paths: Vec<PathBuf>,
    at: usize,
    seen: Option<usize>,
    drafted: bool,
    sharpening: bool,
    way: f32,
    room: Darkroom,
    size: (f32, f32),
    limit: (u32, u32),
    view: Option<View>,
    old: Option<View>,
    turned: Spring,
    fine: Option<Picture>,
    refined: Spring,
    zoom: Spring,
    pan: [Spring; 2],
    held: Option<(Point, Point)>,
    pointer: Option<Point>,
    form: Form<Spot>,
    bars: Spring,
    awake: Spring,
    title: Option<String>,
    steps: Vec<Step>,
    undone: Vec<Step>,
    first_size: (u32, u32),
    pending: bool,
    quiet: bool,
    spin: Spring,
    mirror: [Spring; 2],
    signs: [bool; 2],
    other: Option<Picture>,
    seam: Option<Seam>,
    seamed: Spring,
    cutter: Cutter,
    cutting: Spring,
    gripped: Spring,
    changed: Spring,
    question: Option<(Then, Question)>,
    then: Option<Then>,
    whisper: Whisper,
    saving: bool,
    tell: Sender<io::Result<PathBuf>>,
    heard: Receiver<io::Result<PathBuf>>,
    wake: Waker,
    stale: bool,
    closed: bool,
}

fn pictured(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default();
    is_picture(path) || ENDINGS.iter().any(|it| ending.eq_ignore_ascii_case(it))
}

pub fn shows(path: &Path) -> bool {
    path.is_dir() || pictured(path) || sides(path).is_some()
}

fn bake(picture: Picture, steps: &[Step]) -> Picture {
    steps.iter().fold(picture, |picture, step| {
        Picture::new(step.apply(&picture.image))
    })
}

fn gather(start: &Path) -> (Vec<PathBuf>, usize) {
    let words = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    let folder = if start.is_dir() {
        start
    } else {
        start.parent().unwrap_or(start)
    };
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = entries
        .map(|entry| entry.path())
        .filter(|path| pictured(path) && !words(path).starts_with('.') || path == start)
        .collect();
    paths.sort_by(|one, other| natural(&words(one), &words(other)));
    if paths.is_empty() && !start.is_dir() {
        paths.push(start.into());
    }
    let at = paths.iter().position(|path| path == start).unwrap_or(0);
    (paths, at)
}

impl Photo {
    pub fn new(wake: Waker, start: &Path) -> Self {
        let (paths, at) = gather(start);
        let (tell, heard) = mpsc::channel();
        let mut photo = Self {
            paths,
            at,
            seen: None,
            drafted: false,
            sharpening: false,
            way: 1.0,
            room: Darkroom::new(wake.clone()),
            size: (0.0, 0.0),
            limit: PHOTO_ROOM,
            view: None,
            old: None,
            turned: Spring::default(),
            fine: None,
            refined: Spring::default(),
            zoom: Spring::default(),
            pan: Default::default(),
            held: None,
            pointer: None,
            form: Form::default(),
            bars: Spring::default(),
            awake: Spring::default(),
            title: None,
            steps: Vec::new(),
            undone: Vec::new(),
            first_size: (0, 0),
            pending: false,
            quiet: false,
            spin: Spring::default(),
            mirror: Default::default(),
            signs: [false; 2],
            other: None,
            seam: None,
            seamed: Spring::default(),
            cutter: Cutter::default(),
            cutting: Spring::default(),
            gripped: Spring::default(),
            changed: Spring::default(),
            question: None,
            then: None,
            whisper: Whisper::default(),
            saving: false,
            tell,
            heard,
            wake,
            stale: true,
            closed: false,
        };
        photo.zoom.jump(1.0);
        photo.mirror.iter_mut().for_each(|it| it.jump(1.0));
        photo.open();
        photo
    }

    fn open(&mut self) {
        let Some(path) = self.paths.get(self.at) else {
            self.title = Some("Poetics".into());
            return;
        };
        let name = path.file_name().unwrap_or_default();
        self.title = Some(name.to_string_lossy().into_owned());
        self.pending = true;
        self.room.want(path, self.limit);
        let way = if self.way < 0.0 { -1 } else { 1 };
        let near = [way, -way].map(|step| {
            let at = self.at.checked_add_signed(step);
            at.and_then(|at| self.paths.get(at))
        });
        let near: Vec<&Path> = near.into_iter().flatten().map(PathBuf::as_path).collect();
        self.room.expect(&near, self.limit);
    }

    fn go_to(&mut self, at: usize) {
        if at == self.at || at >= self.paths.len() || self.saving {
            return;
        }
        if changes(&self.steps) {
            self.ask(Then::Show(self.paths[at].clone()));
            return;
        }
        self.whisper.hush();
        self.cutting.set_target(0.0);
        self.steps.clear();
        self.undone.clear();
        self.way = if at > self.at { 1.0 } else { -1.0 };
        self.at = at;
        self.held = None;
        self.stale = true;
        self.open();
    }

    fn go(&mut self, forward: bool) {
        let at = self.at.checked_add_signed(if forward { 1 } else { -1 });
        if let Some(at) = at {
            self.go_to(at);
        }
    }

    fn is_on_the_way(&self, path: &Path) -> Option<usize> {
        let seen = self.seen?;
        let (low, high) = (seen.min(self.at), seen.max(self.at));
        let between =
            (low + 1..high).find(|at| self.paths.get(*at).is_some_and(|it| it == path))?;
        (!self.quiet && self.steps.is_empty()).then_some(between)
    }

    fn pass(&mut self, at: usize, print: Print) {
        self.seen = Some(at);
        self.drafted = false;
        self.turn_to(View {
            size: print.size,
            picture: print.picture,
            first: None,
        });
    }

    fn turn_to(&mut self, view: View) {
        let begins = self.view.is_none();
        let turned = self.turned.value.clamp(0.0, 1.0);
        if begins || self.old.is_none() || turned > 0.5 {
            self.old = self.view.replace(view);
            self.turned.jump(0.0);
        } else {
            self.view = Some(view);
        }
        self.sharpening = false;
        self.fine = None;
        self.spin.jump(0.0);
        self.mirror.iter_mut().for_each(|it| it.jump(1.0));
        self.reflect();
        self.seam = None;
        self.turned.set_target(1.0);
        if begins {
            self.way = 0.0;
        }
        self.zoom.jump(1.0);
        self.pan.iter_mut().for_each(|pan| pan.jump(0.0));
    }

    fn sharpen(&mut self, view: View) {
        if self.old.is_none() {
            self.old = self.view.replace(view);
            self.sharpening = true;
            self.turned.jump(0.0);
            self.turned.set_target(1.0);
        } else {
            self.view = Some(view);
        }
        self.reflect();
    }

    fn receive(&mut self, print: Print) {
        if self.paths.get(self.at) != Some(&print.path) {
            let passed = self.is_on_the_way(&print.path);
            if let Some(at) = passed.filter(|_| print.grade != Grade::Fine) {
                self.pass(at, print);
            }
            return;
        }
        if print.grade == Grade::Fine {
            if self.zoom.target() > 1.0 || has_cut(&self.steps) {
                let picture = print.picture.map(|picture| bake(picture, &self.steps));
                self.fine = picture;
                self.refined.jump(0.0);
                self.refined.set_target(1.0);
            }
            return;
        }
        if print.grade == Grade::Draft {
            if self.pending && self.seen != Some(self.at) && !self.quiet {
                self.pass(self.at, print);
                self.drafted = true;
            }
            return;
        }
        self.pending = false;
        self.stale = true;
        self.first_size = print.size;
        let size = |size, step: &Step| step.size(size);
        let edited = !self.steps.is_empty();
        let first = print.picture.as_ref().filter(|_| edited).cloned();
        let view = View {
            size: self.steps.iter().fold(print.size, size),
            picture: print.picture.map(|picture| bake(picture, &self.steps)),
            first,
        };
        if std::mem::take(&mut self.quiet) {
            self.seen = Some(self.at);
            self.drafted = false;
            self.view = Some(view);
            self.reflect();
            return;
        }
        let drafted = std::mem::take(&mut self.drafted);
        if self.seen.replace(self.at) == Some(self.at) && drafted {
            self.sharpen(view);
        } else {
            self.turn_to(view);
        }
    }

    fn whole(&self) -> Frame {
        [0.0, 0.0, self.size.0, self.size.1]
    }

    fn stage(&self) -> Frame {
        let inset = INSET * self.cutting.value.clamp(0.0, 1.0);
        let foot = (LOW + FOOT) * self.cutting.value.clamp(0.0, 1.0);
        let [_, _, width, height] = self.whole();
        [
            inset,
            inset,
            (width - inset * 2.0).max(1.0),
            (height - inset * 2.0 - foot).max(1.0),
        ]
    }

    fn frame_of(&self, view: &View) -> Option<Frame> {
        let rest = self.rest_of(view)?;
        let (zoom, pan) = (self.zoom.value, [self.pan[0].value, self.pan[1].value]);
        if zoom == 1.0 && pan == [0.0, 0.0] {
            return Some(rest);
        }
        let stage = self.stage();
        let place = |axis: usize| {
            let middle = stage[axis] + stage[2 + axis] / 2.0 + pan[axis];
            middle - rest[2 + axis] * zoom / 2.0
        };
        Some([place(0), place(1), rest[2] * zoom, rest[3] * zoom])
    }

    fn editable(&self) -> bool {
        let shown = self
            .view
            .as_ref()
            .is_some_and(|view| view.picture.is_some());
        shown && !self.pending && !self.saving
    }

    fn is_cutting(&self) -> bool {
        self.cutting.target() == 1.0
    }

    fn take(&mut self, step: Step) {
        self.undone.clear();
        self.steps.push(step);
        self.make(step, false);
    }

    fn undo(&mut self) {
        let editable = self.editable();
        if let Some(step) = self.steps.pop_if(|_| editable) {
            self.undone.push(step);
            self.make(step.back(), true);
        }
    }

    fn redo(&mut self) {
        let editable = self.editable();
        if let Some(step) = self.undone.pop_if(|_| editable) {
            self.steps.push(step);
            self.make(step, false);
        }
    }

    fn make(&mut self, step: Step, undone: bool) {
        let scale = |photo: &Self| {
            let view = photo.view.as_ref()?;
            let rest = photo.rest_of(view)?;
            Some((rest, rest[2] / view.size.0 as f32))
        };
        let Some((before, was)) = scale(self) else {
            return;
        };
        let Some(view) = &mut self.view else { return };
        let Some(shown) = view.picture.take() else {
            return;
        };
        let first = view.first.take().unwrap_or_else(|| shown.clone());
        let picture = if undone && matches!(step, Step::Cut(_)) {
            bake(first.clone(), &self.steps)
        } else if undone {
            Picture::new(step.apply(&shown.image))
        } else {
            bake(shown.clone(), &[step])
        };
        let size = |size, step: &Step| step.size(size);
        view.size = self.steps.iter().fold(self.first_size, size);
        view.picture = Some(picture);
        view.first = (!self.steps.is_empty()).then_some(first);
        let (after, now) = scale(self).unwrap_or((before, was));
        let zoom = self.zoom.value;
        self.zoom.nudge(zoom * was / now - zoom);
        self.zoom.set_target(1.0);
        self.pan.iter_mut().for_each(|pan| pan.set_target(0.0));
        self.seam = None;
        match step {
            Step::Right | Step::Left => {
                let way = if step == Step::Right { -1.0 } else { 1.0 };
                self.spin.nudge(way * FRAC_PI_2);
                self.mirror.swap(0, 1);
            }
            Step::Mirror => {
                let value = self.mirror[0].value;
                self.mirror[0].nudge(value * -2.0);
            }
            Step::Cut(part) => {
                let (larger, by) = if undone {
                    (after, -self.zoom.value)
                } else {
                    (before, zoom)
                };
                for (axis, pan) in self.pan.iter_mut().enumerate() {
                    let away = part[axis] + part[2 + axis] / 2.0 - 0.5;
                    pan.nudge(larger[2 + axis] * by * away);
                }
                let [x, y, width, height] = part;
                let around = [-x / width, -y / height, 1.0 / width, 1.0 / height];
                self.seam = Some(Seam {
                    picture: shown,
                    place: if undone { part } else { around },
                    over: undone,
                });
                self.seamed.jump(1.0);
                self.seamed.set_target(0.0);
            }
        }
        self.reflect();
        self.held = None;
        self.fine = None;
        if has_cut(&self.steps) {
            self.refine();
        }
        self.whisper.hush();
        self.changed.set_target(f32::from(changes(&self.steps)));
        self.stale = true;
    }

    fn reflect(&mut self) {
        self.signs = [0, 1].map(|axis| self.mirror[axis].value < 0.0);
        let shown = self.view.as_ref().and_then(|view| view.picture.as_ref());
        self.other = shown
            .filter(|_| self.signs != [false; 2])
            .map(|picture| Picture::new(mirrored(&picture.image, self.signs)));
    }

    fn use_tool(&mut self, spot: Spot) {
        if spot == Spot::Cancel {
            self.stop_cutting();
            return;
        }
        if !self.editable() {
            return;
        }
        match spot {
            Spot::TurnLeft => self.take(Step::Left),
            Spot::TurnRight => self.take(Step::Right),
            Spot::Mirror => self.take(Step::Mirror),
            Spot::Crop => {
                self.zoom_to(1.0, None);
                self.cutter = Cutter::default();
                self.cutting.set_target(1.0);
                self.stale = true;
            }
            Spot::Undo => self.undo(),
            Spot::Save => self.save(),
            Spot::Cut => self.cut(),
            Spot::Before | Spot::After | Spot::Cancel => {}
        }
    }

    fn stop_cutting(&mut self) {
        self.cutting.set_target(0.0);
        self.cutter.drop_it();
        self.gripped.set_target(0.0);
        self.stale = true;
    }

    fn cut(&mut self) {
        let part = self.cutter.area;
        let whole = self.cutter.is_whole();
        self.stop_cutting();
        if !whole {
            self.cutter = Cutter::default();
            self.take(Step::Cut(part));
        }
    }

    fn save(&mut self) {
        if !changes(&self.steps) {
            return;
        }
        self.saving = true;
        self.whisper.tell("Saving");
        let (path, steps) = (self.paths[self.at].clone(), self.steps.clone());
        let (tell, wake) = (self.tell.clone(), self.wake.clone());
        thread::spawn(move || {
            let _ = tell.send(darkroom::keep(&path, &steps));
            wake();
        });
    }

    fn saved(&mut self, saved: io::Result<PathBuf>) {
        self.saving = false;
        let then = self.then.take();
        let path = match saved {
            Ok(path) => path,
            Err(error) => {
                let words = match error.kind() {
                    io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                        "nothing may be written in this folder".into()
                    }
                    _ => error.to_string(),
                };
                self.whisper.tell(format!("Not saved: {words}"));
                return;
            }
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.whisper.tell(format!("Saved as {name}"));
        self.forget();
        (self.paths, self.at) = gather(&path);
        self.quiet = true;
        self.open();
        if let Some(then) = then {
            self.go_on(then);
        }
    }

    fn forget(&mut self) {
        self.steps.clear();
        self.undone.clear();
        self.changed.set_target(0.0);
        self.stale = true;
    }

    fn go_on(&mut self, then: Then) {
        match then {
            Then::Close => self.closed = true,
            Then::Show(path) => {
                self.quiet = false;
                if let Some(at) = self.paths.iter().position(|it| *it == path) {
                    self.go_to(at);
                }
            }
        }
    }

    fn ask(&mut self, then: Then) {
        if self.asking().is_some() {
            return;
        }
        let title = "Save a copy of your changes?".into();
        let words = "The picture itself stays as it was.";
        let buttons = &["Keep editing", "Discard", "Save a copy"];
        let question = Question::new(title, words, buttons, 2);
        self.question = Some((then, question));
    }

    fn asking(&mut self) -> Option<&mut Question> {
        let question = self.question.as_mut().map(|(_, question)| question);
        question.filter(|question| question.is_open())
    }

    fn answer(&mut self, answer: Option<usize>) {
        let Some((then, question)) = &mut self.question else {
            return;
        };
        let Some(answer) = answer else { return };
        question.close();
        let then = then.clone();
        match answer {
            1 => {
                self.forget();
                self.go_on(then);
            }
            2 => {
                self.save();
                self.then = Some(then);
            }
            _ => {}
        }
    }

    fn covered(&self, at: Point) -> bool {
        let changed = self.changed.target() == 1.0;
        let bars = [self.bar(), self.cut_bar(), self.changed_bar()];
        let shown = [!self.is_cutting(), self.is_cutting(), changed];
        let mut bars = bars.into_iter().zip(shown);
        bars.any(|(bar, shown)| shown && holds(bar, at))
    }

    fn rest_of(&self, view: &View) -> Option<Frame> {
        let picture = view.picture.as_ref()?;
        let most = view.size.0 as f32 / picture.image.width as f32;
        Some(widgets::fit(self.stage(), &picture.image, most.max(1.0)))
    }

    fn whole_zoom(&self) -> f32 {
        let Some(view) = &self.view else { return 1.0 };
        let across = self.rest_of(view).map_or(1.0, |frame| frame[2]);
        view.size.0 as f32 / across.max(1.0)
    }

    fn zoom_to(&mut self, zoom: f32, at: Option<Point>) {
        let Some(rest) = self.view.as_ref().and_then(|view| self.rest_of(view)) else {
            return;
        };
        let most = (self.whole_zoom() * PHOTO_ZOOM).max(PHOTO_ZOOM);
        let zoom = zoom.clamp(1.0, most);
        let before = self.zoom.target();
        let middle = (self.size.0 / 2.0, self.size.1 / 2.0);
        let (x, y) = at.unwrap_or(middle);
        let away = [x - middle.0, y - middle.1];
        let room = [self.size.0, self.size.1];
        for (axis, pan) in self.pan.iter_mut().enumerate() {
            let goal = away[axis] - (away[axis] - pan.target()) * zoom / before;
            let spare = ((rest[2 + axis] * zoom - room[axis]) / 2.0).max(0.0);
            pan.set_target(goal.clamp(-spare, spare));
        }
        self.zoom.set_target(zoom);
        if zoom > 1.0 {
            self.refine();
        }
    }

    fn refine(&mut self) {
        let coarse = self.view.as_ref().is_some_and(|view| {
            let known = view.picture.as_ref().map(|picture| picture.image.width);
            known.is_some_and(|width| (width as u32) < view.size.0)
        });
        if coarse && self.fine.is_none() && !self.pending {
            let path = &self.paths[self.at];
            self.room.refine(path, PHOTO_DETAIL);
        }
    }

    fn drag_to(&mut self, at: Point) {
        let Some((from, start)) = self.held else {
            return;
        };
        let Some(rest) = self.view.as_ref().and_then(|view| self.rest_of(view)) else {
            return;
        };
        let moved = [start.0 + at.0 - from.0, start.1 + at.1 - from.1];
        let room = [self.size.0, self.size.1];
        for (axis, pan) in self.pan.iter_mut().enumerate() {
            let spare = ((rest[2 + axis] * self.zoom.target() - room[axis]) / 2.0).max(0.0);
            pan.jump(moved[axis].clamp(-spare, spare));
        }
    }

    fn draw_view(&self, sheet: &mut Sheet, view: &View, slide: f32, opacity: f32) {
        let Some((picture, frame)) = view.picture.as_ref().zip(self.frame_of(view)) else {
            let look = style(14.0, Weight::MEDIUM, theme().muted, Align::Center);
            let place = (self.size.0 / 2.0 + slide, self.size.1 / 2.0);
            sheet.text("This picture cannot be read", place, look, opacity);
            return;
        };
        let [x, y, width, height] = frame;
        let frame = [x + slide, y, width, height];
        if slide != 0.0 {
            sheet.picture(picture, frame, 0.0, opacity);
            return;
        }
        let flat = self.mirror.iter().all(|it| it.value == 1.0);
        if self.spin.value != 0.0 || !flat {
            let [across, down] = [0, 1].map(|axis| self.mirror[axis].value.abs().min(1.0));
            let (wide, tall) = (width * across, height * down);
            if wide >= 1.0 && tall >= 1.0 {
                let left = x + (width - wide) / 2.0;
                let frame = [left, y + (height - tall) / 2.0, wide, tall];
                let picture = self.other.as_ref().unwrap_or(picture);
                sheet.picture_turned(picture, frame, self.spin.value, opacity);
            }
            return;
        }
        let part = |[left, top, across, down]: Frame| {
            [
                x + left * width,
                y + top * height,
                across * width,
                down * height,
            ]
        };
        let seamed = self.seamed.value.clamp(0.0, 1.0);
        let seam = self.seam.as_ref();
        let under = seam.filter(|seam| !seam.over);
        if let Some(seam) = under {
            let shown = (1.0 - DIM) * seamed * opacity;
            sheet.picture(&seam.picture, part(seam.place), 0.0, shown);
        }
        let over = seam.filter(|seam| seam.over);
        let opacity = if over.is_some() {
            opacity * (1.0 - seamed)
        } else {
            opacity
        };
        let refined = self.refined.value.clamp(0.0, 1.0);
        if self.fine.is_none() || refined < 1.0 {
            sheet.picture(picture, frame, 0.0, opacity);
        }
        if let Some(fine) = &self.fine {
            sheet.picture(fine, frame, 0.0, opacity * refined);
        }
        if let Some(seam) = over {
            sheet.picture(&seam.picture, part(seam.place), 0.0, 1.0);
        }
    }

    fn draw_cutter(&self, sheet: &mut Sheet) {
        let shown = self.cutting.value.clamp(0.0, 1.0);
        let frame = self.view.as_ref().and_then(|view| self.frame_of(view));
        let Some([x, y, width, height]) = frame.filter(|_| shown > 0.0) else {
            return;
        };
        let theme = theme();
        let [left, top, across, down] = self.cutter.on([x, y, width, height]);
        let (right, bottom) = (left + across, top + down);
        let dark = ground(self.awake.value);
        for part in [
            [x, y, width, top - y],
            [x, bottom, width, y + height - bottom],
            [x, top, left - x, down],
            [right, top, x + width - right, down],
        ] {
            if part[2] > 0.0 && part[3] > 0.0 {
                sheet.panel(part, 0.0, dark, DIM * shown);
            }
        }
        let grid = 0.35 * shown * self.gripped.value.clamp(0.0, 1.0);
        for third in [1.0 / 3.0, 2.0 / 3.0] {
            let (column, row) = (left + across * third, top + down * third);
            sheet.panel([column - 0.5, top, 1.0, down], 0.0, theme.text, grid);
            sheet.panel([left, row - 0.5, across, 1.0], 0.0, theme.text, grid);
        }
        let line = 0.7 * shown;
        for edge in [
            [left - 1.0, top - 1.0, across + 2.0, 1.0],
            [left - 1.0, bottom, across + 2.0, 1.0],
            [left - 1.0, top, 1.0, down],
            [right, top, 1.0, down],
        ] {
            sheet.panel(edge, 0.0, theme.text, line);
        }
        let (long, thick) = CORNER;
        let long = long.min(across / 2.0).min(down / 2.0);
        for (corner_x, inward_x) in [(left - thick, 0.0), (right + thick, -1.0)] {
            for (corner_y, inward_y) in [(top - thick, 0.0), (bottom + thick, -1.0)] {
                let (x, y) = (corner_x + long * inward_x, corner_y + thick * inward_y);
                sheet.panel([x, y, long, thick], 0.0, theme.text, shown);
                let (x, y) = (corner_x + thick * inward_x, corner_y + long * inward_y);
                sheet.panel([x, y, thick, long], 0.0, theme.text, shown);
            }
        }
    }

    fn centered(&self, width: f32, up: f32) -> Frame {
        let left = ((self.size.0 - width) / 2.0).round();
        [left, self.size.1 - LOW - FOOT - up, width, FOOT]
    }

    fn bar(&self) -> Frame {
        self.centered(COUNT + TOOL * TOOLS.len() as f32 + 12.0, 0.0)
    }

    fn cut_bar(&self) -> Frame {
        self.centered(CUTTING, 0.0)
    }

    fn changed_bar(&self) -> Frame {
        self.centered(CHANGED, FOOT + GAP)
    }

    fn draw_tool(&self, sheet: &mut Sheet, spot: Spot, icon: Icon) {
        let Some([x, y, width, height]) = self.form.frame(spot) else {
            return;
        };
        let theme = theme();
        let heat = self.form.heat(spot) * INK_CHOSEN;
        sheet.panel([x, y, width, height], height / 2.0, theme.text, heat);
        let size = 0.92 - 0.06 * self.form.depth(spot);
        let middle = (x + width / 2.0, y + height / 2.0);
        icon_sized(sheet, icon, middle, size, (theme.text, 1.0));
    }

    fn draw_bar(
        &self,
        sheet: &mut Sheet,
        frame: Frame,
        shown: f32,
        fill: impl FnOnce(&Self, &mut Sheet),
    ) {
        if shown <= 0.0 {
            return;
        }
        let before = (sheet.opacity, sheet.shift);
        sheet.opacity *= shown;
        sheet.shift.1 += ((1.0 - shown) * GAP).round();
        lift(sheet, frame, FOOT / 2.0, 1.0);
        fill(self, sheet);
        (sheet.opacity, sheet.shift) = before;
    }

    fn draw_bars(&self, sheet: &mut Sheet) {
        if self.paths.is_empty() {
            return;
        }
        let theme = theme();
        let cutting = self.cutting.value.clamp(0.0, 1.0);
        let changed = self.changed.value.clamp(0.0, 1.0);
        let shown = self.bars.value.clamp(0.0, 1.0);
        let shown = shown.max(changed) * (1.0 - cutting);
        for (spot, icon, usable) in [
            (Spot::Before, Icon::Before, self.at > 0),
            (Spot::After, Icon::After, self.at + 1 < self.paths.len()),
        ] {
            let ready = self.form.ready(spot) * f32::from(usable);
            let Some(frame) = self.form.frame(spot).filter(|_| ready > 0.0) else {
                continue;
            };
            let opacity = shown * ready;
            lift(sheet, frame, SIDE / 2.0, opacity);
            let heat = self.form.heat(spot) * INK_CHOSEN;
            sheet.panel(frame, SIDE / 2.0, theme.text, heat * opacity);
            let middle = (frame[0] + SIDE / 2.0, frame[1] + SIDE / 2.0);
            icon_sized(sheet, icon, middle, 1.0, (theme.text, opacity));
        }
        self.draw_bar(sheet, self.bar(), shown, |photo, sheet| {
            let [x, y, ..] = photo.bar();
            let count = format!("{} of {}", photo.at + 1, photo.paths.len());
            let percent = (photo.zoom.value / photo.whole_zoom() * 100.0).round();
            let words = format!("{count}    {percent}%");
            let look = style(12.5, Weight::SEMIBOLD, theme.text, Align::Center);
            sheet.text(&words, (x + COUNT / 2.0, y + FOOT / 2.0), look, 1.0);
            for (spot, icon) in TOOLS {
                photo.draw_tool(sheet, spot, icon);
            }
        });
        self.draw_bar(sheet, self.cut_bar(), cutting, |photo, sheet| {
            photo.form.draw(sheet, Spot::Cancel, theme.card, 1.0);
            photo.form.draw(sheet, Spot::Cut, theme.card, 1.0);
        });
        let shown = changed * (1.0 - cutting);
        self.draw_bar(sheet, self.changed_bar(), shown, |photo, sheet| {
            let [x, y, ..] = photo.changed_bar();
            let look = style(13.0, Weight::MEDIUM, theme.muted, Align::Start);
            sheet.text("Edited", (x + 18.0, y + FOOT / 2.0), look, 1.0);
            photo.draw_tool(sheet, Spot::Undo, Icon::Undo);
            photo.form.draw(sheet, Spot::Save, theme.card, 1.0);
        });
        let lifted = (FOOT + GAP) * changed.max(cutting * changed);
        let top = self.size.1 - LOW - FOOT - GAP - 34.0 - lifted;
        self.whisper.draw(sheet, (self.size.0 / 2.0, top));
    }

    fn lay(&mut self) {
        let top = ((self.size.1 - SIDE) / 2.0).round();
        let button = |x: f32, reach: f32| {
            let place = Place::new([x, top, SIDE, SIDE], SIDE / 2.0).still();
            place.reaching([reach, 0.0, REACH, self.size.1 - LOW - FOOT * 2.0 - GAP])
        };
        let small = |x: f32, y: f32, width: f32| {
            let frame = [x, y + (FOOT - BUTTON) / 2.0, width, BUTTON];
            let place = Place::new(frame, BUTTON / 2.0).still();
            place.reaching([x, y, width, FOOT])
        };
        let right = self.size.0 - EDGE - SIDE;
        let mut places = vec![
            (Spot::Before, Kind::Drawn, button(EDGE, 0.0)),
            (Spot::After, Kind::Drawn, button(right, self.size.0 - REACH)),
        ];
        let [x, y, ..] = self.bar();
        for (index, (spot, _)) in TOOLS.into_iter().enumerate() {
            let x = x + COUNT + TOOL * index as f32 + 2.0;
            places.push((spot, Kind::Drawn, small(x, y, BUTTON)));
        }
        let [x, y, ..] = self.changed_bar();
        places.push((Spot::Undo, Kind::Drawn, small(x + 72.0, y, BUTTON)));
        let save = small(x + 110.0, y, CHANGED - 117.0);
        places.push((Spot::Save, Kind::Button("Save a copy"), save));
        let [x, y, width, _] = self.cut_bar();
        let half = (width - 14.0 - 6.0) / 2.0;
        let cut = small(x + 13.0 + half, y, half);
        places.push((
            Spot::Cancel,
            Kind::Button("Cancel"),
            small(x + 7.0, y, half),
        ));
        places.push((Spot::Cut, Kind::Button("Crop"), cut));
        self.form.lay(places);
        let (at, last) = (self.at, self.paths.len());
        let (cutting, changed) = (self.is_cutting(), self.changed.target() == 1.0);
        let shown = self
            .view
            .as_ref()
            .is_some_and(|view| view.picture.is_some());
        self.form.open(|spot| match spot {
            Spot::Before => at > 0 && !cutting,
            Spot::After => at + 1 < last && !cutting,
            Spot::Cancel | Spot::Cut => cutting,
            Spot::Undo | Spot::Save => changed && !cutting,
            _ => shown && !cutting,
        });
    }
}

impl App for Photo {
    fn arrange(&mut self, text: &mut Text) {
        if std::mem::take(&mut self.stale) {
            self.lay();
        }
        if let Some((_, question)) = &mut self.question {
            question.arrange(text, self.size);
        }
    }

    fn draw(&self, sheet: &mut Sheet) {
        sheet.panel(self.whole(), 0.0, ground(self.awake.value), 1.0);
        let turned = self.turned.value.clamp(0.0, 1.0);
        if let Some(old) = self.old.as_ref().filter(|_| turned < 1.0) {
            if self.sharpening {
                self.draw_view(sheet, old, 0.0, 1.0);
            } else {
                self.draw_view(sheet, old, -self.way * TURN * turned, 1.0 - turned);
            }
        }
        if let Some(view) = &self.view {
            let slide = if self.sharpening {
                0.0
            } else {
                self.way * TURN * (1.0 - turned)
            };
            self.draw_view(sheet, view, slide, turned);
        } else if self.paths.is_empty() {
            let look = style(14.0, Weight::MEDIUM, theme().muted, Align::Center);
            let place = (self.size.0 / 2.0, self.size.1 / 2.0);
            sheet.text("There are no pictures here", place, look, 1.0);
        }
        self.draw_cutter(sheet);
        self.draw_bars(sheet);
        if let Some((_, question)) = &self.question {
            question.draw(sheet);
        }
    }

    fn step(&mut self, elapsed: f32) {
        for spring in [
            &mut self.turned,
            &mut self.refined,
            &mut self.zoom,
            &mut self.awake,
            &mut self.bars,
            &mut self.spin,
            &mut self.seamed,
            &mut self.cutting,
            &mut self.gripped,
            &mut self.changed,
        ] {
            spring.step(elapsed);
        }
        for mirror in &mut self.mirror {
            mirror.step(elapsed);
        }
        if [0, 1].map(|axis| self.mirror[axis].value < 0.0) != self.signs {
            self.reflect();
        }
        if self.seamed.rests_at(false) {
            self.seam = None;
        }
        self.whisper.step(elapsed);
        if let Some((_, question)) = &mut self.question {
            question.step(elapsed);
        }
        self.question.take_if(|(_, question)| question.closed());
        for pan in &mut self.pan {
            pan.step_pixels(elapsed);
        }
        self.form.step(elapsed);
        if self.turned.rests_at(true) {
            self.old = None;
        }
        if self.zoom.settled() && self.zoom.value == 1.0 && !has_cut(&self.steps) && !self.quiet {
            self.fine = None;
        }
    }

    fn settled(&self) -> bool {
        [
            &self.turned,
            &self.refined,
            &self.zoom,
            &self.bars,
            &self.awake,
            &self.spin,
            &self.seamed,
            &self.cutting,
            &self.gripped,
            &self.changed,
        ]
        .into_iter()
        .chain(&self.pan)
        .chain(&self.mirror)
        .all(Spring::settled)
            && self.form.settled()
            && self.whisper.settled()
            && self.question.as_ref().is_none_or(|(_, it)| it.settled())
    }

    fn closed(&self) -> bool {
        self.closed
    }

    fn may_close(&mut self) -> bool {
        if self.closed || !self.saving && !changes(&self.steps) {
            return true;
        }
        if self.saving {
            self.then = Some(Then::Close);
        } else {
            self.ask(Then::Close);
        }
        false
    }

    fn hand(&self) -> Hand {
        let frame = self.view.as_ref().and_then(|view| self.frame_of(view));
        let at = self.pointer.filter(|at| !self.covered(*at));
        let free = self.is_cutting() && self.question.is_none();
        let sides = at.zip(frame).filter(|_| free);
        match sides.and_then(|(at, frame)| self.cutter.sides(at, frame)) {
            None => Hand::Arrow,
            Some([false, false, false, false]) => Hand::Move,
            Some([_, false, _, false]) => Hand::Across,
            Some([false, _, false, _]) => Hand::Down,
            Some([left, top, ..]) if left == top => Hand::Falling,
            Some(_) => Hand::Rising,
        }
    }

    fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
        self.stale = true;
        if self.zoom.target() > 1.0 {
            self.zoom_to(self.zoom.target(), None);
        }
    }

    fn activate(&mut self, active: bool) {
        self.awake.set_target(f32::from(active));
    }

    fn screens_changed(&mut self, screens: &[Screen]) {
        let limit = screens.iter().fold((0, 0), |(width, height), screen| {
            let across = u32::try_from(screen.area.width).unwrap_or(0);
            let down = u32::try_from(screen.area.height).unwrap_or(0);
            (across.max(width), down.max(height))
        });
        if limit.0 > self.limit.0 || limit.1 > self.limit.1 {
            self.limit = (limit.0.max(self.limit.0), limit.1.max(self.limit.1));
            self.open();
        }
    }

    fn title(&mut self) -> Option<String> {
        self.title.take()
    }

    fn point(&mut self, at: Option<Point>) {
        self.pointer = at;
        self.bars.set_target(f32::from(at.is_some()));
        if let Some(question) = self.asking() {
            question.point(at);
            return;
        }
        if self.cutter.is_held() {
            let frame = self.view.as_ref().and_then(|view| self.frame_of(view));
            if let Some((at, frame)) = at.zip(frame) {
                self.cutter.drag(at, frame, LEAST);
            }
            return;
        }
        if let Some(at) = at.filter(|_| self.held.is_some()) {
            self.drag_to(at);
        } else {
            self.form.point(at);
        }
    }

    fn press(&mut self, at: Point) {
        self.pointer = Some(at);
        if let Some(question) = self.asking() {
            let answer = question.press(at);
            self.answer(answer);
            return;
        }
        if !self.saving {
            self.whisper.hush();
        }
        match self.form.press(at) {
            Some((spot @ (Spot::Before | Spot::After), _)) => self.go(spot == Spot::After),
            Some((spot, _)) => self.use_tool(spot),
            None if self.covered(at) => {}
            None if self.is_cutting() => {
                if let Some(frame) = self.view.as_ref().and_then(|view| self.frame_of(view)) {
                    self.cutter.grab(at, frame);
                    self.gripped.set_target(f32::from(self.cutter.is_held()));
                }
            }
            None if self.zoom.target() > 1.0 => {
                self.held = Some((at, (self.pan[0].value, self.pan[1].value)));
            }
            None => {}
        }
    }

    fn press_twice(&mut self, at: Point) {
        let asked = self.question.is_some();
        if asked || self.is_cutting() || self.covered(at) || self.form.press(at).is_some() {
            self.press(at);
            return;
        }
        self.held = None;
        if self.zoom.target() > 1.0 {
            self.zoom_to(1.0, None);
        } else {
            let whole = self.whole_zoom();
            let zoom = if whole > 1.05 { whole } else { 2.0 };
            self.zoom_to(zoom, Some(at));
        }
    }

    fn release(&mut self) {
        if let Some(question) = self.asking() {
            question.release();
        }
        self.held = None;
        self.cutter.drop_it();
        self.gripped.set_target(0.0);
        self.form.release();
    }

    fn scroll(&mut self, turn: Turn) {
        if self.is_cutting() || self.question.is_some() {
            return;
        }
        let steps = match turn {
            Turn::Wheel(steps) => steps,
            Turn::Drag { by, .. } => by / PHOTO_STEP.1,
            Turn::Release { .. } => return,
        };
        let zoom = self.zoom.target() * PHOTO_STEP.0.powf(-steps);
        self.zoom_to(zoom, self.pointer);
    }

    fn key(&mut self, key: Key) {
        if let Some(question) = self.asking() {
            let answer = if key == Key::Close {
                Some(0)
            } else {
                question.key(key)
            };
            self.answer(answer);
            return;
        }
        if self.is_cutting() {
            match key {
                Key::Press => self.use_tool(Spot::Cut),
                Key::Close => self.stop_cutting(),
                _ => {}
            }
            return;
        }
        if !self.saving {
            self.whisper.hush();
        }
        match key {
            Key::Letter('r') => self.use_tool(Spot::TurnRight),
            Key::Letter('R' | 'l') => self.use_tool(Spot::TurnLeft),
            Key::Letter('f') => self.use_tool(Spot::Mirror),
            Key::Letter('c') => self.use_tool(Spot::Crop),
            Key::Control('z') => self.undo(),
            Key::Control('Z' | 'y') => self.redo(),
            Key::Control('s') => self.use_tool(Spot::Save),
            Key::Left | Key::Up | Key::PageUp | Key::Back => self.go(false),
            Key::Right | Key::Down | Key::PageDown | Key::Space | Key::Forward => self.go(true),
            Key::First => self.go_to(0),
            Key::Last => self.go_to(self.paths.len().saturating_sub(1)),
            Key::Letter('+' | '=') => self.zoom_to(self.zoom.target() * PHOTO_STEP.0, None),
            Key::Letter('-') => self.zoom_to(self.zoom.target() / PHOTO_STEP.0, None),
            Key::Letter('0') => self.zoom_to(1.0, None),
            Key::Letter('1') => self.zoom_to(self.whole_zoom(), None),
            Key::Close if self.zoom.target() > 1.0 => self.zoom_to(1.0, None),
            Key::Close if self.may_close() => self.closed = true,
            _ => {}
        }
    }

    fn woken(&mut self) {
        while let Some(print) = self.room.news() {
            self.receive(print);
        }
        while let Ok(saved) = self.heard.try_recv() {
            self.saved(saved);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };

    use super::*;
    use crate::{desk::Desk, image::Image};

    struct Album {
        desk: Desk<Photo>,
        folder: PathBuf,
    }

    impl Album {
        fn new(name: &str, start: &str) -> Self {
            let folder = std::env::temp_dir();
            let folder = folder.join(format!("euphony-photo-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            for (name, (width, height)) in [
                ("pic 2.png", (300, 200)),
                ("pic 10.png", (4000, 2000)),
                ("pic 1.png", (40, 80)),
            ] {
                let picture = Image {
                    pixels: vec![[20, 40, 200, 255]; width * height],
                    width,
                    height,
                };
                let file = fs::File::create(folder.join(name)).unwrap();
                crate::pngs::write(file, &picture, &[]).unwrap();
            }
            fs::write(folder.join("notes.txt"), "").unwrap();
            fs::write(folder.join("pic 3.png"), "spoiled").unwrap();
            let photo = Photo::new(Arc::new(|| {}), &folder.join(start));
            Self {
                desk: Desk::new(photo),
                folder,
            }
        }

        fn until(&mut self, reached: impl Fn(&Photo) -> bool) {
            let begun = Instant::now();
            loop {
                self.desk.app.woken();
                self.desk.rest();
                if reached(&self.desk.app) {
                    return;
                }
                assert!(begun.elapsed() < Duration::from_secs(20));
                thread::sleep(Duration::from_millis(5));
            }
        }

        fn sees(&mut self, name: &str, size: (u32, u32)) {
            self.until(|photo| photo.view.as_ref().is_some_and(|view| view.size == size));
            let path = &self.desk.app.paths[self.desk.app.at];
            assert_eq!(path.file_name().unwrap(), name);
        }
    }

    impl Drop for Album {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn the_pictures_of_a_folder_follow_each_other() {
        let mut album = Album::new("order", "pic 2.png");
        album.sees("pic 2.png", (300, 200));
        assert_eq!(album.desk.app.title().as_deref(), Some("pic 2.png"));
        assert_eq!(album.desk.app.paths.len(), 4);
        album.desk.keys(&[Key::Left]);
        album.sees("pic 1.png", (40, 80));
        album.desk.keys(&[Key::Left, Key::Right, Key::Right]);
        album.until(|photo| {
            photo
                .view
                .as_ref()
                .is_some_and(|view| view.picture.is_none())
        });
        album.desk.click((860.0 - EDGE - SIDE / 2.0, 280.0));
        album.sees("pic 10.png", (4000, 2000));
        album.desk.keys(&[Key::Right, Key::First]);
        album.sees("pic 1.png", (40, 80));
        assert!(!album.desk.app.closed());
        album.desk.keys(&[Key::Close]);
        assert!(album.desk.app.closed());
    }

    #[test]
    fn flipping_quickly_shows_the_pictures_on_the_way_and_ends_at_the_last() {
        let mut album = Album::new("flip", "pic 1.png");
        let first = quarters(&album.folder, "page 01.jpg");
        let large = album.folder.join("large.jpg");
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-i"])
            .args([&first])
            .args(["-vf", "scale=4000:2000"])
            .args([&large])
            .status();
        assert!(made.unwrap().success());
        for page in 1..=30 {
            fs::copy(&large, album.folder.join(format!("page {page:02}.jpg"))).unwrap();
        }
        fs::remove_file(large).unwrap();
        album.desk = Desk::new(Photo::new(Arc::new(|| {}), &first));
        album.sees("page 01.jpg", (4000, 2000));
        let from = album.desk.app.at;
        let mut passed = Vec::new();
        for _ in 0..29 {
            album.desk.app.key(Key::Right);
            for _ in 0..6 {
                album.desk.app.woken();
                album.desk.frame();
                thread::sleep(Duration::from_millis(7));
            }
            let seen = album.desk.app.seen.unwrap();
            if passed.last() != Some(&seen) {
                passed.push(seen);
            }
        }
        let begun = Instant::now();
        album.until(|photo| !photo.pending);
        println!("passed {passed:?}, then {:?}", begun.elapsed());
        assert!(passed.is_sorted() && passed.len() >= 2, "{passed:?}");
        assert_eq!(album.desk.app.seen, Some(from + 29));
        for key in [Key::Left, Key::Right, Key::Left] {
            album.desk.app.key(key);
            album.desk.app.woken();
        }
        album.until(|photo| !photo.pending && photo.seen == Some(from + 28));
    }

    #[test]
    fn zooming_keeps_the_place_under_the_pointer_and_loads_the_details() {
        let mut album = Album::new("zoom", "pic 10.png");
        album.sees("pic 10.png", (4000, 2000));
        let shown = |photo: &Photo| {
            let rest = photo.rest_of(photo.view.as_ref().unwrap()).unwrap();
            let middle = photo.size.0 / 2.0 + photo.pan[0].value;
            (300.0 - middle) / (rest[2] * photo.zoom.value)
        };
        let photo = &mut album.desk.app;
        photo.point(Some((300.0, 280.0)));
        let before = shown(photo);
        photo.scroll(Turn::Wheel(-3.0));
        for _ in 0..12 {
            album.desk.frame();
            assert!((shown(&album.desk.app) - before).abs() < 0.001);
        }
        album.until(|photo| photo.fine.is_some());
        let picture = &album.desk.app.fine.as_ref().unwrap().image;
        assert_eq!((picture.width, picture.height), (4000, 2000));
        let photo = &mut album.desk.app;
        photo.press((300.0, 280.0));
        photo.point(Some((9000.0, 280.0)));
        photo.release();
        let rest = photo.rest_of(photo.view.as_ref().unwrap()).unwrap();
        let edge = photo.size.0 / 2.0 + photo.pan[0].value - rest[2] * photo.zoom.value / 2.0;
        assert!(edge.abs() < 0.01);
        album.desk.keys(&[Key::Close]);
        let photo = &album.desk.app;
        assert!(photo.fine.is_none() && photo.zoom.value == 1.0 && !photo.closed());
        assert_eq!([photo.pan[0].value, photo.pan[1].value], [0.0, 0.0]);
    }

    #[test]
    fn a_small_picture_is_not_blown_up_and_an_empty_folder_says_so() {
        let mut album = Album::new("small", "pic 1.png");
        album.sees("pic 1.png", (40, 80));
        let photo = &album.desk.app;
        let rest = photo.rest_of(photo.view.as_ref().unwrap()).unwrap();
        assert_eq!((rest[2], rest[3]), (40.0, 80.0));
        let empty = album.folder.join("empty");
        fs::create_dir(&empty).unwrap();
        let mut desk = Desk::new(Photo::new(Arc::new(|| {}), &empty));
        desk.keys(&[Key::Right, Key::Letter('+')]);
        assert!(desk.app.paths.is_empty() && desk.app.settled());
    }

    fn corners(picture: &Picture) -> [u8; 4] {
        let Image {
            pixels,
            width,
            height,
        } = &picture.image;
        let at = |x: usize, y: usize| {
            let pixel = pixels[y * width + x];
            let [red, green, blue] = [2, 1, 0].map(|it| pixel[it] > 128);
            match (red, green, blue) {
                (true, true, _) => b'y',
                (true, ..) => b'r',
                (_, true, _) => b'g',
                (_, _, true) => b'b',
                _ => b'k',
            }
        };
        let (right, bottom) = (width - 3, height - 3);
        [at(2, 2), at(right, 2), at(2, bottom), at(right, bottom)]
    }

    fn quarters(folder: &Path, name: &str) -> PathBuf {
        let colors = [[220, 0, 0], [0, 220, 0], [0, 0, 220], [230, 230, 0]];
        let mut content = b"P6\n400 200\n255\n".to_vec();
        for at in 0..400 * 200 {
            let (x, y) = (at % 400 / 200, at / 400 / 100);
            content.extend(colors[y * 2 + x]);
        }
        let raw = folder.join("raw.ppm");
        fs::write(&raw, content).unwrap();
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-i"])
            .args([&raw, &folder.join(name)])
            .status();
        assert!(made.unwrap().success());
        fs::remove_file(raw).unwrap();
        folder.join(name)
    }

    fn shown(album: &Album) -> ([u8; 4], (u32, u32)) {
        let view = album.desk.app.view.as_ref().unwrap();
        (corners(view.picture.as_ref().unwrap()), view.size)
    }

    #[test]
    fn an_edited_picture_is_saved_beside_the_old_one() {
        let mut album = Album::new("edit", "pic 1.png");
        let folder = album.folder.clone();
        for name in ["quarters.jpg", "quarters.webp", "quarters.bmp"] {
            let path = quarters(&folder, name);
            let before = fs::read(&path).unwrap();
            album.desk = Desk::new(Photo::new(Arc::new(|| {}), &path));
            album.sees(name, (400, 200));
            assert_eq!(shown(&album).0, *b"rgby");
            album.desk.keys(&[Key::Letter('r')]);
            assert_eq!(shown(&album), (*b"bryg", (200, 400)));
            album.desk.keys(&[Key::Letter('f'), Key::Letter('c')]);
            let app = &album.desk.app;
            let [x, y, width, height] = app.frame_of(app.view.as_ref().unwrap()).unwrap();
            album.desk.app.press((x + width, y + 50.0));
            let half = Some((x + width / 2.0, y + 50.0));
            album.desk.app.point(half);
            album.desk.app.release();
            album.desk.rest();
            assert_eq!(album.desk.app.cutter.area[2], 0.5);
            assert!(height > 100.0);
            album.desk.keys(&[Key::Press]);
            assert_eq!(shown(&album), (*b"rrgg", (100, 400)));
            assert!(!album.desk.app.may_close());
            album.desk.rest();
            album.desk.keys(&[Key::Close]);
            assert!(!album.desk.app.closed());
            let [x, y, ..] = album.desk.app.form.frame(Spot::Save).unwrap();
            album.desk.click((x + 20.0, y + 10.0));
            album.until(|photo| !photo.saving && !photo.pending);
            let ending = name.split_once('.').unwrap().1.replace("bmp", "png");
            let copy = format!("quarters edited.{ending}");
            assert_eq!(album.desk.app.paths[album.desk.app.at], folder.join(copy));
            assert_eq!(shown(&album), (*b"rrgg", (100, 400)));
            assert!(album.desk.app.steps.is_empty() && album.desk.app.may_close());
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }

    #[test]
    fn edits_are_undone_and_nothing_jumps_on_the_way() {
        let mut album = Album::new("undo", "pic 1.png");
        let path = quarters(&album.folder, "quarters.png");
        album.desk = Desk::new(Photo::new(Arc::new(|| {}), &path));
        album.sees("quarters.png", (400, 200));
        album.desk.app.take(Step::Cut([0.5, 0.0, 0.5, 1.0]));
        let place = |app: &Photo| app.frame_of(app.view.as_ref().unwrap()).unwrap();
        let [x, _, width, _] = place(&album.desk.app);
        assert!((x - 430.0).abs() < 0.01 && (width - 200.0).abs() < 0.01);
        album.desk.rest();
        assert_eq!(shown(&album), (*b"ggyy", (200, 200)));
        let [x, _, width, _] = place(&album.desk.app);
        assert_eq!((x, width), (330.0, 200.0));
        album.desk.app.undo();
        let [x, _, width, _] = place(&album.desk.app);
        assert!((x - 130.0).abs() < 0.01 && (width - 400.0).abs() < 0.01);
        album.desk.rest();
        assert_eq!(shown(&album), (*b"rgby", (400, 200)));
        album.desk.keys(&[Key::Control('Z')]);
        assert_eq!(shown(&album).1, (200, 200));
        album.desk.keys(&[Key::Control('z')]);
        for key in ['r', 'f', 'r', 'R', 'f', 'f', 'l'] {
            album.desk.app.key(Key::Letter(key));
            for _ in 0..5 {
                album.desk.frame();
            }
        }
        album.desk.rest();
        for _ in 0..7 {
            album.desk.app.undo();
            album.desk.frame();
        }
        album.desk.rest();
        assert_eq!(shown(&album), (*b"rgby", (400, 200)));
        assert!(album.desk.app.other.is_none() && album.desk.app.may_close());
        assert!(album.desk.app.view.as_ref().unwrap().first.is_none());
    }

    #[test]
    fn leaving_an_edited_picture_asks_first() {
        let mut album = Album::new("leave", "pic 2.png");
        album.sees("pic 2.png", (300, 200));
        album.desk.keys(&[Key::Letter('r'), Key::Right]);
        assert!(album.desk.app.question.is_some());
        assert_eq!(album.desk.app.at, 1);
        album.desk.keys(&[Key::Press]);
        album.sees("pic 3.png", (0, 0));
        assert!(album.folder.join("pic 2 edited.png").exists());
        assert!(!album.folder.join("pic 2 edited 2.png").exists());
        album.desk.keys(&[Key::Letter('r')]);
        assert!(album.desk.app.steps.is_empty());
        album.desk.keys(&[Key::Close]);
        assert!(album.desk.app.closed());
    }

    #[test]
    fn pictures_and_words_are_told_apart() {
        let album = Album::new("kinds", "pic 1.png");
        let folder = &album.folder;
        fs::copy(folder.join("pic 1.png"), folder.join("no ending")).unwrap();
        fs::write(folder.join("empty"), "").unwrap();
        for name in ["", "pic 3.png", "no ending", "gone.SVG", "gone.heic"] {
            assert!(shows(&folder.join(name)), "{name}");
        }
        for name in ["notes.txt", "empty", "gone.md", "gone"] {
            assert!(!shows(&folder.join(name)), "{name}");
        }
    }
}
