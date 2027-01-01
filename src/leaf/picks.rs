use std::{collections::HashSet, ffi::OsStr};

use super::{BIG_TOP, Item, LABEL_LINE, LABEL_TOP, Leaf, NAME_LEFT, Plan, glyphs, icon_at};
use crate::{
    app::{Key, Point},
    folder::Shape,
    sheet::{Frame, Sheet},
    spring::Spring,
    text::{Align, Text},
    theme::theme,
    widgets::holds,
};

const NUDGE: f32 = 4.0;
const PULL: f32 = 12.0;
const FARTHEST: f32 = 120.0;
const PAST_NAME: f32 = 8.0;
const BAND: (f32, f32) = (0.09, 0.3);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sum {
    pub count: usize,
    pub folders: usize,
    pub bytes: Option<u64>,
}

struct Band {
    from: Point,
    at: Point,
    pull: f32,
    begun: bool,
}

#[derive(Default)]
pub struct Picks {
    pub anchor: Option<usize>,
    sum: Sum,
    many: Spring,
    band: Option<Band>,
    grabbed: bool,
    lean: f32,
    frame: Frame,
    shown: Spring,
}

impl Picks {
    pub fn many(&self) -> f32 {
        self.many.value.clamp(0.0, 1.0)
    }

    pub fn step(&mut self, elapsed: f32) {
        self.many.step(elapsed);
        self.shown.step(elapsed);
    }

    pub fn pulls(&self) -> bool {
        self.lean != 0.0 || self.band.as_ref().is_some_and(|band| band.pull != 0.0)
    }

    pub fn settled(&self) -> bool {
        self.many.settled() && self.shown.settled()
    }

    pub fn draw(&self, sheet: &mut Sheet) {
        let shown = self.shown.value.clamp(0.0, 1.0);
        let ink = theme().text;
        let [x, y, width, height] = self.frame;
        let (right, bottom, inner) = (x + width - 1.0, y + height - 1.0, height - 2.0);
        sheet.panel(self.frame, 0.0, ink, BAND.0 * shown);
        for edge in [
            [x, y, width, 1.0],
            [x, bottom, width, 1.0],
            [x, y + 1.0, 1.0, inner],
            [right, y + 1.0, 1.0, inner],
        ] {
            sheet.panel(edge, 0.0, ink, BAND.1 * shown);
        }
    }
}

impl Plan {
    fn core(&self, place: Point) -> Frame {
        if self.list {
            return self.frame(place);
        }
        let [x, y, side, _] = icon_at(place, self.grid, 0.0);
        [x, y, side, LABEL_TOP + LABEL_LINE / 2.0 - BIG_TOP]
    }
}

fn meet([x, y, width, height]: Frame, [left, top, across, down]: Frame) -> bool {
    x < left + across && left < x + width && y < top + down && top < y + height
}

impl Leaf {
    pub fn picked(&self) -> Vec<usize> {
        let shown = self.slots.iter().map(|index| *index as usize);
        shown.filter(|index| self.items[*index].picked).collect()
    }

    pub fn first_picked(&self, most: usize) -> Vec<usize> {
        let shown = self.slots.iter().map(|index| *index as usize);
        let picked = shown.filter(|index| self.items[*index].picked);
        picked.take(most).collect()
    }

    pub fn sum(&self) -> Sum {
        self.picks.sum
    }

    pub fn choose(&mut self, item: Option<usize>, reveal: bool) {
        self.pick(item.as_slice(), reveal);
    }

    pub fn pick(&mut self, chosen: &[usize], reveal: bool) {
        for item in &mut self.items {
            item.picked = false;
        }
        for index in chosen {
            self.items[*index].picked = true;
        }
        self.picks.anchor = chosen.first().copied();
        self.lead(self.picks.anchor);
        if reveal {
            self.reveal_chosen();
        }
    }

