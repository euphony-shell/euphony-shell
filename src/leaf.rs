mod picks;

use std::{
    collections::HashMap,
    ffi::OsString,
    ops::Range,
    path::PathBuf,
    time::{Duration, Instant},
};

use cosmic_text::Weight;

use picks::Picks;

use crate::{
    app::{Key, Point},
    clock,
    config::{INK_CHOSEN, INK_HEAT, INK_STRIPE, Rgba, THUMB_BIG, THUMB_SMALL},
    folder::{Entry, Shape, Sorting, size_words},
    kinds::{Family, Kinds},
    scout::{Thumb, Wish},
    scroll::Scroll,
    sheet::{Frame, Sheet},
    spring::{Glider, Spring},
    symbols::{Scale, Symbols},
    text::{Align, Style, Text},
    theme::theme,
    widgets::{holds, outline, style},
};

pub const EDGE: f32 = 18.0;
pub const ICON_LEFT: f32 = 12.0;
pub const NAME_LEFT: f32 = 46.0;

const TOP: f32 = 6.0;
const BOTTOM: f32 = 14.0;
const CELL: (f32, f32) = (116.0, 130.0);
const ROW: f32 = 34.0;
const BIG_TOP: f32 = 12.0;
const LABEL_TOP: f32 = 98.0;
const FIELD: (f32, f32) = (210.0, 28.0);
const FIELD_AROUND: f32 = 12.0;
const LABEL_LINE: f32 = 16.0;
const LABEL_ROOM: f32 = CELL.0 - 14.0;
const PREPARING: Duration = Duration::from_millis(2);
const VIEWS_KEPT: usize = 4;
const CUT_WORD: usize = 9;
const SLIDE: f32 = 26.0;
const TILE_RADIUS: f32 = 12.0;
const ROW_RADIUS: f32 = 8.0;
const LEAD: f32 = 0.35;
const ROW_INSET: f32 = 12.0;
const CHANGED_ROOM: f32 = 156.0;
const SIZE_ROOM: f32 = 84.0;
const KIND_ROOM: f32 = 178.0;
const APART: f32 = 24.0;
const NARROW: [f32; 3] = [400.0, 540.0, 720.0];
const EASED: f32 = 40.0;
const BEAT: f32 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub list: bool,
    pub hidden: bool,
    pub details: bool,
    pub sorting: Sorting,
}

pub enum Face {
    Symbol,
    Thumb(Box<Thumb>),
    Refused,
}

pub struct Item {
    pub entry: Entry,
    pub family: Family,
    pub face: Face,
    label: Vec<String>,
    slot: Option<usize>,
    x: Spring,
    y: Spring,
    shown: Spring,
    heat: Spring,
    lit: Spring,
    kept: Spring,
    next: Option<Point>,
    pub picked: bool,
    based: bool,
    outdated: bool,
    moving: bool,
    gone: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Plan {
    size: (f32, f32),
    list: bool,
    columns: usize,
    cell: f32,
    grid: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    pub place: f32,
    pub shown: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Columns {
    pub name_room: f32,
    pub changed: Column,
    pub size: Column,
    pub kind: Column,
}

pub struct Leaf {
    pub folder: PathBuf,
    pub free: Option<u64>,
    pub items: Vec<Item>,
    pub scroll: Scroll,
    pub presence: Spring,
    pub slide: Spring,
    pub chosen: Option<usize>,
    sorted: Vec<u32>,
    sorted_by: Option<Sorting>,
    slots: Vec<u32>,
    moving: Vec<u32>,
    mark: Glider,
    mark_shown: Spring,
    picks: Picks,
    hot: Option<usize>,
    plan: Plan,
    grid: Spring,
    filled: Spring,
    unready: bool,
    asked: Option<Range<usize>>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            list: false,
            hidden: false,
            details: true,
            sorting: Sorting::default(),
        }
    }
}

