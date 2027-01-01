use std::{collections::HashSet, path::PathBuf};

use tiny_skia::PathBuilder;

use super::{Id, Palette, Step, TILE_RADIUS, draw_ring, grid::Grid};
use crate::{
    book::{PAD, Sketch},
    config::Rgba,
    form::{Kind, Place},
    image::Picture,
    paths::shown,
    pictures::{self, Heard, Pictures},
    sheet::{Frame, Sheet},
    spring::Spring,
    theme::theme,
    wallpaper,
};

const NONE: [&str; 2] = ["None", "Same as desktop"];
const PLACES: [&str; 2] = ["Desktop", "Lock and login"];
const DESKTOP: usize = 0;
const LOCK: usize = 1;
const FOLLOWS: &str = "The lock follows the desktop until it has a picture of its own.";
const HINT: &str = "Choose opens Index, where you pick a picture from any folder. \
                    What you pick stays here.";
const SWAYS: &str = "The picture leans a little toward where you point.";
const CROSS: f32 = 22.0;
const HIDDEN: f32 = 0.02;

pub(super) struct Wall {
    path: PathBuf,
    name: String,
    picture: Option<Picture>,
    seen: Spring,
}

pub(super) struct Walls {
    pub pictures: Pictures,
    pub files: [PathBuf; 2],
    pub place: usize,
    pub size: (u32, u32),
    worn: [Option<PathBuf>; 2],
    turned: Spring,
    list: Vec<Wall>,
    kept: Vec<PathBuf>,
    coming: Option<Vec<PathBuf>>,
    early: Vec<(PathBuf, Picture)>,
    looked: bool,
    growth: Spring,
    shown: Spring,
}

impl Wall {
    fn new(path: PathBuf) -> Self {
        let name = path.file_stem().unwrap_or_default();
        Self {
            name: shown(name).into_owned(),
            path,
            picture: None,
            seen: Spring::default(),
        }
    }
}

impl Walls {
    pub fn new(pictures: Pictures, files: [PathBuf; 2]) -> Self {
        Self {
            pictures,
            worn: sources(&files),
            files,
            place: DESKTOP,
            turned: Spring::default(),
            size: wallpaper::size_for(std::iter::empty()),
            list: Vec::new(),
            kept: Vec::new(),
            coming: None,
            early: Vec::new(),
            looked: false,
            growth: Spring::default(),
            shown: Spring::default(),
        }
    }

    pub fn look(&mut self) {
        if !self.looked {
            self.browse();
        }
    }

    fn browse(&mut self) {
        self.looked = true;
        self.kept = pictures::kept(&self.files[DESKTOP]).unwrap_or_else(|| {
            let worn = Vec::from_iter(self.worn.iter().flatten().cloned());
            for picture in &worn {
                let _ = pictures::keep(&self.files[DESKTOP], picture);
            }
            worn
        });
        let known = self.list.iter().filter(|wall| wall.picture.is_some());
        let known: HashSet<PathBuf> = known.map(|wall| wall.path.clone()).collect();
        let worn = self.worn.iter().flatten().cloned().collect();
        let kept = self.kept.clone();
        self.pictures.look(kept, worn, known);
    }

    fn receive(&mut self, paths: Vec<PathBuf>) {
        let same = self.list.iter().map(|wall| &wall.path).eq(&paths);
        if same && self.shown.value > 0.0 {
            self.coming = None;
            self.shown.set_target(1.0);
        } else {
            self.coming = Some(paths);
            self.shown.set_target(0.0);
        }
    }

    fn unpack(&mut self) -> bool {
        if self.shown.value > HIDDEN {
            return false;
        }
        let Some(paths) = self.coming.take() else {
            return false;
        };
        let mut before = std::mem::take(&mut self.list);
        self.list = paths
            .into_iter()
            .map(
                |path| match before.iter().position(|wall| wall.path == path) {
                    Some(index) => before.swap_remove(index),
                    None => Wall::new(path),
                },
            )
            .collect();
        for (path, picture) in std::mem::take(&mut self.early) {
            if let Some(wall) = self.list.iter_mut().find(|wall| wall.path == path) {
                wall.picture = Some(picture);
                wall.seen.set_target(1.0);
            }
        }
        self.shown.set_target(1.0);
        true
    }

