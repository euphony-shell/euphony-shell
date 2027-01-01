use cosmic_text::Weight;

use crate::{
    app::{Key, Point, Screen},
    config::Rgba,
    places::{Area, from_the_corner, is_built_in, main_screen, settle},
    settings::Layout,
    sheet::{Frame, Sheet},
    spring::{Glider, Spring},
    text::Align,
    theme::{shade, theme},
    widgets::{outline, style},
};

const SCALE: f32 = 0.11;
const PADDING: f32 = 26.0;
const PULL: f32 = 10.0;
const TILE_RADIUS: f32 = 9.0;
const LIFT: f32 = 3.0;
const STARS: u32 = 26;

struct Tile {
    key: u32,
    name: String,
    title: String,
    detail: String,
    area: Area,
    edges: Glider,
    presence: Spring,
    lift: Spring,
    here: bool,
}

struct Held {
    key: u32,
    grip: Point,
    areas: Vec<(u32, Area)>,
}

#[derive(Default, Clone, Copy)]
struct Fit {
    scale: f32,
    x: f32,
    y: f32,
}

#[derive(Default)]
pub struct Stage {
    frame: Frame,
    tiles: Vec<Tile>,
    born: u32,
    fit: Fit,
    held: Option<Held>,
    landing: Glider,
    landing_shown: Spring,
    past: Vec<Layout>,
}

impl Fit {
    fn new(areas: &[Area], [x, y, width, height]: Frame) -> Self {
        let right = areas.iter().map(Area::right).max().unwrap_or(1) as f32;
        let bottom = areas.iter().map(Area::bottom).max().unwrap_or(1) as f32;
        let scale = SCALE
            .min((width - PADDING * 2.0) / right)
            .min((height - PADDING * 2.0) / bottom)
            .max(0.01);
        Self {
            scale,
            x: x + (width - right * scale) / 2.0,
            y: y + (height - bottom * scale) / 2.0,
        }
    }

    fn frame(&self, area: Area) -> Frame {
        [
            self.x + area.x as f32 * self.scale,
            self.y + area.y as f32 * self.scale,
            area.width as f32 * self.scale,
            area.height as f32 * self.scale,
        ]
    }

    fn place(&self, (x, y): Point) -> (i32, i32) {
        (
            ((x - self.x) / self.scale).round() as i32,
            ((y - self.y) / self.scale).round() as i32,
        )
    }

    fn pull(&self) -> i32 {
        (PULL / self.scale) as i32
    }
}

pub(crate) fn title(name: &str) -> &str {
    if is_built_in(name) {
        return "Laptop";
    }
    name.split_once('-').map_or(name, |(kind, _)| kind)
}

impl Stage {
    pub fn resize(&mut self, frame: Frame) {
        self.frame = frame;
        self.held = None;
        self.landing_shown.jump(0.0);
        self.fit = Fit::new(&self.areas(), frame);
        for tile in &mut self.tiles {
            tile.edges.jump(self.fit.frame(tile.area));
        }
    }

    pub fn update(&mut self, screens: &[Screen]) {
        let areas: Vec<Area> = screens.iter().map(|screen| screen.area).collect();
        let areas = from_the_corner(&areas);
        let same = self.here().count() == screens.len()
            && screens.iter().zip(&areas).all(|(screen, area)| {
                self.here()
                    .any(|tile| tile.name == screen.name && tile.area == *area)
            });
        if same {
            return;
        }
        let known = |name: &str| screens.iter().any(|screen| screen.name == name);
        let others =
            self.here().count() != screens.len() || self.here().any(|tile| !known(&tile.name));
        if others {
            self.past.clear();
        }
        self.held = None;
        self.landing_shown.set_target(0.0);
        for tile in &mut self.tiles {
            tile.here = tile.here && known(&tile.name);
            tile.presence.set_target(f32::from(tile.here));
        }
        let first = self.tiles.is_empty();
        for (screen, area) in screens.iter().zip(areas) {
            let detail = format!("{} × {}", area.width, area.height);
            match self
                .tiles
                .iter_mut()
                .find(|tile| tile.here && tile.name == screen.name)
            {
                Some(tile) => (tile.area, tile.detail) = (area, detail),
                None => {
                    self.born += 1;
                    let mut presence = Spring::default();
                    presence.jump(f32::from(first));
                    presence.set_target(1.0);
                    self.tiles.push(Tile {
                        key: self.born,
                        name: screen.name.clone(),
                        title: title(&screen.name).to_owned(),
                        detail,
                        area,
                        edges: Glider::default(),
                        presence,
                        lift: Spring::default(),
                        here: true,
                    });
                }
            }
        }
        self.fit = Fit::new(&self.areas(), self.frame);
        for tile in self.tiles.iter_mut().filter(|tile| tile.here) {
            let frame = self.fit.frame(tile.area);
            tile.edges.head_to(frame);
            if tile.edges.frame()[2] == 0.0 {
                tile.edges.jump(frame);
            }
        }
    }