fn between(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

fn glyphs(color: Rgba, align: Align) -> Style {
    style(13.0, Weight::MEDIUM, color, align)
}

impl Item {
    fn new(entry: Entry) -> Self {
        Self {
            family: entry.kind.family,
            entry,
            face: Face::Symbol,
            label: Vec::new(),
            slot: None,
            x: Spring::default(),
            y: Spring::default(),
            shown: Spring::default(),
            heat: Spring::default(),
            lit: Spring::default(),
            kept: Spring::default(),
            next: None,
            picked: false,
            based: false,
            outdated: false,
            moving: false,
            gone: false,
        }
    }

    #[cfg(test)]
    pub fn slot(&self) -> Option<usize> {
        self.slot
    }

    fn jump(&mut self, (x, y): Point) {
        self.x.jump(x);
        self.y.jump(y);
    }

    fn step(&mut self, elapsed: f32) {
        self.x.step_pixels(elapsed);
        self.y.step_pixels(elapsed);
        for spring in [
            &mut self.shown,
            &mut self.heat,
            &mut self.lit,
            &mut self.kept,
        ] {
            spring.step(elapsed);
        }
        if self.shown.value <= 0.01
            && let Some(next) = self.next.take()
        {
            self.jump(next);
            self.shown.jump(1.0);
        }
    }

    fn settled(&self) -> bool {
        let springs = [
            &self.x,
            &self.y,
            &self.shown,
            &self.heat,
            &self.lit,
            &self.kept,
        ];
        self.next.is_none() && springs.into_iter().all(Spring::settled)
    }

    fn wants_thumb(&self) -> bool {
        let wanted = self.outdated || matches!(self.face, Face::Symbol);
        wanted && self.family.pictured()
    }
}

impl Plan {
    fn new(size: (f32, f32), list: bool) -> Self {
        let inside = (size.0 - EDGE * 2.0).max(1.0);
        let tiled = ((inside / CELL.0) as usize).max(1);
        let columns = if list { 1 } else { tiled };
        Self {
            size,
            list,
            columns,
            cell: inside / columns as f32,
            grid: inside / tiled as f32,
        }
    }

    fn step(&self) -> f32 {
        if self.list { ROW } else { CELL.1 }
    }

    fn place(&self, slot: usize) -> Point {
        let (row, column) = (slot / self.columns, slot % self.columns);
        let x = EDGE + self.cell * column as f32;
        (x.round(), TOP + self.step() * row as f32)
    }

    fn height(&self, count: usize) -> f32 {
        TOP + BOTTOM + self.step() * count.div_ceil(self.columns) as f32
    }

    fn slot(&self, (x, y): Point) -> Option<usize> {
        let (column, row) = ((x - EDGE) / self.cell, (y - TOP) / self.step());
        let inside = column >= 0.0 && column < self.columns as f32 && row >= 0.0;
        inside.then(|| row as usize * self.columns + column as usize)
    }

    fn slots(&self, seen: &Range<f32>, count: usize) -> Range<usize> {
        let row = |y: f32| ((y - TOP) / self.step()).max(0.0);
        let last = (row(seen.end).ceil() as usize * self.columns).min(count);
        (row(seen.start) as usize * self.columns).min(last)..last
    }

    fn frame(&self, (x, y): Point) -> Frame {
        frame_at((x, y), self.grid, self.size.0, f32::from(self.list))
    }
}

fn frame_at((x, y): Point, cell: f32, width: f32, view: f32) -> Frame {
    [
        x + between(3.0, 0.0, view),
        y + between(2.0, 1.0, view),
        between(cell - 6.0, width - EDGE * 2.0, view),
        between(CELL.1 - 4.0, ROW - 2.0, view),
    ]
}

fn icon_at((x, y): Point, cell: f32, view: f32) -> Frame {
    let side = between(THUMB_BIG, THUMB_SMALL, view);
    let left = ((cell - THUMB_BIG) / 2.0).round();
    [
        x + between(left, ICON_LEFT, view),
        y + between(BIG_TOP, (ROW - THUMB_SMALL) / 2.0, view),
        side,
        side,
    ]
}

impl Leaf {
    pub fn new(
        folder: PathBuf,
        entries: Vec<Entry>,
        sorted_by: Sorting,
        free: Option<u64>,
    ) -> Self {
        let items: Vec<Item> = entries.into_iter().map(Item::new).collect();
        Self {
            folder,
            free,
            sorted: (0..items.len() as u32).collect(),
            sorted_by: Some(sorted_by),
            items,
            scroll: Scroll::default(),
            presence: Spring::default(),
            slide: Spring::default(),
            chosen: None,
            slots: Vec::new(),
            moving: Vec::new(),
            mark: Glider::default(),
            mark_shown: Spring::default(),
            picks: Picks::default(),
            hot: None,
            plan: Plan::default(),
            grid: Spring::default(),
            filled: Spring::default(),
            unready: false,
            asked: None,
        }
    }

    pub fn arrive(&mut self, way: f32) {
        self.slide.jump(SLIDE * way);
        self.slide.set_target(0.0);
        self.presence.set_target(1.0);
    }

    pub fn leave(&mut self, way: f32) {
        self.slide.set_target(-SLIDE * way);
        self.presence.set_target(0.0);
        self.drop_band();
    }

    pub fn left(&self) -> bool {
        self.presence.rests_at(false)
    }

    pub fn opacity(&self) -> f32 {
        ((self.presence.value - 0.35) / 0.65).clamp(0.0, 1.0)
    }

    #[cfg(test)]
    pub fn striped(&self) -> f32 {
        self.filled.value
    }

    pub fn count(&self) -> usize {
        self.slots.len()
    }

    pub fn known(&self, look: Look) -> usize {
        let known = |item: &&Item| !item.gone && (look.hidden || !item.entry.hidden());
        self.items.iter().filter(known).count()
    }

    pub fn dress(&mut self, look: Look, query: &str) {
        if self.sorted_by != Some(look.sorting) {
            self.sorted_by = Some(look.sorting);
            let item = |index: &u32| &self.items[*index as usize];
            self.sorted.retain(|index| !item(index).gone);
            self.sorted.sort_by(|one, other| {
                let (one, other) = (&item(one).entry, &item(other).entry);
                look.sorting.compare(one, other)
            });
        }
        let query = query.to_lowercase();
        let fits = |index: &u32| {
            let entry = &self.items[*index as usize].entry;
            (look.hidden || !entry.hidden())
                && (query.is_empty() || entry.words().to_lowercase().contains(&query))
        };
        let slots: Vec<u32> = self.sorted.iter().copied().filter(fits).collect();
        if slots != self.slots || slots.is_empty() {
            self.slots = slots;
            self.mend_picks();
            self.lay_out();
        }
    }

    pub fn fit(&mut self, size: (f32, f32), list: bool) -> bool {
        let plan = Plan::new(size, list);
        if plan == self.plan {
            return false;
        }
        let old = std::mem::replace(&mut self.plan, plan);
        if old == Plan::default() {
            self.grid.jump(plan.grid);
            for (slot, index) in self.slots.iter().enumerate() {
                let item = &mut self.items[*index as usize];
                item.slot = Some(slot);
                item.jump(plan.place(slot));
                item.shown.jump(1.0);
            }
            self.scroll.fit(plan.height(self.slots.len()), size.1);
            self.filled.jump(self.slots.len() as f32);
            self.follow_mark();
            return true;
        }
        let far = (old.size.0 - size.0).abs() > CELL.0;
        if far || old.list != list || old.columns != plan.columns {
            self.keep_place(&old);
            self.grid.set_target(plan.grid);
        } else {
            self.grid.shift(plan.grid - old.grid);
            for item in &mut self.items {
                if let Some(slot) = item.slot {
                    item.x.shift(plan.place(slot).0 - old.place(slot).0);
                }
            }
        }
        self.lay_out();
        true
    }

    fn keep_place(&mut self, old: &Plan) {
        let offset = self.scroll.offset();
        let seen = offset..offset + old.size.1;
        let chosen = self.chosen.and_then(|index| self.items[index].slot);
        let chosen = chosen.filter(|slot| seen.contains(&old.place(*slot).1));
        let first = || old.slots(&seen, self.slots.len()).next();
        let anchor = chosen.or_else(first).unwrap_or(0);
        let goal = self.plan.place(anchor).1 - (old.place(anchor).1 - offset).max(0.0);
        self.fit_scroll(Some(goal));
        if let Some(slot) = chosen {
            self.reveal(slot);
        }
    }

    fn reveal(&mut self, slot: usize) {
        let (_, top) = self.plan.place(slot);
        self.scroll.reveal(top, top + self.plan.step());
    }

    fn fit_scroll(&mut self, goal: Option<f32>) {
        let before = self.scroll.offset();
        let height = self.plan.height(self.slots.len());
        self.scroll.fit(height, self.plan.size.1);
        let short = self.scroll.offset() != before;
        let Some(goal) = goal.or_else(|| short.then(|| self.scroll.goal())) else {
            return;
        };
        self.scroll.leap(goal);
        let moved = self.scroll.offset() - before;
        for item in &mut self.items {
            item.y.nudge(moved);
        }
        self.mark.shift(moved);
    }

    fn fill(&mut self) {
        let goal = self.slots.len() as f32;
        let below = (self.scroll.goal() + self.plan.size.1) / ROW + 1.0;
        self.filled.jump(self.filled.value.min(below));
        self.filled.set_target(goal.min(below));
    }

    fn seen(&self) -> Range<f32> {
        let offset = self.scroll.offset();
        offset - CELL.1..offset + self.plan.size.1
    }

    fn lay_out(&mut self) {
        self.asked = None;
        if self.plan == Plan::default() {
            return;
        }
        self.fit_scroll(None);
        self.fill();
        let seen = self.seen();
        for item in &mut self.items {
            item.slot = None;
        }
        for (slot, index) in self.slots.iter().enumerate() {
            self.items[*index as usize].slot = Some(slot);
        }
        for index in 0..self.items.len() {
            let item = &mut self.items[index];
            let was = item.shown.value > 0.0 && seen.contains(&item.y.value);
            let Some(slot) = item.slot else {
                item.next = None;
                if was {
                    item.shown.set_target(0.0);
                    self.touch(index);
                } else {
                    item.shown.jump(0.0);
                }
                continue;
            };
            let to = self.plan.place(slot);
            let will = seen.contains(&to.1);
            let still = (item.x.target(), item.y.target()) == to && item.next.is_none();
            match (was, will) {
                (true, true) => {
                    item.next = None;
                    item.x.set_target(to.0);
                    item.y.set_target(to.1);
                    item.shown.set_target(1.0);
                }
                (true, false) if !still => {
                    item.next = Some(to);
                    item.shown.set_target(0.0);
                }
                (true, false) => {}
                (false, true) if still && item.shown.target() == 1.0 => {}
                (false, true) => {
                    item.next = None;
                    item.jump(to);
                    item.shown.jump(0.0);
                    item.shown.set_target(1.0);
                }
                (false, false) => {
                    item.next = None;
                    item.jump(to);
                    item.shown.jump(1.0);
                }
            }
            if !self.items[index].settled() {
                self.touch(index);
            }
        }
        self.follow_mark();
    }

    fn touch(&mut self, index: usize) {
        let item = &mut self.items[index];
        if !std::mem::replace(&mut item.moving, true) {
            self.moving.push(index as u32);
        }
    }

    pub fn merge(&mut self, entries: Vec<Entry>, free: Option<u64>) -> bool {
        self.free = free;
        let named = entries.into_iter().map(|entry| (entry.name.clone(), entry));
        let mut new: HashMap<OsString, Entry> = named.collect();
        let mut changed = false;
        for item in self.items.iter_mut().filter(|item| !item.gone) {
            let Some(entry) = new.remove(&item.entry.name) else {
                item.gone = true;
                changed = true;
                continue;
            };
            if entry != item.entry {
                changed = true;
                let was = std::mem::replace(item, Item::new(entry));
                let face = match was.face {
                    Face::Refused => Face::Symbol,
                    face => face,
                };
                *item = Item {
                    entry: item.entry.clone(),
                    family: item.family,
                    face,
                    outdated: true,
                    ..was
                };
            }
        }
        changed |= !new.is_empty();
        let known = self.items.len() as u32;
        self.items.extend(new.into_values().map(Item::new));
        self.sorted.extend(known..self.items.len() as u32);
        if changed {
            self.sorted_by = None;
            self.asked = None;
        }
        self.mend_picks();
        changed
    }

    fn sweep(&mut self) {
        let mut kept = 0;
        let places: Vec<Option<u32>> = self
            .items
            .iter()
            .map(|item| {
                (!item.gone).then(|| {
                    kept += 1;
                    kept - 1
                })
            })
            .collect();
        self.items.retain(|item| !item.gone);
        for list in [&mut self.sorted, &mut self.slots] {
            list.retain_mut(|index| match places[*index as usize] {
                Some(place) => {
                    *index = place;
                    true
                }
                None => false,
            });
        }
        let place = |index: usize| places[index].map(|place| place as usize);
        self.chosen = self.chosen.and_then(place);
        self.picks.anchor = self.picks.anchor.and_then(place);
        self.hot = self.hot.and_then(place);
    }

    pub fn find(&self, name: &std::ffi::OsStr) -> Option<usize> {
        let same = |item: &Item| !item.gone && item.entry.name == name;
        self.items.iter().position(same)
    }

    pub fn names(&self) -> Vec<OsString> {
        let kept = self.items.iter().filter(|item| !item.gone);
        kept.map(|item| item.entry.name.clone()).collect()
    }

    pub fn shows(&self, index: usize) -> bool {
        self.items[index].slot.is_some()
    }

    pub fn rename(&mut self, index: usize, name: OsString, kinds: &Kinds) {
        let entry = &mut self.items[index].entry;
        entry.name = name;
        if entry.shape == Shape::File {
            entry.kind = kinds.of(&entry.words());
        }
        let item = &mut self.items[index];
        item.family = item.entry.kind.family;
        item.label.clear();
        if matches!(item.face, Face::Refused) {
            item.face = Face::Symbol;
        }
        self.sorted_by = None;
        self.asked = None;
    }

    pub fn best(&self, query: &str) -> Option<usize> {
        let query = query.to_lowercase();
        let starts = |index: &&u32| {
            let words = self.items[**index as usize].entry.words().to_lowercase();
            words.starts_with(&query)
        };
        let first = self.slots.iter().find(starts).or(self.slots.first());
        first.map(|index| *index as usize)
    }

    fn follow_mark(&mut self) {
        let slot = self.chosen.and_then(|index| self.items[index].slot);
        let Some(slot) = slot.filter(|_| self.plan != Plan::default()) else {
            return self.mark_shown.set_target(0.0);
        };
        let frame = self.plan.frame(self.plan.place(slot));
        let [_, y, ..] = self.mark.frame();
        if self.mark_shown.value < 0.02 || !self.seen().contains(&y) {
            self.mark.jump(frame);
            self.mark_shown.jump(0.0);
        } else {
            self.mark.head_to(frame);
        }
        self.mark_shown.set_target(1.0);
    }

    fn next(&self, key: Key) -> Option<usize> {
        let last = self.slots.len().checked_sub(1)?;
        let columns = self.plan.columns;
        let page = (self.plan.size.1 / self.plan.step()).max(1.0) as usize * columns;
        let now = self.chosen.and_then(|index| self.items[index].slot);
        let next = match (now, key) {
            (_, Key::First) => 0,
            (_, Key::Last) => last,
            (None, _) => {
                let offset = self.scroll.offset();
                self.plan.slot((EDGE, offset + TOP)).unwrap_or(0).min(last)
            }
            (Some(slot), Key::Left) => slot.saturating_sub(1),
            (Some(slot), Key::Right) => (slot + 1).min(last),
            (Some(slot), Key::Up) if slot >= columns => slot - columns,
            (Some(slot), Key::Down) if slot / columns < last / columns => {
                (slot + columns).min(last)
            }
            (Some(slot), Key::PageUp) => {
                let rows = (slot / columns).min(page / columns);
                slot - rows * columns
            }
            (Some(slot), Key::PageDown) => {
                let rows = (last / columns - slot / columns).min(page / columns);
                (slot + rows * columns).min(last)
            }
            (Some(slot), _) => slot,
        };
        Some(self.slots[next] as usize)
    }

    pub fn under(&self, (x, y): Point) -> Option<usize> {
        let at = (x, y + self.scroll.offset());
        let slot = self.plan.slot(at)?;
        let index = *self.slots.get(slot)? as usize;
        holds(self.plan.frame(self.plan.place(slot)), at).then_some(index)
    }

    pub fn beat(&mut self, index: usize) {
        self.items[index].heat.push(BEAT);
        self.touch(index);
    }

    pub fn hover(&mut self, at: Option<Point>) {
        let hot = at.and_then(|at| self.under(at));
        if hot == self.hot {
            return;
        }
        let old = std::mem::replace(&mut self.hot, hot);
        for (index, heat) in [(old, 0.0), (hot, 1.0)] {
            if let Some(index) = index {
                self.items[index].heat.set_target(heat);
                self.touch(index);
            }
        }
    }

    fn in_view(&self) -> Range<usize> {
        self.plan.slots(&self.seen(), self.slots.len())
    }

    pub fn prepare(&mut self, text: &mut Text, symbols: &mut Symbols) {
        let start = Instant::now();
        self.unready = false;
        let view = self.in_view();
        for index in [&self.slots[view], &self.moving[..]].concat() {
            if start.elapsed() > PREPARING {
                self.unready = true;
                break;
            }
            let item = &mut self.items[index as usize];
            symbols.make(item.family, &[Scale::Row, Scale::Tile]);
            if item.label.is_empty() && !self.plan.list {
                let look = style(12.5, Weight::MEDIUM, [0; 4], Align::Center);
                item.label = label(text, &item.entry.words(), look, LABEL_ROOM);
            }
        }
        self.spread_band(text);
    }

    pub fn forget_labels(&mut self) {
        for item in &mut self.items {
            item.label.clear();
        }
        self.unready = true;
    }

    pub fn wishes(&mut self) -> Option<Vec<Wish>> {
        let view = self.in_view();
        if self.asked.as_ref() == Some(&view) {
            return None;
        }
        let pictured = |item: &&mut Item| matches!(item.face, Face::Thumb(_));
        if self.items.iter_mut().filter(pictured).count() > view.len() * VIEWS_KEPT {
            let near = view.start.saturating_sub(view.len())..view.end + view.len();
            for item in self.items.iter_mut().filter(pictured) {
                if !item.slot.is_some_and(|slot| near.contains(&slot)) {
                    item.face = Face::Symbol;
                    item.lit.jump(0.0);
                }
            }
        }
        let items = self.slots[view.clone()].iter();
        let items = items.map(|index| &self.items[*index as usize]);
        let wishes = items.filter(|item| item.wants_thumb()).map(|item| Wish {
            folder: self.folder.clone(),
            name: item.entry.name.clone(),
            changed: item.entry.changed,
            kind: item.entry.kind.name,
        });
        let wishes = wishes.collect();
        self.asked = Some(view);
        Some(wishes)
    }

    pub fn receive(&mut self, wish: &Wish, thumb: Option<Thumb>) {
        let Some(index) = self.find(&wish.name) else {
            return;
        };
        let item = &mut self.items[index];
        if item.entry.changed != wish.changed {
            return;
        }
        item.outdated = false;
        match thumb {
            Some(thumb) => {
                item.face = Face::Thumb(Box::new(thumb));
                item.lit.set_target(1.0);
                self.touch(index);
            }
            None if matches!(item.face, Face::Symbol) => item.face = Face::Refused,
            None => {}
        }
    }

    pub fn step(&mut self, elapsed: f32) {
        self.presence.step(elapsed);
        self.slide.step_pixels(elapsed);
        self.scroll.step(elapsed);
        self.pull(elapsed);
        self.mark.step(elapsed);
        self.mark_shown.step(elapsed);
        self.grid.step_pixels(elapsed);
        self.filled.step_pixels(elapsed);
        if self.filled.settled() {
            self.filled.jump(self.slots.len() as f32);
        }
        self.picks.step(elapsed);
        let mut moving = std::mem::take(&mut self.moving);
        moving.retain(|index| {
            let item = &mut self.items[*index as usize];
            item.step(elapsed);
            item.moving = !item.settled();
            item.moving
        });
        self.moving = moving;
        if self.moving.is_empty() && self.items.iter().any(|item| item.gone) {
            self.sweep();
        }
    }

    pub fn rests(&self) -> bool {
        self.scroll.settled() && !self.picks.pulls()
    }

    pub fn settled(&self) -> bool {
        self.presence.settled()
            && self.slide.settled()
            && self.rests()
            && self.mark.settled()
            && self.mark_shown.settled()
            && self.grid.settled()
            && self.filled.settled()
            && self.picks.settled()
            && self.moving.is_empty()
            && !self.unready
    }

    pub fn frame_of(&self, index: usize) -> Option<Frame> {
        let [x, y, width, height] = self.plan.frame(self.plan.place(self.items[index].slot?));
        Some([x, y - self.scroll.offset(), width, height])
    }

    pub fn icon_of(&self, index: usize) -> Option<Frame> {
        let place = self.plan.place(self.items[index].slot?);
        let [x, y, width, height] = icon_at(place, self.plan.grid, f32::from(self.plan.list));
        let y = y - self.scroll.offset();
        let seen = y + height > 0.0 && y < self.plan.size.1;
        seen.then_some([x, y, width, height])
    }

    fn name_room(&self) -> f32 {
        columns(self.plan.size.0).name_room
    }

    pub fn name_frame(&self, index: usize, needs: f32) -> Option<Frame> {
        let (x, y) = self.plan.place(self.items[index].slot?);
        let y = y - self.scroll.offset();
        let (width, _) = self.plan.size;
        let (across, height) = FIELD;
        if self.plan.list {
            let across = (self.name_room() + 10.0).max(across);
            let left = x + NAME_LEFT - 10.0;
            return Some([left, y + (ROW - height) / 2.0, across, height]);
        }
        let across = needs.clamp((self.plan.grid - FIELD_AROUND).min(across), across);
        let left = x + (self.plan.grid - across) / 2.0;
        let left = left.min(width - across - 6.0).max(6.0);
        let top = y + LABEL_TOP - height / 2.0;
        Some([left.round(), top.round(), across, height])
    }

    pub fn draw(&self, sheet: &mut Sheet, symbols: &Symbols, view: f32, breadth: f32) {
        let ink = theme().text;
        let marked = self.mark_shown.value.clamp(0.0, 1.0);
        let (frame, radius) = (self.mark.frame(), radius(view));
        let many = self.picks.many();
        sheet.panel(frame, radius, ink, INK_CHOSEN * marked * (1.0 - many));
        let edge = outline(frame, radius);
        sheet.path(edge, Some(1.5), ink, LEAD * marked * many);
        let still = self.slots[self.in_view()].iter();
        let still = still.filter(|index| !self.items[**index as usize].moving);
        for index in still.chain(&self.moving) {
            let item = &self.items[*index as usize];
            self.draw_item(sheet, symbols, item, (view, breadth));
        }
        self.picks.draw(sheet);
    }

    pub fn draw_stripes(&self, sheet: &mut Sheet, shown: f32, breadth: f32) {
        if shown <= 0.0 {
            return;
        }
        let offset = self.scroll.offset();
        let row = |y: f32| ((y - TOP) / ROW).max(0.0) as usize;
        let last = row(offset + self.plan.size.1);
        let filled = self.filled.value;
        let last = last.min(filled.ceil() as usize);
        for row in (row(offset)..=last).filter(|row| row % 2 == 1) {
            let shown = shown * (filled - row as f32).clamp(0.0, 1.0);
            let at = (EDGE, TOP + ROW * row as f32);
            let frame = frame_at(at, 0.0, breadth, 1.0);
            sheet.panel(frame, radius(1.0), theme().text, INK_STRIPE * shown);
        }
    }

    fn draw_item(
        &self,
        sheet: &mut Sheet,
        symbols: &Symbols,
        item: &Item,
        (view, breadth): (f32, f32),
    ) {
        let theme = theme();
        let faint = if item.entry.hidden() { 0.55 } else { 1.0 };
        let shown = item.shown.value.clamp(0.0, 1.0) * faint;
        if shown <= 0.0 {
            return;
        }
        let at = (item.x.value, item.y.value);
        let grid = self.grid.value;
        let frame = frame_at(at, grid, breadth, view);
        let kept = item.kept.value.clamp(0.0, 1.0);
        let heat = item.heat.value.clamp(0.0, 1.0);
        for strength in [INK_CHOSEN * kept, INK_HEAT * heat] {
            sheet.panel(frame, radius(view), theme.text, strength * shown);
        }
        let icon = match icon_at(at, grid, view) {
            [x, y, side, _] if view.fract() == 0.0 => [x.round(), y.round(), side, side],
            icon => icon,
        };
        let small = view > 0.5;
        self.draw_face(sheet, symbols, item, (icon, small), shown);
        let (tile, row) = (1.0 - view * 2.0, view * 2.0 - 1.0);
        if tile > 0.0 {
            let look = style(12.5, Weight::MEDIUM, theme.text, Align::Center);
            let middle = icon[0] + icon[2] / 2.0;
            for (line, words) in item.label.iter().enumerate() {
                let y = at.1 + LABEL_TOP + LABEL_LINE * line as f32;
                sheet.text(words, (middle, y), look, shown * tile);
            }
        }
        if row > 0.0 {
            draw_row(sheet, item, at, columns(breadth), shown * row);
        }
    }

    fn draw_face(
        &self,
        sheet: &mut Sheet,
        symbols: &Symbols,
        item: &Item,
        (icon, small): (Frame, bool),
        shown: f32,
    ) {
        let lit = item.lit.value.clamp(0.0, 1.0);
        let [x, y, side, _] = icon;
        if lit < 1.0 {
            let named = (item.family, &*item.entry.words());
            let scale = if small { Scale::Row } else { Scale::Tile };
            symbols.show(sheet, named, icon, scale, shown * (1.0 - lit));
        }
        if let Face::Thumb(thumb) = &item.face {
            let picture = if small { &thumb.small } else { &thumb.big };
            let (width, height) = (picture.image.width as f32, picture.image.height as f32);
            let scale = side / if small { THUMB_SMALL } else { THUMB_BIG };
            let (width, height) = (width * scale, height * scale);
            let left = x + (side - width) / 2.0;
            let top = y + (side - height) / 2.0;
            let frame = if scale == 1.0 {
                [left.round(), top.round(), width, height]
            } else {
                [left, top, width, height]
            };
            sheet.picture(picture, frame, 4.0 * scale.min(1.0), shown * lit);
        }
    }
}

fn draw_row(sheet: &mut Sheet, item: &Item, (x, y): Point, columns: Columns, shown: f32) {
    let theme = theme();
    let middle = y + ROW / 2.0;
    let Columns {
        name_room,
        changed,
        size,
        kind,
    } = columns;
    let entry = &item.entry;
    let look = glyphs(theme.text, Align::Start);
    let at = (x + NAME_LEFT, middle);
    sheet.text_within(&entry.words(), at, look, name_room, shown);
    let look = glyphs(theme.muted, Align::Start);
    if entry.changed > 0 {
        let words = clock::when(entry.changed).unwrap_or_default();
        let at = (changed.place, middle);
        sheet.text(&words, at, look, shown * changed.shown);
    }
    if entry.shape == Shape::File {
        let look = glyphs(theme.muted, Align::End);
        let words = size_words(entry.size);
        sheet.text(&words, (size.place, middle), look, shown * size.shown);
    }
    let (at, room) = ((kind.place, middle), KIND_ROOM - ROW_INSET);
    sheet.text_within(entry.kind.words, at, look, room, shown * kind.shown);
}

pub fn radius(view: f32) -> f32 {
    let corners = theme().corners;
    between(corners.min(TILE_RADIUS), corners.min(ROW_RADIUS), view)
}

pub fn columns(width: f32) -> Columns {
    let [sized, dated, sorted] = NARROW.map(|least| ((width - least) / EASED).clamp(0.0, 1.0));
    let right = width - EDGE - ROW_INSET;
    let kind = right + ROW_INSET - KIND_ROOM;
    let size = between(right, kind - APART, sorted);
    let changed = size - SIZE_ROOM - CHANGED_ROOM;
    let end = between(
        between(right, size - SIZE_ROOM, sized),
        changed - APART / 2.0,
        dated,
    );
    let column = |place: f32, shown| Column {
        place: place.round(),
        shown,
    };
    Columns {
        name_room: (end - EDGE - NAME_LEFT).max(1.0).round(),
        changed: column(changed, dated),
        size: column(size, sized),
        kind: column(kind, sorted),
    }
}

pub fn label(text: &mut Text, name: &str, look: Style, room: f32) -> Vec<String> {
    let mut lines = text.wrap(name, look, room, 3);
    if lines.is_empty() {
        lines.push(name.into());
    }
    if lines.len() <= 2 {
        return lines;
    }
    let letters: Vec<char> = name.chars().collect();
    let mut fits = |count: usize| {
        let end: String = letters[letters.len() - count..].iter().collect();
        let end = format!("…{}", end.trim_start());
        (text.width(&end, look) <= room).then_some(end)
    };
    let (mut least, mut most, mut best) = (1, letters.len(), String::from("…"));
    while least <= most {
        let count = (least + most) / 2;
        match fits(count) {
            Some(end) => (best, least) = (end, count + 1),
            None => most = count - 1,
        }
    }
    let whole = best.find(' ').filter(|gap| *gap <= CUT_WORD);
    if let Some(gap) = whole {
        best.replace_range('…'.len_utf8()..=gap, "");
    }
    vec![lines.swap_remove(0), best]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::Order;

    const SIZE: (f32, f32) = (790.0, 500.0);

    #[test]
    fn the_longest_dates_stay_out_of_the_next_column() {
        let mut text = Text::new().unwrap();
        let look = glyphs(theme().muted, Align::Start);
        for words in ["Yesterday, 12:44 AM", "28 Aug 2026, 12:44 PM"] {
            let width = text.width(words, look);
            assert!(width < CHANGED_ROOM, "{words} takes {width}");
        }
    }

    fn entry(name: &str, size: u64) -> Entry {
        Entry {
            name: name.into(),
            shape: Shape::File,
            size,
            changed: 0,
            kind: Kinds::default().of(name),
        }
    }

    fn entries(count: u64) -> Vec<Entry> {
        let entries = (0..count).map(|number| entry(&format!("{number}.txt"), number * 7 % 50));
        entries.collect()
    }

    fn leaf(count: u64) -> Leaf {
        let mut leaf = Leaf::new("/".into(), entries(count), Sorting::default(), None);
        leaf.dress(Look::default(), "");
        leaf.fit(SIZE, false);
        leaf.arrive(1.0);
        rest(&mut leaf);
        leaf
    }

    fn rest(leaf: &mut Leaf) {
        for _ in 0..400 {
            if leaf.settled() {
                return;
            }
            leaf.step(1.0 / 144.0);
        }
        panic!("it never comes to rest");
    }

    type Seen = HashMap<OsString, [f32; 4]>;

    fn seen(leaf: &Leaf) -> Seen {
        let offset = leaf.scroll.offset();
        let still = leaf.slots[leaf.in_view()].iter();
        let still = still.filter(|index| !leaf.items[**index as usize].moving);
        let drawn = still
            .chain(&leaf.moving)
            .map(|index| &leaf.items[*index as usize]);
        let inside = |y: f32| y > -CELL.1 && y < leaf.plan.size.1;
        let places = drawn.map(|item| {
            let (y, shown) = (item.y.value - offset, item.shown.value);
            let place = [item.x.value, y, shown, item.kept.value];
            (item.entry.name.clone(), place)
        });
        let places = places.filter(|(_, [_, y, shown, _])| *shown > 0.01 && inside(*y));
        places.collect()
    }

    fn assert_picks_fit(leaf: &Leaf, what: &str) {
        let picked: Vec<usize> = (0..leaf.items.len())
            .filter(|index| leaf.items[*index].picked)
            .collect();
        let mut shown = leaf.picked();
        shown.sort_unstable();
        assert_eq!(picked, shown, "{what}: something unseen is chosen");
        assert_eq!(leaf.sum().count, picked.len(), "{what}");
        assert!(
            !picked.iter().any(|index| leaf.items[*index].gone),
            "{what}"
        );
        match leaf.chosen {
            Some(lead) => assert!(picked.contains(&lead), "{what}: the lead is not chosen"),
            None => assert!(picked.is_empty(), "{what}: nothing leads"),
        }
    }

    fn assert_same(before: &Seen, after: &Seen, what: &str) {
        for (name, was) in before {
            let now = after.get(name);
            let now = now.unwrap_or_else(|| panic!("{what}: {name:?} vanished at once"));
            let far = [0, 1, 2, 3].map(|side| (now[side] - was[side]).abs());
            assert!(far[0].max(far[1]) < 0.6, "{what}: {name:?} jumped {far:?}");
            assert!(far[2].max(far[3]) < 0.02, "{what}: {name:?} blinked");
        }
        let new = after.keys().find(|name| !before.contains_key(*name));
        assert_eq!(new, None, "{what}: something appeared at once");
    }

    #[test]
    fn a_change_never_moves_anything_by_itself() {
        for seed in [12_345, 6, 78, 910] {
            live_through(seed);
        }
    }

    fn live_through(seed: u32) {
        let mut leaf = leaf(90);
        let (mut look, mut query) = (Look::default(), "");
        let mut dice = seed;
        let mut roll = |sides: u32| {
            dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (dice >> 16) % sides
        };
        for turn in 0..400 {
            let before = seen(&leaf);
            let what = match roll(9) {
                0 => {
                    query = ["", "1", "12", "5", "nothing"][roll(5) as usize];
                    leaf.dress(look, query);
                    "typing"
                }
                1 => {
                    look.sorting = Sorting {
                        order: [Order::Name, Order::Size][roll(2) as usize],
                        reversed: roll(2) == 1,
                    };
                    leaf.dress(look, query);
                    "sorting"
                }
                2 => {
                    look.list = !look.list;
                    leaf.fit(SIZE, look.list);
                    "switching the view"
                }
                3 => {
                    let least = u64::from(roll(20));
                    let mut entries = entries(90 - u64::from(roll(20)));
                    entries.retain(|entry| entry.size != least);
                    leaf.merge(entries, None);
                    leaf.dress(look, query);
                    "a change on the disk"
                }
                4 => {
                    let width = if leaf.plan.size == SIZE {
                        650.0
                    } else {
                        SIZE.0
                    };
                    if !look.list {
                        leaf.fit((width, SIZE.1), false);
                    }
                    "a new width"
                }
                5 => {
                    let keys = [Key::Down, Key::PageDown, Key::Up, Key::First];
                    leaf.stretch(keys[roll(4) as usize]);
                    "stretching"
                }
                6 => {
                    leaf.pick_all();
                    "choosing everything"
                }
                7 if leaf.count() > 0 => {
                    let slot = roll(leaf.count() as u32) as usize;
                    let index = leaf.slots[slot] as usize;
                    if roll(3) > 0 {
                        leaf.toggle(index);
                    } else {
                        leaf.reach(index, roll(2) == 1);
                    }
                    "choosing one more"
                }
                _ => {
                    leaf.walk([Key::Down, Key::Last, Key::Up, Key::First][roll(4) as usize]);
                    "walking"
                }
            };
            let what = format!("seed {seed}, turn {turn}, {what}");
            assert_same(&before, &seen(&leaf), &what);
            assert_picks_fit(&leaf, &what);
            for _ in 0..roll(60) {
                leaf.step(1.0 / 144.0);
            }
        }
        rest(&mut leaf);
        assert!(leaf.moving.is_empty());
        for (slot, index) in leaf.slots.iter().enumerate() {
            let item = &leaf.items[*index as usize];
            assert_eq!((item.x.value, item.y.value), leaf.plan.place(slot));
            assert_eq!(item.shown.value, 1.0);
            let marked = item.picked && leaf.sum().count > 1;
            assert_eq!(item.kept.value, f32::from(marked));
        }
    }

    #[test]
    fn a_band_scrolls_at_the_edge_and_stops_at_the_end() {
        let mut text = Text::new().unwrap();
        for list in [false, true] {
            let mut leaf = leaf(300);
            leaf.fit(SIZE, list);
            rest(&mut leaf);
            let mut symbols = Symbols::default();
            leaf.choose(Some(299), false);
            leaf.press_band((3.0, 3.0), true);
            leaf.drag_band((SIZE.0, SIZE.1 / 2.0));
            leaf.prepare(&mut text, &mut symbols);
            assert!(leaf.has_band() && leaf.rests());
            let few = leaf.sum().count;
            assert!((2..60).contains(&few), "{few}");
            leaf.drag_band((SIZE.0, SIZE.1 + 40.0));
            let mut frames = 0;
            while !leaf.rests() {
                leaf.step(1.0 / 144.0);
                leaf.prepare(&mut text, &mut symbols);
                frames += 1;
                assert!(frames < 9000);
            }
            assert_eq!(leaf.sum().count, 300);
            leaf.drag_band((3.5, 0.0));
            leaf.prepare(&mut text, &mut symbols);
            leaf.drop_band();
            rest(&mut leaf);
            assert!(leaf.sum().count < 300 && leaf.items[299].picked);
        }
    }

    #[test]
    fn a_band_in_the_list_starts_beside_a_name_but_not_on_it() {
        let mut text = Text::new().unwrap();
        let mut leaf = leaf(9);
        leaf.fit(SIZE, true);
        rest(&mut leaf);
        for (across, banded) in [(EDGE + 20.0, false), (EDGE + NAME_LEFT + 150.0, true)] {
            leaf.press_band((across, 20.0), false);
            leaf.drag_band((across, 80.0));
            leaf.prepare(&mut text, &mut Symbols::default());
            assert_eq!(leaf.has_band(), banded);
            assert_eq!(leaf.sum().count, if banded { 3 } else { 0 });
            leaf.drop_band();
        }
    }

    #[test]
    fn another_width_or_view_keeps_the_place_in_the_list() {
        let shapes = [
            (400.0, false),
            (790.0, true),
            (1500.0, false),
            (520.0, true),
        ];
        for (width, list) in shapes {
            let mut leaf = leaf(900);
            leaf.scroll.leap(9000.0);
            let slots = leaf.in_view();
            let kept = leaf.slots[slots.start + leaf.plan.columns] as usize;
            let top = |leaf: &Leaf, item: usize| leaf.items[item].y.value - leaf.scroll.offset();
            let before = top(&leaf, kept);
            leaf.fit((width, SIZE.1), list);
            rest(&mut leaf);
            let moved = (top(&leaf, kept) - before).abs();
            assert!(moved < SIZE.1 / 2.0, "{width}: moved by {moved}");
            let slots = leaf.in_view();
            let last = leaf.slots[slots.end - 1 - leaf.plan.columns] as usize;
            leaf.choose(Some(last), false);
            leaf.fit(SIZE, !list);
            rest(&mut leaf);
            let top = top(&leaf, last);
            let bottom = top + leaf.plan.step();
            assert!(top >= 0.0 && bottom <= SIZE.1, "{width}: {top} to {bottom}");
        }
    }

    #[test]
    fn pointing_finds_what_is_drawn_there() {
        for list in [false, true] {
            let mut leaf = leaf(40);
            leaf.fit(SIZE, list);
            rest(&mut leaf);
            leaf.scroll.leap(90.0);
            for index in 0..40 {
                let Some([x, y, width, height]) = leaf.icon_of(index) else {
                    continue;
                };
                let middle = (x + width / 2.0, y + height / 2.0);
                assert_eq!(leaf.under(middle), Some(index));
            }
            assert_eq!(leaf.under((2.0, 100.0)), None);
            assert_eq!(leaf.under((400.0, 9000.0)), None);
        }
    }

    #[test]
    fn arrows_stay_inside_and_keep_their_column() {
        let mut leaf = leaf(20);
        let mut walk = |keys: &[Key]| {
            for key in keys {
                leaf.walk(*key);
            }
            leaf.items[leaf.chosen.unwrap()].slot.unwrap()
        };
        assert_eq!(walk(&[Key::Down]), 0);
        assert_eq!(walk(&[Key::Up, Key::Left]), 0);
        assert_eq!(walk(&[Key::Right, Key::Down]), 7);
        assert_eq!(walk(&[Key::Down, Key::Down]), 19);
        assert_eq!(walk(&[Key::Down, Key::Right]), 19);
        assert_eq!(walk(&[Key::PageUp]), 1);
        assert_eq!(walk(&[Key::PageDown]), 19);
        assert_eq!(walk(&[Key::First]), 0);
        assert_eq!(walk(&[Key::Last]), 19);
        assert_eq!(leaf.count(), 20);
        leaf.dress(Look::default(), "nothing");
        assert_eq!(leaf.chosen, None);
        leaf.walk(Key::Down);
        assert_eq!(leaf.chosen, None);
    }

    #[test]
    fn long_names_keep_their_ending() {
        let mut text = Text::new().unwrap();
        let name = "A very long name for a report that nobody will ever finish, version 3.docx";
        let look = style(12.5, Weight::MEDIUM, [0; 4], Align::Center);
        let mut label = |name: &str| label(&mut text, name, look, LABEL_ROOM);
        let lines = label(name);
        assert_eq!(lines.len(), 2);
        assert!(name.starts_with(&lines[0]));
        let end = lines[1].strip_prefix('…').unwrap();
        assert!(name.ends_with(end) && end.ends_with("3.docx"), "{end}");
        assert_eq!(label("short"), ["short"]);
        assert_eq!(label(&"a".repeat(200)).len(), 2);
        for line in &lines {
            assert!(text.width(line, look) <= LABEL_ROOM + 0.5);
        }
    }

    #[test]
    fn only_pictures_in_view_are_asked_for_and_only_once() {
        let mut entries = entries(200);
        let kinds = Kinds::load();
        for entry in entries.iter_mut().step_by(2) {
            entry.name.push(".png");
            entry.kind = kinds.of("a.png");
        }
        let mut leaf = Leaf::new("/".into(), entries, Sorting::default(), None);
        leaf.dress(Look::default(), "");
        leaf.fit(SIZE, false);
        let wishes = leaf.wishes().unwrap();
        assert!(!wishes.is_empty() && wishes.len() <= 20, "{}", wishes.len());
        assert!(wishes.iter().all(|wish| wish.kind == "image/png"));
        assert!(leaf.wishes().is_none());
        leaf.receive(&wishes[0], None);
        leaf.scroll.leap(4000.0);
        assert!(!leaf.wishes().unwrap().contains(&wishes[1]));
        leaf.scroll.leap(0.0);
        let again = leaf.wishes().unwrap();
        assert!(!again.contains(&wishes[0]) && again.contains(&wishes[1]));
    }
}