    pub fn path(&self, index: usize) -> Option<PathBuf> {
        let index = index.checked_sub(1)?;
        self.list.get(index).map(|wall| wall.path.clone())
    }

    pub fn values(&self) -> impl Iterator<Item = (Id, f32)> {
        let walls = self.list.iter().enumerate();
        let walls = walls.map(|(index, wall)| (Id::Wall(index + 1), f32::from(self.wears(wall))));
        [
            (Id::Place, self.place as f32),
            (Id::Wall(0), f32::from(self.worn[self.place].is_none())),
        ]
        .into_iter()
        .chain(walls)
    }

    fn wears(&self, wall: &Wall) -> bool {
        self.worn[self.place].as_ref() == Some(&wall.path)
    }

    pub fn turn_to(&mut self, place: usize) {
        self.place = place;
        self.turned.set_target(place as f32);
    }

    pub fn lets_go(&self, index: usize) -> bool {
        let wall = index.checked_sub(1).and_then(|index| self.list.get(index));
        wall.is_some_and(|wall| !self.worn.iter().flatten().any(|worn| *worn == wall.path))
    }

    pub fn step(&mut self, elapsed: f32) -> bool {
        for wall in &mut self.list {
            wall.seen.step(elapsed);
        }
        self.shown.step(elapsed);
        self.turned.step(elapsed);
        let unpacked = self.unpack();
        let growing = !self.growth.settled();
        self.growth.step_pixels(elapsed);
        growing || unpacked
    }

    pub fn settled(&self) -> bool {
        self.growth.settled()
            && self.shown.settled()
            && self.turned.settled()
            && self.list.iter().all(|wall| wall.seen.settled())
    }

    pub fn sketch(&mut self, sketch: &mut Sketch<Id>) {
        sketch.card(|sketch| {
            sketch.setting(Id::Place, Kind::Choice(&PLACES), "Picture for", FOLLOWS);
            sketch.rule();
            sketch.setting(Id::Sway, Kind::Switch, "Move with the pointer", SWAYS);
            sketch.rule();
            sketch.offer(HINT, Id::Choose, "Choose");
            let grid = Grid::new(sketch.inside());
            let corner = (sketch.left + PAD, sketch.y);
            for index in 0..=self.list.len() {
                let place = grid.place(corner, grid.slot(index));
                sketch.control(Id::Wall(index), Kind::Drawn, place);
                if index > 0 {
                    let [x, y, width, _] = place.frame;
                    let cross = [x + width - CROSS - 6.0, y + 6.0, CROSS, CROSS];
                    let place = Place::new(cross, CROSS / 2.0);
                    sketch.control(Id::LetGo(index), Kind::Drawn, place);
                }
            }
            let height = grid.height(self.list.len() + 1);
            if self.growth.value == 0.0 || self.growth.target() != height && self.shown.settled() {
                self.growth.jump(height);
            } else {
                self.growth.set_target(height);
            }
            sketch.y += self.growth.value - PAD;
        });
    }

    pub fn draw(
        &self,
        sheet: &mut Sheet,
        index: usize,
        frame: Frame,
        look: (f32, f32),
        under: Rgba,
    ) {
        let theme = theme();
        let wall = index.checked_sub(1).map(|index| &self.list[index]);
        let before = sheet.opacity;
        sheet.opacity *= self.shown.value.clamp(0.0, 1.0);
        let turned = self.turned.value.clamp(0.0, 1.0);
        let (name, ground) = match wall {
            Some(wall) => (wall.name.as_str(), under),
            None => {
                sheet.opacity *= (turned * 2.0 - 1.0).abs();
                (NONE[usize::from(turned > 0.5)], theme.backdrop)
            }
        };
        let grown = 2.0 * look.0;
        let [x, y, width, height] = frame;
        let large = [
            x - grown,
            y - grown,
            width + grown * 2.0,
            height + grown * 2.0,
        ];
        sheet.panel(large, TILE_RADIUS, ground, 1.0);
        let wall = match wall {
            None if turned > 0.5 => {
                let desktop = self.worn[DESKTOP].as_ref();
                self.list.iter().find(|wall| Some(&wall.path) == desktop)
            }
            wall => wall,
        };
        if let Some((picture, wall)) = wall.and_then(|wall| Some((wall.picture.as_ref()?, wall))) {
            sheet.picture(picture, large, TILE_RADIUS, wall.seen.value.clamp(0.0, 1.0));
        }
        draw_ring(sheet, frame, name, theme.backdrop, look);
        sheet.opacity = before;
    }

