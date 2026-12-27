use cosmic_text::Weight;

use crate::{
    app::{Key, Point},
    config::INK_CHOSEN,
    sheet::{Frame, Sheet},
    spring::{Glider, Spring},
    text::Align,
    theme::theme,
    widgets::{holds, lift, style},
};

const WIDTH: f32 = 236.0;
const ROW: f32 = 30.0;
const GAP: f32 = 11.0;
const INSET: f32 = 6.0;
const RADIUS: f32 = 12.0;
const RISE: f32 = 8.0;
const AWAY: f32 = 8.0;

pub struct Row<Id> {
    pub id: Id,
    pub name: &'static str,
    pub key: &'static str,
    pub apart: bool,
}

pub struct Menu<Id> {
    rows: Vec<(Row<Id>, f32)>,
    frame: Frame,
    open: Spring,
    marked: Option<usize>,
    mark: Glider,
    mark_shown: Spring,
}

impl<Id: Copy> Menu<Id> {
    pub fn new((x, y): Point, rows: Vec<Row<Id>>, (width, height): (f32, f32)) -> Self {
        let mut down = INSET;
        let rows: Vec<(Row<Id>, f32)> = rows
            .into_iter()
            .map(|row| {
                down += if row.apart { GAP } else { 0.0 };
                down += ROW;
                (row, down - ROW)
            })
            .collect();
        let tall = down + INSET;
        let left = x.min(width - WIDTH - AWAY).max(AWAY).round();
        let top = if y + tall + AWAY > height {
            y - tall
        } else {
            y
        };
        let top = top.max(AWAY).round();
        let mut menu = Self {
            rows,
            frame: [left, top, WIDTH, tall],
            open: Spring::default(),
            marked: None,
            mark: Glider::default(),
            mark_shown: Spring::default(),
        };
        menu.open.set_target(1.0);
        menu
    }

    pub fn is_open(&self) -> bool {
        self.open.target() == 1.0
    }

    pub fn close(&mut self) {
        self.open.set_target(0.0);
    }

    pub fn closed(&self) -> bool {
        self.open.rests_at(false)
    }

    fn row(&self, index: usize) -> Frame {
        let [x, y, width, _] = self.frame;
        let (_, down) = &self.rows[index];
        [x + INSET, y + down, width - INSET * 2.0, ROW]
    }

    fn mark(&mut self, index: Option<usize>) {
        if index == self.marked {
            return;
        }
        self.marked = index;
        self.mark_shown.set_target(f32::from(index.is_some()));
        if let Some(index) = index {
            let row = self.row(index);
            if self.mark_shown.value < 0.02 {
                self.mark.jump(row);
            } else {
                self.mark.head_to(row);
            }
        }
    }

    fn under(&self, at: Point) -> Option<usize> {
        (0..self.rows.len()).find(|index| holds(self.row(*index), at))
    }

    pub fn point(&mut self, at: Point) {
        self.mark(self.under(at));
    }

    pub fn press(&mut self, at: Point) -> Option<Id> {
        let row = self.under(at);
        if row.is_some() || !holds(self.frame, at) {
            self.close();
        }
        row.map(|row| self.rows[row].0.id)
    }

    pub fn key(&mut self, key: Key) -> Option<Id> {
        let last = self.rows.len() - 1;
        match key {
            Key::Down | Key::Next => {
                let next = self.marked.map_or(0, |row| (row + 1) % (last + 1));
                self.mark(Some(next));
            }
            Key::Up | Key::Previous => {
                let next = self.marked.and_then(|row| row.checked_sub(1));
                self.mark(Some(next.unwrap_or(last)));
            }
            Key::First => self.mark(Some(0)),
            Key::Last => self.mark(Some(last)),
            Key::Press | Key::Space => {
                let row = self.marked?;
                self.close();
                return Some(self.rows[row].0.id);
            }
            _ => self.close(),
        }
        None
    }

    pub fn step(&mut self, elapsed: f32) {
        self.open.step(elapsed);
        self.mark.step(elapsed);
        self.mark_shown.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.open.settled() && self.mark.settled() && self.mark_shown.settled()
    }

    pub fn draw(&self, sheet: &mut Sheet) {
        let theme = theme();
        let open = self.open.value.clamp(0.0, 1.0);
        let before = (sheet.opacity, sheet.shift);
        sheet.opacity *= open;
        sheet.shift.1 -= (RISE * (1.0 - open)).round();
        let [x, _, width, _] = self.frame;
        lift(sheet, self.frame, RADIUS, 1.0);
        let marked = self.mark_shown.value.clamp(0.0, 1.0);
        let mark = self.mark.frame();
        sheet.panel(mark, RADIUS - INSET, theme.text, INK_CHOSEN * marked);
        for (index, (row, _)) in self.rows.iter().enumerate() {
            let [left, top, across, _] = self.row(index);
            if row.apart {
                let line = [
                    x + INSET + 6.0,
                    top - GAP / 2.0 - 0.5,
                    width - INSET * 2.0 - 12.0,
                    1.0,
                ];
                sheet.panel(line, 0.0, theme.text, 0.1);
            }
            let middle = top + ROW / 2.0;
            let look = style(13.0, Weight::MEDIUM, theme.text, Align::Start);
            sheet.text(row.name, (left + 10.0, middle), look, 1.0);
            let look = style(12.0, Weight::MEDIUM, theme.muted, Align::End);
            sheet.text(row.key, (left + across - 10.0, middle), look, 1.0);
        }
        (sheet.opacity, sheet.shift) = before;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(at: Point) -> Menu<char> {
        let row = |id, apart| Row {
            id,
            name: "",
            key: "",
            apart,
        };
        let rows = vec![row('a', false), row('b', true), row('c', false)];
        Menu::new(at, rows, (600.0, 400.0))
    }

    #[test]
    fn it_stays_inside_the_window_and_answers_where_it_is_drawn() {
        let far = menu((590.0, 390.0));
        let [x, y, width, height] = far.frame;
        assert!(x + width <= 600.0 && y + height <= 400.0);
        let mut near = menu((100.0, 100.0));
        assert_eq!(
            near.press((110.0, 100.0 + INSET + ROW + GAP + 2.0)),
            Some('b')
        );
        assert!(!near.is_open());
        let mut near = menu((100.0, 100.0));
        let gap = (110.0, 100.0 + INSET + ROW + GAP / 2.0);
        assert_eq!((near.press(gap), near.is_open()), (None, true));
        assert_eq!((near.press((10.0, 10.0)), near.is_open()), (None, false));
    }

    #[test]
    fn the_keyboard_reaches_every_row() {
        let mut menu = menu((0.0, 0.0));
        assert_eq!(menu.key(Key::Press), None);
        assert!(menu.is_open());
        menu.key(Key::Up);
        assert_eq!(menu.marked, Some(2));
        menu.key(Key::Down);
        menu.key(Key::Down);
        assert_eq!(menu.key(Key::Press), Some('b'));
        assert!(!menu.is_open());
    }
}
