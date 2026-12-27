use cosmic_text::Weight;

use crate::{
    canvas::{STAR_TURN, star},
    config::{INK_CHOSEN, INK_HEAT, Rgba},
    sheet::{Frame, Sheet},
    spring::Spring,
    text::Align,
    theme::{shade, theme},
    widgets::{INSET, Icon, float, icon_sized, lift, style},
};

const TOP: f32 = 4.0;
const WIDTHS: (f32, f32) = (66.0, 206.0);
const AROUND: f32 = 8.0;
const HEADINGS: (f32, f32) = (12.0, 27.0);
const STEPS: (f32, f32) = (20.0, 32.0);
const BETWEEN: f32 = 2.0;
const QUIET: f32 = 0.5;
const NAME_ROOM: f32 = WIDTHS.1 - INSET - 60.0 - 12.0;

pub struct Side {
    wide: f32,
    panel: Frame,
    step: f32,
    tops: Vec<f32>,
    headings: Vec<(&'static str, f32)>,
}

pub struct Row<'a> {
    pub name: &'a str,
    pub icon: Icon,
    pub heat: f32,
}

fn between((from, to): (f32, f32), share: f32) -> f32 {
    from + (to - from) * share
}

impl Side {
    pub fn across(wide: f32) -> f32 {
        between(WIDTHS, wide)
    }

    pub fn new(height: f32, groups: &[Option<&'static str>], wide: f32) -> Self {
        let across = Self::across(wide) - INSET;
        let panel = [INSET, TOP, across, (height - TOP - INSET).max(1.0)];
        let starts = |index: usize| {
            groups[index].filter(|_| index == 0 || groups[index] != groups[index - 1])
        };
        let named = (0..groups.len()).filter_map(starts).count();
        let heading = |first: bool| match first {
            true => between((0.0, HEADINGS.1), wide),
            false => between(HEADINGS, wide),
        };
        let free = panel[3] - AROUND * 2.0 - HEADINGS.1 * named as f32;
        let step = (free / groups.len().max(1) as f32).clamp(STEPS.0, STEPS.1);
        let mut side = Self {
            wide: wide.clamp(0.0, 1.0),
            panel,
            step: step.floor(),
            tops: Vec::with_capacity(groups.len()),
            headings: Vec::with_capacity(named),
        };
        let mut down = TOP + AROUND;
        for index in 0..groups.len() {
            if let Some(name) = starts(index) {
                down += heading(index == 0);
                side.headings.push((name, down - HEADINGS.1));
            }
            side.tops.push(down);
            down += side.step;
        }
        side
    }

    fn row_at(&self, top: f32) -> Frame {
        let [x, _, width, _] = self.panel;
        [x + 6.0, top, width - 12.0, self.step - BETWEEN]
    }

    pub fn row(&self, index: usize) -> Frame {
        self.row_at(self.tops[index])
    }

    fn mark(&self, at: f32) -> Option<Frame> {
        let last = self.tops.len().checked_sub(1)?;
        let at = at.clamp(0.0, last as f32);
        let near = at as usize;
        let (from, to) = (self.tops[near], self.tops[(near + 1).min(last)]);
        Some(self.row_at(between((from, to), at.fract())))
    }

    pub fn draw<'a>(
        &self,
        sheet: &mut Sheet,
        rows: impl Iterator<Item = Row<'a>>,
        (ground, at): (Rgba, f32),
    ) {
        let theme = theme();
        float(sheet, self.panel, ground);
        let Some(mark) = self.mark(at) else { return };
        let radius = theme.corners.min(8.0);
        let left = self.panel[0];
        sheet.panel(mark, radius, theme.text, INK_CHOSEN);
        let middle = mark[1] + mark[3] / 2.0;
        let turn = at * STAR_TURN;
        let place = (left + between((15.0, 19.0), self.wide), middle);
        sheet.path(star(place, 5.0, turn), None, theme.accent, 1.0);
        let named = ((self.wide - 0.4) / 0.6).clamp(0.0, 1.0);
        for (words, top) in &self.headings {
            let look = style(11.5, Weight::SEMIBOLD, theme.muted, Align::Start);
            let at = (left + 14.0, top + HEADINGS.1 / 2.0 + 1.0);
            sheet.text(words, at, look, 0.85 * named);
        }
        for (Row { name, icon, heat }, top) in rows.zip(&self.tops) {
            let frame = self.row_at(*top);
            sheet.panel(frame, radius, theme.text, INK_HEAT * heat);
            let near = (1.0 - (top - mark[1]).abs() / self.step).clamp(0.0, 1.0);
            let strength = QUIET + (1.0 - QUIET) * near.max(heat).min(1.0);
            let color = shade(theme.muted, theme.text, strength);
            let middle = top + frame[3] / 2.0;
            let at = (left + between((37.0, 42.0), self.wide), middle);
            icon_sized(sheet, icon, at, 0.92, (color, 1.0));
            let look = style(13.0, Weight::MEDIUM, color, Align::Start);
            sheet.within(self.panel, |sheet| {
                let at = (left + 60.0, middle);
                sheet.text_within(name, at, look, NAME_ROOM, named);
            });
        }
    }
}