    pub fn tiles(&self) -> impl Iterator<Item = (u32, Frame)> {
        self.here()
            .map(|tile| (tile.key, self.fit.frame(tile.area)))
    }

    fn seats(&self) -> Vec<&Tile> {
        let mut seats: Vec<&Tile> = self.here().collect();
        seats.sort_by_key(|tile| &tile.name);
        seats
    }

    pub fn titles(&self) -> Vec<&str> {
        self.seats().iter().map(|tile| &*tile.title).collect()
    }

    pub fn main(&self, wanted: Option<&str>) -> usize {
        main_screen(wanted, &self.names()).unwrap_or(0)
    }

    pub fn names(&self) -> Vec<&str> {
        self.seats().iter().map(|tile| &*tile.name).collect()
    }

    pub fn name(&self, index: usize) -> Option<String> {
        self.seats().get(index).map(|tile| tile.name.clone())
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn layout(&self) -> Layout {
        self.here()
            .map(|tile| (tile.name.clone(), (tile.area.x, tile.area.y)))
            .collect()
    }

    pub fn grab(&mut self, key: u32, at: Point) {
        let Some(tile) = self.tiles.iter_mut().find(|tile| tile.key == key) else {
            return;
        };
        let [x, y, ..] = tile.edges.frame();
        tile.lift.set_target(1.0);
        let alone = self.here().count() < 2;
        self.held = Some(Held {
            key,
            grip: (at.0 - x, at.1 - y),
            areas: Vec::new(),
        });
        let Some(tile) = self.tile(key) else { return };
        self.landing.jump(self.fit.frame(tile.area));
        self.landing_shown.set_target(f32::from(!alone));
    }

    pub fn drag(&mut self, at: Point) {
        let Some(held) = &self.held else { return };
        let (key, grip) = (held.key, held.grip);
        let origin = (at.0 - grip.0, at.1 - grip.1);
        let Some(tile) = self.tiles.iter_mut().find(|tile| tile.key == key) else {
            return;
        };
        let [_, _, width, height] = tile.edges.frame();
        tile.edges.jump([origin.0, origin.1, width, height]);
        let wish = Area::new(self.fit.place(origin), (tile.area.width, tile.area.height));
        self.wish(key, wish);
    }

    pub fn drop(&mut self) -> Option<Layout> {
        let held = self.held.take()?;
        self.landing_shown.set_target(0.0);
        if let Some(tile) = self.tiles.iter_mut().find(|tile| tile.key == held.key) {
            tile.lift.set_target(0.0);
        }
        self.settle(held.areas)
    }

    pub fn push(&mut self, key: u32, side: Key) -> Option<Layout> {
        let moved = self.tile(key)?.area;
        let others = settle(&self.others(key).1, self.fit.pull());
        let left = others.iter().map(|area| area.x).min()?;
        let top = others.iter().map(|area| area.y).min()?;
        let right = others.iter().map(Area::right).max()?;
        let bottom = others.iter().map(Area::bottom).max()?;
        let along = |at: i32, length: i32, (start, end): (i32, i32)| {
            at.clamp(start, (end - length).max(start))
        };
        let x = along(moved.x, moved.width, (left, right));
        let y = along(moved.y, moved.height, (top, bottom));
        let place = match side {
            Key::Left => (left - moved.width, y),
            Key::Right => (right, y),
            Key::Up => (x, top - moved.height),
            Key::Down => (x, bottom),
            _ => return None,
        };
        let wish = Area::new(place, (moved.width, moved.height));
        self.held = Some(Held {
            key,
            grip: (0.0, 0.0),
            areas: Vec::new(),
        });
        self.wish(key, wish);
        let held = self.held.take()?;
        self.settle(held.areas)
    }

    pub fn undo(&mut self) -> Option<Layout> {
        let past = self.past.pop()?;
        for tile in &mut self.tiles {
            if let Some((_, place)) = past.iter().find(|(name, _)| *name == tile.name) {
                tile.area = Area::new(*place, (tile.area.width, tile.area.height));
            }
        }
        self.refit();
        Some(past)
    }

    pub fn remember(&mut self) {
        self.past.push(self.layout());
    }

    fn others(&self, key: u32) -> (Vec<u32>, Vec<Area>) {
        self.here()
            .filter(|tile| tile.key != key)
            .map(|tile| (tile.key, tile.area))
            .unzip()
    }

    fn wish(&mut self, key: u32, wish: Area) {
        let pull = self.fit.pull();
        let (mut keys, others) = self.others(key);
        keys.push(key);
        let closed = settle(&others, pull);
        let settled = [others, closed]
            .into_iter()
            .map(|mut wishes| {
                wishes.push(wish);
                settle(&wishes, pull)
            })
            .min_by_key(|areas| areas.last().map(|area| area.distance(&wish)))
            .unwrap_or_default();
        let areas: Vec<(u32, Area)> = keys.into_iter().zip(settled).collect();
        for (other, area) in &areas {
            let frame = self.fit.frame(*area);
            if *other == key {
                self.landing.head_to(frame);
            } else if let Some(tile) = self.tiles.iter_mut().find(|tile| tile.key == *other) {
                tile.edges.head_to(frame);
            }
        }
        if let Some(held) = &mut self.held {
            held.areas = areas;
        }
    }

    fn settle(&mut self, areas: Vec<(u32, Area)>) -> Option<Layout> {
        let before = self.layout();
        for (key, area) in areas {
            if let Some(tile) = self.tiles.iter_mut().find(|tile| tile.key == key) {
                tile.area = area;
            }
        }
        self.refit();
        let after = self.layout();
        if after == before {
            return None;
        }
        self.past.push(before);
        Some(after)
    }

    fn refit(&mut self) {
        let areas = from_the_corner(&self.areas());
        self.fit = Fit::new(&areas, self.frame);
        let here = self.tiles.iter_mut().filter(|tile| tile.here);
        for (tile, area) in here.zip(areas) {
            tile.area = area;
            tile.edges.head_to(self.fit.frame(area));
        }
    }

    fn here(&self) -> impl Iterator<Item = &Tile> {
        self.tiles.iter().filter(|tile| tile.here)
    }

    fn tile(&self, key: u32) -> Option<&Tile> {
        self.tiles.iter().find(|tile| tile.key == key)
    }

    fn areas(&self) -> Vec<Area> {
        self.here().map(|tile| tile.area).collect()
    }

    pub fn step(&mut self, elapsed: f32) {
        for tile in &mut self.tiles {
            tile.edges.step(elapsed);
            tile.presence.step(elapsed);
            tile.lift.step(elapsed);
        }
        self.tiles
            .retain(|tile| tile.here || !tile.presence.rests_at(false));
        self.landing.step(elapsed);
        self.landing_shown.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.tiles
            .iter()
            .all(|tile| tile.edges.settled() && tile.presence.settled() && tile.lift.settled())
            && self.landing.settled()
            && self.landing_shown.settled()
    }

    pub fn draw_sky(&self, sheet: &mut Sheet) {
        let [x, y, width, height] = self.frame;
        for star in 0..STARS {
            let spread = |salt: u32| {
                let mixed = (star + 1).wrapping_mul(salt) ^ (star << 7);
                (mixed.wrapping_mul(2_654_435_761) >> 16) as f32 / 65535.0
            };
            let size = 1.0 + spread(97).round();
            let place = [
                (x + 8.0 + spread(13) * (width - 16.0)).round(),
                (y + 8.0 + spread(59) * (height - 16.0)).round(),
                size,
                size,
            ];
            sheet.panel(place, 0.0, theme().text, 0.12 + 0.25 * spread(31));
        }
    }

    pub fn draw(&self, sheet: &mut Sheet, ground: Rgba, heat: impl Fn(u32) -> f32) {
        let theme = theme();
        let shown = self.landing_shown.value.clamp(0.0, 1.0);
        let landing = self.landing.frame();
        sheet.panel(landing, TILE_RADIUS, theme.accent, 0.1 * shown);
        let edge = outline(landing, TILE_RADIUS);
        sheet.path(edge, Some(1.5), theme.accent, shown * 0.8);
        let held = self.held.as_ref().map(|held| held.key);
        let (above, below): (Vec<&Tile>, Vec<&Tile>) = self
            .tiles
            .iter()
            .partition(|tile| Some(tile.key) == held || tile.lift.value > 0.01);
        for tile in below.into_iter().chain(above) {
            let presence = tile.presence.value.clamp(0.0, 1.0);
            let lift = tile.lift.value;
            let [x, y, width, height] = tile.edges.frame();
            let grow = LIFT * lift - 10.0 * (1.0 - presence);
            let frame = [
                x - grow,
                y - grow,
                (width + grow * 2.0).max(1.0),
                (height + grow * 2.0).max(1.0),
            ];
            let share = 0.2 + 0.08 * heat(tile.key) + 0.08 * lift;
            let color = shade(ground, theme.text, share * 0.5);
            sheet.panel(frame, TILE_RADIUS, color, presence * (1.0 - 0.12 * lift));
            let edge = outline(frame, TILE_RADIUS);
            let ink = shade(theme.text, theme.accent, lift.clamp(0.0, 1.0));
            sheet.path(edge, Some(1.5), ink, presence * (0.25 + 0.75 * lift));
            let center = (x + width / 2.0, y + height / 2.0);
            let room = width - 12.0;
            let big = style(15.0, Weight::SEMIBOLD, theme.text, Align::Center);
            let small = style(12.0, Weight::MEDIUM, theme.muted, Align::Center);
            sheet.text_within(&tile.title, (center.0, center.1 - 9.0), big, room, presence);
            sheet.text_within(
                &tile.detail,
                (center.0, center.1 + 11.0),
                small,
                room,
                presence,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: (i32, i32) = (1920, 1080);

    fn screens(places: &[(&str, (i32, i32))]) -> Vec<Screen> {
        places
            .iter()
            .map(|(name, place)| Screen {
                name: (*name).to_owned(),
                area: Area::new(*place, FULL),
            })
            .collect()
    }

    fn pair() -> Vec<Screen> {
        screens(&[("HDMI-A-1", (0, 0)), ("eDP-1", (1920, 0))])
    }

    fn stage(screens: &[Screen]) -> Stage {
        let mut stage = Stage::default();
        stage.resize([0.0, 0.0, 600.0, 300.0]);
        stage.update(screens);
        stage
    }

    fn rest(stage: &mut Stage) {
        for _ in 0..300 {
            stage.step(1.0 / 144.0);
        }
        assert!(stage.settled());
    }

    fn middle([x, y, width, height]: Frame) -> Point {
        (x + width / 2.0, y + height / 2.0)
    }

    fn places(layout: &Layout) -> Vec<(&str, (i32, i32))> {
        layout.iter().map(|(name, at)| (&**name, *at)).collect()
    }

    #[test]
    fn a_screen_can_be_dragged_to_every_side() {
        let sides = [
            ((-300.0, 4.0), (1920, 0), (0, 0)),
            ((-420.0, -20.0), (1920, 182), (0, 0)),
            ((-211.0, -115.0), (0, 1080), (0, 0)),
            ((-207.0, 119.0), (0, 0), (0, 1080)),
            ((-100.0, 119.0), (0, 0), (960, 1080)),
        ];
        for ((x, y), other, moved) in sides {
            let mut stage = stage(&pair());
            let (laptop, frame) = stage.tiles().nth(1).unwrap();
            let start = middle(frame);
            stage.grab(laptop, start);
            stage.drag((start.0 + x, start.1 + y));
            let layout = stage.drop().unwrap();
            let [first, second] = [layout[0].1, layout[1].1];
            let near = |one: (i32, i32), other: (i32, i32)| {
                (one.0 - other.0).abs() < 60 && (one.1 - other.1).abs() < 60
            };
            assert!(near(first, other) && near(second, moved), "{layout:?}");
            rest(&mut stage);
            let frames: Vec<Frame> = stage.tiles().map(|(_, frame)| frame).collect();
            let edges: Vec<Frame> = stage.tiles.iter().map(|tile| tile.edges.frame()).collect();
            assert_eq!(frames, edges);
        }
    }

    #[test]
    fn letting_go_near_the_start_changes_nothing() {
        let mut stage = stage(&pair());
        let (laptop, frame) = stage.tiles().nth(1).unwrap();
        let start = middle(frame);
        stage.grab(laptop, start);
        stage.drag((start.0 + 5.0, start.1 - 6.0));
        assert!(stage.drop().is_none() && !stage.can_undo());
        rest(&mut stage);
        assert_eq!(stage.tiles().nth(1).unwrap().1, frame);
    }

    #[test]
    fn the_keyboard_moves_a_screen_around() {
        let mut stage = stage(&pair());
        let (laptop, _) = stage.tiles().nth(1).unwrap();
        assert!(stage.push(laptop, Key::Right).is_none());
        let up = stage.push(laptop, Key::Up).unwrap();
        assert_eq!(places(&up), [("HDMI-A-1", (0, 1080)), ("eDP-1", (0, 0))]);
        let left = stage.push(laptop, Key::Left).unwrap();
        assert_eq!(places(&left), [("HDMI-A-1", (1920, 0)), ("eDP-1", (0, 0))]);
        let down = stage.push(laptop, Key::Down).unwrap();
        assert_eq!(places(&down), [("HDMI-A-1", (0, 0)), ("eDP-1", (0, 1080))]);
        assert_eq!(stage.undo(), Some(left));
        assert_eq!(stage.undo(), Some(up));
        let start = stage.undo().unwrap();
        assert_eq!(places(&start), [("HDMI-A-1", (0, 0)), ("eDP-1", (1920, 0))]);
        assert_eq!(stage.undo(), None);
    }

    #[test]
    fn unplugging_forgets_the_drag_and_the_past() {
        let mut stage = stage(&pair());
        let (laptop, frame) = stage.tiles().nth(1).unwrap();
        stage.push(laptop, Key::Down);
        rest(&mut stage);
        stage.grab(laptop, middle(frame));
        stage.drag((10.0, 10.0));
        stage.update(&screens(&[("eDP-1", (0, 0))]));
        assert!(stage.drop().is_none() && !stage.can_undo());
        assert_eq!(stage.tiles().count(), 1);
        assert_eq!(stage.tiles.len(), 2);
        rest(&mut stage);
        assert_eq!(stage.tiles.len(), 1);
        stage.update(&pair());
        assert_eq!(stage.tiles().count(), 2);
    }

    #[test]
    fn a_middle_screen_leaves_no_gap_behind() {
        let row = [("A-1", (0, 0)), ("B-1", (1920, 0)), ("C-1", (3840, 0))];
        let mut stage = stage(&screens(&row));
        let (middle, _) = stage.tiles().nth(1).unwrap();
        let layout = stage.push(middle, Key::Down).unwrap();
        assert_eq!(layout[0].1, (0, 0));
        assert_eq!(layout[2].1, (1920, 0));
        assert_eq!(layout[1].1.1, 1080);
    }

    #[test]
    fn screens_get_plain_names() {
        assert_eq!(title("eDP-1"), "Laptop");
        assert_eq!(title("HDMI-A-1"), "HDMI");
        assert_eq!(title("DP-3"), "DP");
        assert_eq!(title("Virtual"), "Virtual");
    }
}