    pub fn draw_cross(&self, sheet: &mut Sheet, frame: Frame, (shown, heat): (f32, f32)) {
        let theme = theme();
        let shown = shown.clamp(0.0, 1.0) * self.shown.value.clamp(0.0, 1.0);
        let [x, y, width, height] = frame;
        sheet.panel(
            frame,
            height / 2.0,
            theme.backdrop,
            (0.7 + 0.3 * heat) * shown,
        );
        let (x, y, arm) = (x + width / 2.0, y + height / 2.0, 3.6);
        for way in [-arm, arm] {
            let mut path = PathBuilder::new();
            path.move_to(x - arm, y - way);
            path.line_to(x + arm, y + way);
            sheet.path(path.finish(), Some(1.8), theme.text, shown);
        }
    }
}

fn sources(files: &[PathBuf; 2]) -> [Option<PathBuf>; 2] {
    [DESKTOP, LOCK].map(|place| wallpaper::source_of(&files[place]))
}

impl Palette {
    pub(super) fn pick_wall(&mut self) {
        let walls = &mut self.walls;
        let latest = walls.kept.iter().find_map(|kept| kept.parent());
        let latest = latest.filter(|folder| folder.is_dir()).map(PathBuf::from);
        let opened = walls.pictures.pick(latest.as_deref());
        self.told("Not opened", opened);
    }

    pub(super) fn keep_wall(&mut self, picture: PathBuf) {
        let kept = pictures::keep(&self.walls.files[DESKTOP], &picture);
        let done = kept.is_ok();
        self.told("Not kept", kept);
        if done {
            self.wear_other(Some(picture));
            self.walls.browse();
        }
    }

    pub(super) fn let_go_of_wall(&mut self, index: usize) {
        if self.walls.coming.is_none()
            && self.walls.lets_go(index)
            && let Some(picture) = self.walls.path(index)
        {
            let done = pictures::let_go(&self.walls.files[DESKTOP], &picture);
            self.told("Not removed", done);
            self.walls.browse();
        }
    }

    pub(super) fn choose_wall(&mut self, index: usize) {
        if self.walls.coming.is_some() {
            return self.refresh();
        }
        self.wear_other(self.walls.path(index));
    }

    fn wear_other(&mut self, wall: Option<PathBuf>) {
        let place = self.walls.place;
        if wall != self.walls.worn[place] {
            self.remember(Step::Wall(place, self.walls.worn[place].clone()));
            self.gesture = None;
            self.wear_wall(place, wall);
        }
    }

    pub(super) fn wear_wall(&mut self, place: usize, wall: Option<PathBuf>) {
        let walls = &mut self.walls;
        walls.turn_to(place);
        let file = &walls.files[place];
        walls.pictures.hang(wall.clone(), walls.size, file);
        walls.worn[place] = wall;
        self.refresh();
    }

    pub(super) fn hear_walls(&mut self) {
        while let Some(heard) = self.walls.pictures.news() {
            let walls = &mut self.walls;
            match heard {
                Heard::Shelf(paths) => {
                    walls.receive(paths);
                    if walls.unpack() {
                        self.book.spoil();
                    }
                }
                Heard::Tile(path, picture) => {
                    let list = &mut walls.list;
                    if let Some(wall) = list.iter_mut().find(|wall| wall.path == path) {
                        wall.picture = Some(picture);
                        wall.seen.set_target(1.0);
                    } else {
                        walls.early.push((path, picture));
                    }
                }
                Heard::Picked(picture) => {
                    if let Some(picture) = picture {
                        self.keep_wall(picture);
                    }
                }
                Heard::Hung(done) => {
                    walls.worn = sources(&walls.files);
                    self.told("Not used", done);
                    self.refresh();
                }
            }
        }
    }

    pub(super) fn check_wall(&mut self) {
        if !self.walls.pictures.is_busy() {
            self.walls.worn = sources(&self.walls.files);
            let kept = pictures::kept(&self.walls.files[DESKTOP]);
            let changed = kept.is_some_and(|kept| kept != self.walls.kept);
            if self.walls.looked && changed {
                self.walls.browse();
            }
            self.refresh();
        }
    }
}