    pub fn pick_all(&mut self) {
        let all: Vec<usize> = self.slots.iter().map(|index| *index as usize).collect();
        let lead = self.chosen;
        self.pick(&all, false);
        self.lead(lead.or(self.chosen));
    }

    pub fn toggle(&mut self, index: usize) {
        let item = &mut self.items[index];
        item.picked = !item.picked;
        let lead = if item.picked {
            Some(index)
        } else {
            let slot = |index: usize| self.items[index].slot.unwrap_or_default();
            let far = |other: &usize| slot(*other).abs_diff(slot(index));
            self.picked().into_iter().min_by_key(far)
        };
        self.picks.anchor = Some(index);
        self.lead(lead);
    }

    pub fn reach(&mut self, index: usize, keep: bool) {
        let anchor = self.picks.anchor.or(self.chosen).unwrap_or(index);
        let slot = |index: usize| self.items[index].slot;
        let Some((from, to)) = slot(anchor).zip(slot(index)) else {
            return self.choose(Some(index), false);
        };
        let range = from.min(to)..=from.max(to);
        for item in &mut self.items {
            let inside = item.slot.is_some_and(|slot| range.contains(&slot));
            item.picked = inside || keep && item.picked;
        }
        self.picks.anchor = Some(anchor);
        self.lead(Some(index));
    }

    pub fn walk(&mut self, key: Key) {
        if let Some(next) = self.next(key) {
            self.choose(Some(next), true);
        }
    }

    pub fn stretch(&mut self, key: Key) {
        if let Some(next) = self.next(key) {
            self.reach(next, false);
            self.reveal_chosen();
        }
    }

    pub fn step_aside(&mut self) {
        let left = |index: &&u32| !self.items[**index as usize].picked;
        let last = self.picked().last().and_then(|last| self.items[*last].slot);
        let near = last.and_then(|last| {
            let (before, after) = self.slots.split_at(last);
            after.iter().find(left).or(before.iter().rev().find(left))
        });
        let near = near.map(|index| *index as usize);
        self.choose(near, true);
    }

    pub fn named(&self, names: &HashSet<&OsStr>) -> Vec<usize> {
        let wanted = |item: &Item| !item.gone && names.contains(&*item.entry.name);
        let found = self.items.iter().enumerate();
        let found = found.filter(|(_, item)| wanted(item));
        let mut found: Vec<usize> = found.map(|(index, _)| index).collect();
        found.sort_by_key(|index| self.items[*index].slot);
        found
    }

    pub(super) fn mend_picks(&mut self) {
        if !self.items.iter().any(|item| item.picked) {
            return;
        }
        let mut shown = vec![false; self.items.len()];
        for index in &self.slots {
            shown[*index as usize] = true;
        }
        for (item, shown) in self.items.iter_mut().zip(shown) {
            item.picked &= shown && !item.gone;
        }
        let first = self.picked().first().copied();
        let kept = |index: &usize| self.items[*index].picked;
        self.picks.anchor = self.picks.anchor.filter(kept).or(first);
        self.chosen = self.chosen.filter(kept).or(first);
        self.show_picks();
    }

    pub fn lead(&mut self, item: Option<usize>) {
        self.chosen = item;
        self.show_picks();
        self.follow_mark();
    }

    fn reveal_chosen(&mut self) {
        if let Some(slot) = self.chosen.and_then(|index| self.items[index].slot) {
            self.reveal(slot);
        }
    }

    fn show_picks(&mut self) {
        let mut sum = Sum {
            bytes: Some(0),
            ..Sum::default()
        };
        for Item { entry, .. } in self.items.iter().filter(|item| item.picked) {
            let own = (entry.shape == Shape::File).then_some(entry.size);
            sum.count += 1;
            sum.folders += usize::from(entry.shape == Shape::Folder);
            sum.bytes = sum.bytes.zip(own).map(|(bytes, own)| bytes + own);
        }
        let count = sum.count;
        self.picks.sum = sum;
        self.picks.many.set_target(f32::from(count > 1));
        let seen = self.seen();
        for index in 0..self.items.len() {
            let item = &mut self.items[index];
            let target = f32::from(count > 1 && item.picked);
            if item.kept.target() == target {
                continue;
            }
            if item.shown.value > 0.0 && seen.contains(&item.y.value) {
                item.kept.set_target(target);
                self.touch(index);
            } else {
                item.kept.jump(target);
            }
        }
    }

