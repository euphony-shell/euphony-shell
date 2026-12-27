use std::{collections::HashSet, path::PathBuf};

use tiny_skia::PathBuilder;

use super::{Id, Palette, Step, TILE_RADIUS, draw_ring, grid::Grid};
use crate::{
    book::{PAD, Sketch},
    config::Rgba,
    form::{Kind, Place},
    image::Picture,
    pictures::{self, Heard, Pictures},
    sheet::{Frame, Sheet},
    spring::Spring,
    theme::theme,
    wallpaper,
};

const NONE: &str = "None";
const HINT: &str = "Choose opens Index, where you pick a picture from any folder. \
                    What you pick stays here.";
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
    pub file: PathBuf,
    pub size: (u32, u32),
    pub worn: Option<PathBuf>,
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
            name: name.to_string_lossy().into_owned(),
            path,
            picture: None,
            seen: Spring::default(),
        }
    }
}

impl Walls {
    pub fn new(pictures: Pictures, file: PathBuf) -> Self {
        Self {
            pictures,
            worn: wallpaper::source_of(&file),
            file,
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
        self.kept = pictures::kept(&self.file).unwrap_or_else(|| {
            let worn = Vec::from_iter(self.worn.clone());
            for picture in &worn {
                let _ = pictures::keep(&self.file, picture);
            }
            worn
        });
        let known = self.list.iter().filter(|wall| wall.picture.is_some());
        let known: HashSet<PathBuf> = known.map(|wall| wall.path.clone()).collect();
        let (kept, worn) = (self.kept.clone(), self.worn.clone());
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
        [(Id::Wall(0), f32::from(self.worn.is_none()))]
            .into_iter()
            .chain(walls)
    }

    fn wears(&self, wall: &Wall) -> bool {
        self.worn.as_ref() == Some(&wall.path)
    }

    pub fn lets_go(&self, index: usize) -> bool {
        let wall = index.checked_sub(1).and_then(|index| self.list.get(index));
        wall.is_some_and(|wall| !self.wears(wall))
    }

    pub fn step(&mut self, elapsed: f32) -> bool {
        for wall in &mut self.list {
            wall.seen.step(elapsed);
        }
        self.shown.step(elapsed);
        let unpacked = self.unpack();
        let growing = !self.growth.settled();
        self.growth.step_pixels(elapsed);
        growing || unpacked
    }

    pub fn settled(&self) -> bool {
        self.growth.settled()
            && self.shown.settled()
            && self.list.iter().all(|wall| wall.seen.settled())
    }

    pub fn sketch(&mut self, sketch: &mut Sketch<Id>) {
        sketch.card(|sketch| {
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
        let (name, ground) = match wall {
            Some(wall) => (wall.name.as_str(), under),
            None => (NONE, theme.backdrop),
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

impl Palette {
    pub(super) fn pick_wall(&mut self) {
        let walls = &mut self.walls;
        let latest = walls.kept.iter().find_map(|kept| kept.parent());
        let latest = latest.filter(|folder| folder.is_dir()).map(PathBuf::from);
        let opened = walls.pictures.pick(latest.as_deref());
        self.told("Not opened", opened);
    }

    pub(super) fn keep_wall(&mut self, picture: PathBuf) {
        let kept = pictures::keep(&self.walls.file, &picture);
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
            let done = pictures::let_go(&self.walls.file, &picture);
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
        if wall != self.walls.worn {
            self.remember(Step::Wall(self.walls.worn.clone()));
            self.gesture = None;
            self.wear_wall(wall);
        }
    }

    pub(super) fn wear_wall(&mut self, wall: Option<PathBuf>) {
        let walls = &mut self.walls;
        walls.pictures.hang(wall.clone(), walls.size, &walls.file);
        walls.worn = wall;
        self.refresh();
    }

    pub(super) fn hear_walls(&mut self) {
        while let Some(heard) = self.walls.pictures.news(&self.walls.file) {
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
                    walls.worn = wallpaper::source_of(&walls.file);
                    self.told("Not used", done);
                    self.refresh();
                }
            }
        }
    }

    pub(super) fn check_wall(&mut self) {
        if !self.walls.pictures.is_busy() {
            self.walls.worn = wallpaper::source_of(&self.walls.file);
            let kept = pictures::kept(&self.walls.file);
            let changed = kept.is_some_and(|kept| kept != self.walls.kept);
            if self.walls.looked && changed {
                self.walls.browse();
            }
            self.refresh();
        }
    }
}