#[derive(Default)]
pub struct Notice {
    words: String,
    shown: Spring,
}

impl Notice {
    pub fn tell(&mut self, words: String) {
        self.words = words;
        self.shown.set_target(1.0);
    }

    pub fn hush(&mut self) {
        self.shown.set_target(0.0);
    }

    pub fn step(&mut self, elapsed: f32) {
        self.shown.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.shown.settled()
    }

    #[cfg(test)]
    pub fn read(&self) -> (&str, f32) {
        (&self.words, self.shown.value)
    }

    pub fn draw(&self, sheet: &mut Sheet, (left, width, height): (f32, f32, f32)) {
        let shown = self.shown.value.clamp(0.0, 1.0);
        if shown <= 0.0 {
            return;
        }
        let look = style(13.0, Weight::SEMIBOLD, theme().text, Align::Center);
        let most = width - 60.0;
        let across = sheet.width(&self.words, look).min(most);
        let middle = left + width / 2.0;
        let y = height - 30.0 + 20.0 * (1.0 - shown);
        let frame = [middle - across / 2.0 - 16.0, y - 17.0, across + 32.0, 34.0];
        lift(sheet, frame, 17.0, shown);
        sheet.text_within(&self.words, (middle, y), look, most, shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups(count: usize) -> Vec<Option<&'static str>> {
        let name = |index| {
            if index + 2 < count {
                "Favorites"
            } else {
                "Locations"
            }
        };
        (0..count).map(|index| Some(name(index))).collect()
    }

    #[test]
    fn a_list_without_groups_starts_at_the_top() {
        let side = Side::new(560.0, &[None; 4], 1.0);
        assert!(side.headings.is_empty());
        assert_eq!(side.row(0)[1], TOP + AROUND);
        assert!(side.row(3)[1] < side.row(0)[1] + STEPS.1 * 4.0);
    }

    #[test]
    fn every_place_fits_even_in_the_lowest_window() {
        for (count, height) in [(2, 420.0), (9, 420.0), (14, 420.0), (9, 1000.0)] {
            for wide in [0.0, 0.5, 1.0] {
                let side = Side::new(height, &groups(count), wide);
                let last = side.row(count - 1);
                assert!(last[1] + last[3] <= height - INSET, "{count} in {height}");
                assert_eq!(side.headings.len(), if count > 2 { 2 } else { 1 });
                for index in 1..count {
                    assert!(side.row(index)[1] >= side.row(index - 1)[1] + side.step);
                }
            }
        }
        assert!(Side::new(420.0, &[], 1.0).mark(0.0).is_none());
    }

    #[test]
    fn the_star_passes_every_place_on_its_way() {
        let side = Side::new(620.0, &groups(6), 1.0);
        for index in 0..6 {
            assert_eq!(side.mark(index as f32).unwrap(), side.row(index));
        }
        let mut before = 0.0;
        for step in 0..=50 {
            let [_, top, ..] = side.mark(step as f32 / 10.0).unwrap();
            assert!(top > before);
            before = top;
        }
        assert_eq!(side.mark(9.0), side.mark(5.0));
    }
}