    pub fn press_band(&mut self, (x, y): Point, keep: bool) {
        for item in &mut self.items {
            item.based = keep && item.picked;
        }
        self.picks.band = Some(Band {
            from: (x, y + self.scroll.offset()),
            at: (x, y),
            pull: 0.0,
            begun: false,
        });
    }

    pub fn drag_band(&mut self, (x, y): Point) {
        let (width, height) = self.plan.size;
        if let Some(band) = &mut self.picks.band {
            let past = y.min(0.0) + (y - height).max(0.0);
            band.pull = past.clamp(-FARTHEST, FARTHEST) * PULL;
            band.at = (x.clamp(0.0, width), y.clamp(0.0, height));
        }
    }

    pub fn drop_band(&mut self) {
        self.picks.band = None;
        self.picks.shown.set_target(0.0);
    }

    pub fn take_grab(&mut self) -> bool {
        std::mem::take(&mut self.picks.grabbed)
    }

    pub fn lean(&mut self, speed: f32) {
        self.picks.lean = speed;
    }

    pub fn has_band(&self) -> bool {
        self.picks.band.as_ref().is_some_and(|band| band.begun)
    }

    pub(super) fn pull(&mut self, elapsed: f32) {
        let Picks { band, lean, .. } = &mut self.picks;
        let speed = *lean + band.as_ref().map_or(0.0, |band| band.pull);
        if speed == 0.0 {
            return;
        }
        let before = self.scroll.offset();
        self.scroll.leap(before + speed * elapsed);
        let stuck = self.scroll.offset() == before;
        if let Some(band) = band.as_mut().filter(|band| !band.begun || stuck) {
            band.pull = 0.0;
        }
        if stuck {
            *lean = 0.0;
        }
    }

    pub(super) fn spread_band(&mut self, text: &mut Text) {
        let Some(band) = &self.picks.band else { return };
        let (from, begun) = (band.from, band.begun);
        let to = (band.at.0, band.at.1 + self.scroll.offset());
        let (across, down) = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
        if !begun {
            if across.hypot(down) < NUDGE {
                return;
            }
            if self.grabs(from, text) {
                self.picks.band = None;
                self.picks.grabbed = true;
                return;
            }
        }
        let frame = [from.0.min(to.0), from.1.min(to.1), across, down];
        let mut changed = false;
        for item in &mut self.items {
            let core = item.slot.map(|slot| self.plan.core(self.plan.place(slot)));
            let picked = item.based || core.is_some_and(|core| meet(core, frame));
            changed |= std::mem::replace(&mut item.picked, picked) != picked;
        }
        self.picks.frame = frame;
        self.picks.shown.set_target(1.0);
        if let Some(band) = &mut self.picks.band {
            band.begun = true;
        }
        if changed {
            let picked = self.picked();
            let lead = self.chosen.filter(|index| self.items[*index].picked);
            let lead = lead.or(picked.first().copied());
            self.picks.anchor = lead;
            self.lead(lead);
        }
    }

    fn grabs(&self, at: Point, text: &mut Text) -> bool {
        let Some(slot) = self.plan.slot(at).filter(|slot| *slot < self.slots.len()) else {
            return false;
        };
        let place = self.plan.place(slot);
        if !self.plan.list {
            return holds(self.plan.core(place), at);
        }
        let name = self.items[self.slots[slot] as usize].entry.words();
        let name = text.width(&name, glyphs([0; 4], Align::Start));
        let end = place.0 + NAME_LEFT + name.min(self.name_room()) + PAST_NAME;
        holds(self.plan.frame(place), at) && at.0 < end
    }
}
