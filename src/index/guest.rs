use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use cosmic_text::Weight;

use super::{Index, Spot, change::called};
use crate::{
    app::Point,
    clip::Load,
    drag::{Grab, Token, Visit, Way, Wish},
    folder::Shape,
    hands::Deed,
    image::Picture,
    leaf::{Face, Leaf, radius},
    rooms::{drive_of, mounts},
    sheet::{Frame, Sheet},
    spring::Spring,
    symbols::Scale,
    text::{Align, Text},
    theme::theme,
    widgets::{Icon, circle, holds, icon_sized, lift, outline, style},
};

const MARGIN: f32 = 18.0;
const BESIDE: (f32, f32) = (12.0, 14.0);
const CHIP: f32 = 36.0;
const CHIP_ROUND: f32 = 10.0;
const PICTURE: f32 = 22.0;
const PAD: f32 = 9.0;
const NAME_ROOM: f32 = 220.0;
const PILE: [(f32, f32); 2] = [(8.0, 0.55), (4.0, 0.8)];
const BADGE: f32 = 8.5;
const EDGE_ZONE: f32 = 34.0;
const EDGE_SPEED: f32 = 900.0;
const LIGHT: (f32, f32) = (0.14, 0.85);
const HERE: (f32, f32) = (6.0, 0.35);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Goal {
    Item,
    Room,
    Crumb,
    Here,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Aim {
    goal: Goal,
    folder: PathBuf,
}

struct Light {
    aim: Aim,
    shown: Spring,
}

#[derive(Default)]
enum Bags {
    #[default]
    Closed,
    Strange,
    Files(Vec<PathBuf>),
}

#[derive(Default)]
pub(super) struct Guests {
    visit: Option<Visit>,
    bags: Bags,
    mounts: Vec<PathBuf>,
    aim: Option<Aim>,
    judged: Option<(Option<Aim>, bool)>,
    wish: Option<Wish>,
    lights: Vec<Light>,
    pub grab: Option<Grab>,
    pub pressed: Option<(OsString, bool)>,
}

struct Chip {
    picture: Option<Picture>,
    words: String,
    width: f32,
    many: bool,
    copies: Spring,
}

impl Guests {
    pub fn step(&mut self, elapsed: f32) {
        for light in &mut self.lights {
            light.shown.step(elapsed);
        }
        self.lights.retain(|light| !light.shown.rests_at(false));
    }

    pub fn settled(&self) -> bool {
        self.lights.iter().all(|light| light.shown.settled())
    }

    fn shine(&mut self) {
        let aim = self.aim.as_ref().filter(|_| self.wish.is_some());
        let known = matches!(self.bags, Bags::Files(_));
        let aim = aim.filter(|_| known).cloned();
        for light in &mut self.lights {
            let is = aim.as_ref() == Some(&light.aim);
            light.shown.set_target(f32::from(is));
        }
        if let Some(aim) = aim.filter(|aim| self.lights.iter().all(|light| light.aim != *aim)) {
            let mut shown = Spring::default();
            shown.set_target(1.0);
            self.lights.push(Light { aim, shown });
        }
    }
}

impl Token for Chip {
    fn head_to(&mut self, way: Option<Way>) {
        self.copies.set_target(f32::from(way == Some(Way::Copy)));
    }

    fn step(&mut self, elapsed: f32) {
        self.copies.step(elapsed);
    }

    fn settled(&self) -> bool {
        self.copies.settled()
    }

    fn draw(&self, sheet: &mut Sheet) {
        let frame = [MARGIN, MARGIN, self.width, CHIP];
        let [x, y, width, height] = frame;
        for (aside, shown) in PILE.into_iter().filter(|_| self.many) {
            let behind = [x + aside, y + aside, width - aside, height];
            lift(sheet, behind, CHIP_ROUND, shown);
        }
        lift(sheet, frame, CHIP_ROUND, 1.0);
        let middle = y + height / 2.0;
        if let Some(picture) = &self.picture {
            let (across, down) = (picture.image.width as f32, picture.image.height as f32);
            let left = x + PAD + (PICTURE - across) / 2.0;
            let place = [left.round(), (middle - down / 2.0).round(), across, down];
            sheet.picture(picture, place, 3.0, 1.0);
        }
        let look = style(13.0, Weight::MEDIUM, theme().text, Align::Start);
        let at = (x + PAD * 2.0 + PICTURE, middle);
        sheet.text_within(&self.words, at, look, NAME_ROOM, 1.0);
        let copies = self.copies.value.clamp(0.0, 1.0);
        if copies > 0.0 {
            let at = (x + width - 3.0, y + 3.0);
            let size = 0.6 + 0.4 * copies;
            sheet.path(circle(at, BADGE * size), None, theme().accent, copies);
            let ink = (theme().on_accent, copies);
            icon_sized(sheet, Icon::Plus, at, 0.62 * size, ink);
        }
    }
}

impl Index {
    pub(super) fn lift_files(&mut self, text: &mut Text) {
        let grabbed = self.leaf.as_mut().is_some_and(Leaf::take_grab);
        let Some(leaf) = self
            .leaf
            .as_ref()
            .filter(|_| grabbed && self.pick.is_none())
        else {
            return;
        };
        let picked = leaf.picked();
        let lead = leaf.chosen.filter(|item| leaf.items[*item].picked);
        let Some(lead) = lead.or(picked.first().copied()) else {
            return;
        };
        let item = &leaf.items[lead];
        let picture = match &item.face {
            Face::Thumb(thumb) => Some(&thumb.small),
            _ => self.symbols.get(item.family, Scale::Row),
        };
        let paths = self.picked_paths();
        let words = match paths.as_slice() {
            [_] => item.entry.words().into_owned(),
            _ => called(&paths),
        };
        let look = style(13.0, Weight::MEDIUM, [0; 4], Align::Start);
        let name = text.width(&words, look).min(NAME_ROOM);
        let many = paths.len() > 1;
        let chip = Chip {
            picture: picture.cloned(),
            words,
            width: (PAD * 3.5 + PICTURE + name).ceil(),
            many,
            copies: Spring::default(),
        };
        let size = [chip.width, CHIP].map(|side| (side + MARGIN * 2.0) as u32);
        self.guests.pressed = None;
        self.guests.grab = Some(Grab {
            pieces: Load { paths, cut: false }.carried(),
            size: (size[0], size[1]),
            offset: (
                (BESIDE.0 - MARGIN).round() as i32,
                (BESIDE.1 - MARGIN).round() as i32,
            ),
            token: Box::new(chip),
        });
    }

    pub(super) fn guest_at(&mut self, visit: Option<Visit>) {
        if visit.is_some() && self.guests.visit.is_none() {
            self.guests.mounts = mounts();
        }
        if visit.is_none() {
            self.guests.bags = Bags::Closed;
        }
        self.guests.visit = visit;
        let near = visit.and_then(|visit| self.on_stage(visit.at));
        let [_, _, _, height] = self.stage();
        let speed = near.map_or(0.0, |(_, y)| {
            let share = |depth: f32| (1.0 - depth / EDGE_ZONE).clamp(0.0, 1.0);
            (share(height - y) - share(y)) * EDGE_SPEED
        });
        if let Some(leaf) = &mut self.leaf {
            leaf.lean(speed);
        }
        self.guests.judged = None;
        self.aim_guest();
    }

    pub(super) fn open_bags(&mut self, load: Option<Load>) {
        self.guests.bags = load.map_or(Bags::Strange, |load| Bags::Files(load.paths));
        self.guests.judged = None;
        self.aim_guest();
    }

    pub(super) fn aim_guest(&mut self) {
        let covered = self.peek.is_some() || self.changes.covers() || self.pick.is_some();
        let visit = self.guests.visit.filter(|_| !covered);
        let aim = visit.and_then(|visit| self.aim_at(visit.at));
        let judged = (aim, self.held.control);
        if self.guests.judged.as_ref() == Some(&judged) {
            return;
        }
        self.guests.wish = judged.0.as_ref().and_then(|aim| self.judge(&aim.folder));
        self.guests.aim.clone_from(&judged.0);
        self.guests.judged = Some(judged);
        self.guests.shine();
    }

    fn aim_at(&self, at: Point) -> Option<Aim> {
        let under = |spot| self.form.frame(spot).is_some_and(|frame| holds(frame, at));
        let aim = |goal, folder: &Path| {
            let folder = folder.into();
            Some(Aim { goal, folder })
        };
        let mut rooms = self.rooms.iter().enumerate();
        if let Some((_, room)) = rooms.find(|(index, _)| under(Spot::Room(*index))) {
            return aim(Goal::Room, &room.path);
        }
        let mut crumbs = self.crumbs.iter().enumerate();
        if let Some((_, crumb)) = crumbs.find(|(index, _)| under(Spot::Crumb(*index))) {
            return aim(Goal::Crumb, &crumb.folder);
        }
        let leaf = self.leaf.as_ref()?;
        let item = leaf.under(self.on_stage(at)?);
        let entry = item.map(|item| &leaf.items[item].entry);
        match entry.filter(|entry| entry.shape == Shape::Folder) {
            Some(entry) => aim(Goal::Item, &leaf.folder.join(&entry.name)),
            None => aim(Goal::Here, &leaf.folder),
        }
    }

    fn judge(&self, folder: &Path) -> Option<Wish> {
        let visit = self.guests.visit?;
        let paths = match &self.guests.bags {
            Bags::Files(paths) => paths,
            Bags::Strange => return None,
            Bags::Closed => {
                let way = if visit.own { Way::Move } else { Way::Copy };
                return Some(Wish::open(way));
            }
        };
        let homes = || paths.iter().filter_map(|path| path.parent());
        let trash = self.changes.hands.trash();
        if trash.shows(folder) {
            let fits = visit.moves && trash.is_files(folder);
            let fits = fits && !homes().any(|home| trash.shows(home));
            return fits.then_some(Wish::firm(Way::Move));
        }
        if paths.iter().any(|path| folder.starts_with(path)) {
            return None;
        }
        if homes().all(|home| home == folder) {
            return self.held.control.then_some(Wish::firm(Way::Copy));
        }
        if !visit.moves {
            return Some(Wish::firm(Way::Copy));
        }
        let drive = |path| drive_of(&self.guests.mounts, path);
        let near = visit.own && homes().all(|home| drive(home) == drive(folder));
        Some(Wish::open(if near { Way::Move } else { Way::Copy }))
    }

    pub(super) fn wish_for_guest(&self) -> Option<Wish> {
        self.guests.wish
    }

    pub(super) fn take_in(&mut self, way: Way) {
        let bags = std::mem::take(&mut self.guests.bags);
        let (Some(aim), Bags::Files(paths)) = (self.guests.aim.take(), bags) else {
            return;
        };
        self.notice.hush();
        self.changes.forget();
        let folder = aim.folder;
        if let Some(leaf) = &mut self.leaf {
            let item = folder.file_name().and_then(|name| leaf.find(name));
            if let Some(item) = item.filter(|_| aim.goal == Goal::Item) {
                leaf.beat(item);
            }
        }
        let deed = if self.changes.hands.trash().shows(&folder) {
            let here = |path: &PathBuf| {
                let leaf = self.leaf.as_ref();
                leaf.is_some_and(|leaf| path.parent() == Some(&leaf.folder))
            };
            if paths.iter().any(here)
                && let Some(leaf) = &mut self.leaf
            {
                leaf.step_aside();
            }
            Deed::Discard(paths)
        } else if way == Way::Copy {
            Deed::Copy(paths, folder)
        } else {
            Deed::Move(paths, folder)
        };
        self.changes.hands.work(deed);
    }

    fn light_frame(&self, aim: &Aim, stage: Frame) -> Option<(Frame, f32)> {
        let corner = theme().corners.min(8.0);
        let folder = &aim.folder;
        match aim.goal {
            Goal::Room => {
                let room = self.rooms.iter().position(|room| room.path == *folder)?;
                Some((self.form.frame(Spot::Room(room))?, corner))
            }
            Goal::Crumb => {
                let mut crumbs = self.crumbs.iter();
                let crumb = crumbs.position(|crumb| crumb.folder == *folder)?;
                Some((self.form.frame(Spot::Crumb(crumb))?, 6.0))
            }
            Goal::Here => {
                let leaf = self.leaf.as_ref()?;
                let [x, y, width, height] = stage;
                let (inset, twice) = (HERE.0, HERE.0 * 2.0);
                let frame = [x + inset, y, width - twice, height - inset];
                (leaf.folder == *folder).then_some((frame, theme().corners))
            }
            Goal::Item => {
                let leaf = self.leaf.as_ref()?;
                let inside = folder.parent() == Some(&leaf.folder);
                let item = leaf.find(folder.file_name().filter(|_| inside)?)?;
                let [x, y, width, height] = leaf.frame_of(item)?;
                let round = radius(self.view.value.clamp(0.0, 1.0));
                Some(([x + stage[0], y + stage[1], width, height], round))
            }
        }
    }

    pub(super) fn draw_lights(&self, sheet: &mut Sheet, stage: Frame) {
        let accent = theme().accent;
        for Light { aim, shown } in &self.guests.lights {
            let Some((frame, round)) = self.light_frame(aim, stage) else {
                continue;
            };
            let shown = shown.value.clamp(0.0, 1.0);
            let draw = |sheet: &mut Sheet| {
                let edge = outline(frame, round);
                if aim.goal == Goal::Here {
                    return sheet.path(edge, Some(1.5), accent, HERE.1 * shown);
                }
                sheet.panel(frame, round, accent, LIGHT.0 * shown);
                sheet.path(edge, Some(1.5), accent, LIGHT.1 * shown);
            };
            if matches!(aim.goal, Goal::Item | Goal::Here) {
                sheet.within(stage, draw);
            } else {
                draw(sheet);
            }
        }
    }
}
