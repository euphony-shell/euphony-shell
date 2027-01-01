use std::{f32::consts::PI, path::Path};

use cosmic_text::Weight;
use tiny_skia::{Path as Outline, PathBuilder};

use super::{BAR, FOOT, HEAD, Index, ORDERS, Spot};
use crate::{
    app::Point,
    config::{INK_CHOSEN, INK_HEAT, INK_LINE, INK_REST, Rgba},
    folder::Order,
    leaf::{Column, EDGE, Leaf, NAME_LEFT, columns},
    paths::shown,
    rooms::{Room, name_of},
    sheet::{Frame, Sheet},
    spring::Spring,
    text::{Align, Style, Text},
    theme::{shade, theme},
    widgets::{Icon, icon_sized, style},
};

const TALL: f32 = 30.0;
const RADIUS: f32 = TALL / 2.0;
const NAV: f32 = 62.0;
const VIEW: f32 = 72.0;
const TOGGLE: f32 = 36.0;
const EMPTY: f32 = 108.0;
const SEARCH: (f32, f32) = (36.0, 176.0);
const APART: f32 = 8.0;
const TITLE_APART: f32 = 14.0;
const QUERY_LEFT: f32 = 31.0;
const QUERY_RIGHT: f32 = 26.0;
const ARROW_ROOM: f32 = 18.0;
const CRUMB_ICON: f32 = 20.0;
const CRUMB_ROOM: f32 = 180.0;
const FADE: (f32, usize) = (2.0, 5);

pub(super) struct Bar {
    pub back: Frame,
    pub forward: Frame,
    pub view: Frame,
    pub toggle: Frame,
    pub empty: Frame,
    pub fits: f32,
    pub search: Frame,
    pub clear: Frame,
    title: (f32, f32),
}

pub(super) struct Crumb {
    pub name: String,
    pub folder: std::path::PathBuf,
    pub frame: Frame,
    icon: Icon,
    x: Spring,
    shown: Spring,
}

impl Bar {
    pub fn new((left, width): (f32, f32), seek: f32, [toggle, empty]: [f32; 2]) -> Self {
        let (left, right) = (left + EDGE, width - EDGE);
        let top = (BAR - TALL) / 2.0;
        let across = SEARCH.0 + (SEARCH.1 - SEARCH.0) * seek;
        let search = right - across;
        let toggled = search - (TOGGLE + APART) * toggle;
        let view = toggled - APART - VIEW;
        let title = left + NAV + TITLE_APART;
        let emptied = view - APART - EMPTY;
        let fits = ((emptied - left - NAV - APART) / 24.0).clamp(0.0, 1.0);
        let until = view - (EMPTY + APART) * empty * fits;
        Self {
            back: [left, top, NAV / 2.0, TALL],
            forward: [left + NAV / 2.0, top, NAV / 2.0, TALL],
            view: [view, top, VIEW, TALL],
            toggle: [toggled, top, TOGGLE, TALL],
            empty: [emptied, top, EMPTY, TALL],
            fits,
            search: [search, top, across, TALL],
            clear: [right - QUERY_RIGHT, top + 4.0, TALL - 8.0, TALL - 8.0],
            title: (title, (until - TITLE_APART - title).max(1.0)),
        }
    }
}

impl Crumb {
    pub fn step(&mut self, elapsed: f32) {
        self.x.step_pixels(elapsed);
        self.shown.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.x.settled() && self.shown.settled()
    }

    pub fn gone(&self) -> bool {
        self.shown.rests_at(false)
    }
}

pub(super) fn facts_room(stage: f32) -> f32 {
    (stage * 0.45).clamp(120.0, 270.0)
}

fn crumb_style(color: Rgba) -> Style {
    style(12.5, Weight::MEDIUM, color, Align::Start)
}

fn order_style(color: Rgba) -> Style {
    style(12.0, Weight::SEMIBOLD, color, Align::Start)
}

fn query_style(color: Rgba) -> Style {
    style(13.0, Weight::MEDIUM, color, Align::Start)
}

fn middle([x, y, width, height]: Frame) -> Point {
    (x + width / 2.0, y + height / 2.0)
}

fn inside([x, y, width, height]: Frame) -> Frame {
    [x + 2.0, y + 2.0, width - 4.0, height - 4.0]
}

fn arrow((x, y): Point, turn: f32) -> Option<Outline> {
    let mut path = PathBuilder::new();
    let at = |across: f32, down: f32| {
        let (sin, cos) = turn.sin_cos();
        (x + across * cos - down * sin, y + across * sin + down * cos)
    };
    let points = [(-3.5, -1.75), (0.0, 1.75), (3.5, -1.75)].map(|(x, y)| at(x, y));
    path.move_to(points[0].0, points[0].1);
    path.line_to(points[1].0, points[1].1);
    path.line_to(points[2].0, points[2].1);
    path.finish()
}

fn ways(folder: &Path) -> Vec<&Path> {
    let names_itself = |folder: &Path| {
        let own = folder.file_name().map(shown);
        own.is_none_or(|own| own != name_of(folder))
    };
    let mut ways = Vec::new();
    for folder in folder.ancestors() {
        ways.push(folder);
        if names_itself(folder) {
            break;
        }
    }
    ways
}

fn icon_for(rooms: &[Room], folder: &Path) -> Icon {
    let room = rooms.iter().find(|room| room.path == folder);
    room.map_or(Icon::Folder, |room| room.icon)
}

impl Index {
    pub(super) fn find_crumbs(&mut self, text: &mut Text) {
        let Some(leaf) = &self.leaf else { return };
        let look = crumb_style([0; 4]);
        let [left, _, stage, _] = self.stage();
        let room = stage - EDGE * 2.0 - facts_room(stage);
        let gap = text.width("›", look) + 14.0;
        let mut found = Vec::new();
        let mut taken = 0.0;
        for folder in ways(&leaf.folder) {
            let name = name_of(folder);
            let width = text.width(&name, look).min(CRUMB_ROOM) + CRUMB_ICON;
            if taken + width > room && !found.is_empty() {
                break;
            }
            taken += width + gap;
            found.push((name, folder.to_owned(), width.round()));
        }
        let mut old = std::mem::take(&mut self.crumbs);
        let (mut across, top) = (0.0, self.size.1 - FOOT + 6.0);
        for (name, folder, width) in found.into_iter().rev() {
            let known = old.iter().position(|crumb| crumb.folder == folder);
            let (mut x, mut shown) = known.map_or_else(Default::default, |known| {
                let crumb = old.swap_remove(known);
                (crumb.x, crumb.shown)
            });
            if known.is_none() {
                x.jump(across);
            }
            x.set_target(across);
            shown.set_target(1.0);
            self.crumbs.push(Crumb {
                icon: icon_for(&self.rooms, &folder),
                frame: [left + EDGE + across, top, width, FOOT - 12.0],
                name,
                folder,
                x,
                shown,
            });
            across += (width + gap).round();
        }
        for crumb in &mut old {
            crumb.shown.set_target(0.0);
        }
        self.old_crumbs.extend(old);
    }

    pub(super) fn measure_labels(&mut self, text: &mut Text) {
        let look = order_style([0; 4]);
        self.labels = ORDERS.map(|(_, name)| (text.width(name, look) + ARROW_ROOM).round());
    }

    pub(super) fn label(
        &self,
        index: usize,
        view: f32,
        (left, breadth): (f32, f32),
    ) -> (Frame, f32) {
        let across = self.labels[index];
        let before: f32 = self.labels[..index].iter().map(|across| across + 8.0).sum();
        let tile = EDGE + 4.0 + before;
        let columns = columns(breadth);
        let Column { place, shown } = match ORDERS[index].0 {
            Order::Name => Column {
                place: EDGE + NAME_LEFT,
                shown: 1.0,
            },
            Order::Changed => columns.changed,
            Order::Size => Column {
                place: columns.size.place - across + ARROW_ROOM,
                ..columns.size
            },
            Order::Kind => columns.kind,
        };
        let x = left + tile + (place - tile) * view;
        let shown = 1.0 + (shown - 1.0) * view;
        ([x, BAR, across, HEAD - 4.0], shown)
    }

    pub(super) fn draw_title(&self, sheet: &mut Sheet, bar: &Bar, leaf: &Leaf) {
        let look = style(16.0, Weight::SEMIBOLD, theme().text, Align::Start);
        let (left, room) = bar.title;
        let shown = ((room - 36.0) / 40.0).clamp(0.0, 1.0);
        let at = (left, BAR / 2.0);
        sheet.text_within(&name_of(&leaf.folder), at, look, room.round(), shown);
    }

    fn draw_tool(&self, sheet: &mut Sheet, spot: Spot, frame: Frame, (drawing, lit): (Icon, f32)) {
        let theme = theme();
        let (heat, depth) = (self.form.heat(spot), self.form.depth(spot));
        let inside = inside(frame);
        let warm = INK_HEAT * (heat + depth);
        sheet.panel(inside, inside[3] / 2.0, theme.text, warm);
        let strength = 0.35 + 0.65 * lit.max(heat).min(1.0);
        let color = shade(self.ground(), theme.text, strength);
        let size = 1.0 - 0.1 * depth;
        icon_sized(sheet, drawing, middle(frame), size, (color, 1.0));
    }

    pub(super) fn draw_bar(&self, sheet: &mut Sheet, bar: &Bar) {
        let theme = theme();
        let [x, y, ..] = bar.back;
        sheet.panel([x, y, NAV, TALL], RADIUS, theme.text, INK_REST);
        let split = [x + NAV / 2.0 - 0.5, y + 9.0, 1.0, TALL - 18.0];
        sheet.panel(split, 0.0, theme.text, INK_LINE);
        let ways = [
            (Spot::Back, bar.back, Icon::Before),
            (Spot::Forward, bar.forward, Icon::After),
        ];
        for (spot, frame, drawing) in ways {
            let lit = self.form.ready(spot) * 0.7;
            self.draw_tool(sheet, spot, frame, (drawing, lit));
        }
        self.draw_view(sheet, bar.view);
        self.draw_empty(sheet, bar);
        let ready = self.form.ready(Spot::Details);
        if ready > 0.0 {
            sheet.opacity = ready;
            let on = self.details.shown();
            sheet.panel(bar.toggle, RADIUS, theme.text, INK_REST);
            let pill = inside(bar.toggle);
            sheet.panel(pill, pill[3] / 2.0, theme.text, INK_CHOSEN * on);
            let lit = 0.4 + 0.6 * on;
            self.draw_tool(sheet, Spot::Details, bar.toggle, (Icon::Panel, lit));
            sheet.opacity = 1.0;
        }
        self.draw_search(sheet, bar);
        self.draw_labels(sheet);
    }

    fn draw_view(&self, sheet: &mut Sheet, frame: Frame) {
        let theme = theme();
        let at = self.form.shown(Spot::View).clamp(0.0, 1.0);
        let heat = self.form.heat(Spot::View);
        let [x, y, width, _] = frame;
        let half = width / 2.0;
        sheet.panel(frame, RADIUS, theme.text, INK_REST);
        let pill = inside([x + half * at, y, half, TALL]);
        sheet.panel(pill, pill[3] / 2.0, theme.text, INK_CHOSEN);
        for (index, drawing) in [Icon::Tiles, Icon::Rows].into_iter().enumerate() {
            let near = (1.0 - (index as f32 - at).abs()).clamp(0.0, 1.0);
            let strength = 0.6 + 0.4 * near.max(heat * 0.5);
            let color = shade(self.ground(), theme.text, strength);
            let center = (x + half * (index as f32 + 0.5), y + TALL / 2.0);
            let size = 0.9 - 0.08 * near * self.form.depth(Spot::View);
            icon_sized(sheet, drawing, center, size, (color, 1.0));
        }
    }

    fn draw_empty(&self, sheet: &mut Sheet, bar: &Bar) {
        let frame = bar.empty;
        let ready = self.form.ready(Spot::Empty) * bar.fits;
        let theme = theme();
        let (heat, depth) = (self.form.heat(Spot::Empty), self.form.depth(Spot::Empty));
        let warm = INK_REST + INK_HEAT * (heat + depth);
        sheet.panel(frame, RADIUS, theme.text, warm * ready);
        let color = shade(self.ground(), theme.text, 0.75 + 0.25 * heat);
        let look = style(13.0, Weight::MEDIUM, color, Align::Center);
        sheet.text_within("Empty Trash", middle(frame), look, EMPTY - 16.0, ready);
    }

    fn draw_search(&self, sheet: &mut Sheet, bar: &Bar) {
        let theme = theme();
        let [x, y, width, height] = bar.search;
        let sought = self.query_shown.value.clamp(0.0, 1.0);
        let heat = self.form.heat(Spot::Search);
        let used = self.caret.value.max(sought).clamp(0.0, 1.0);
        let warm = INK_REST + INK_HEAT * (heat * 0.6).max(used);
        sheet.panel(bar.search, RADIUS, theme.text, warm);
        let center = y + height / 2.0;
        let strength = 0.6 + 0.4 * heat.max(used).clamp(0.0, 1.0);
        let color = shade(self.ground(), theme.text, strength);
        icon_sized(sheet, Icon::Find, (x + 18.0, center), 0.9, (color, 1.0));
        let open = ((width - 80.0) / 50.0).clamp(0.0, 1.0);
        let left = x + QUERY_LEFT;
        let waiting = (1.0 - sought * 2.0).max(0.0) * open;
        sheet.text("Search", (left, center), query_style(theme.muted), waiting);
        let look = query_style(theme.text);
        let across = sheet.width(&self.asked, look);
        let room = (width - QUERY_LEFT - QUERY_RIGHT - 4.0).max(1.0);
        let start = left - (across - room).max(0.0);
        let shown = (sought * 2.0 - 1.0).max(0.0);
        sheet.within([left - 2.0, y, room + 5.0, height], |sheet| {
            sheet.text(&self.asked, (start, center), look, shown);
            let end = if self.query.is_empty() {
                left - 2.0
            } else {
                start + across + 1.0
            };
            let caret = self.caret.value.clamp(0.0, 1.0) * open;
            sheet.panel([end, center - 8.0, 1.5, 16.0], 0.75, theme.accent, caret);
        });
        let clear = self.form.ready(Spot::Clear) * open;
        if clear > 0.0 {
            sheet.opacity = clear;
            let lit = 0.4;
            self.draw_tool(sheet, Spot::Clear, bar.clear, (Icon::Halt, lit));
            sheet.opacity = 1.0;
        }
    }

    fn draw_labels(&self, sheet: &mut Sheet) {
        let theme = theme();
        let view = self.view.value;
        let (left, breadth) = self.breadth();
        for (index, (_, name)) in ORDERS.into_iter().enumerate() {
            let ([x, y, across, height], shown) = self.label(index, view, (left, breadth));
            let is = self.chosen_order[index].value.clamp(0.0, 1.0);
            let heat = self.form.heat(Spot::Order(index));
            let color = shade(theme.muted, theme.text, is.max(heat * 0.7));
            let middle = y + height / 2.0;
            sheet.text(name, (x, middle), order_style(color), shown);
            let center = (x + across - ARROW_ROOM + 10.0, middle);
            let turn = self.turned.value * PI;
            sheet.path(arrow(center, turn), Some(1.5), color, is * shown);
        }
        let listed = view.clamp(0.0, 1.0);
        let line = [left + EDGE, BAR + HEAD - 1.0, breadth - EDGE * 2.0, 1.0];
        sheet.panel(line, 0.0, theme.text, INK_LINE * listed);
    }

    pub(super) fn draw_edges(&self, sheet: &mut Sheet, [x, y, width, height]: Frame) {
        let Some(leaf) = &self.leaf else { return };
        let ground = self.ground();
        let near = |hidden: f32| (hidden / 20.0).clamp(0.0, 1.0);
        let (above, below) = (near(leaf.scroll.offset()), near(leaf.scroll.below()));
        let mist = theme().glass.mist();
        let (step, count) = FADE;
        for place in 0..count {
            let away = step * place as f32;
            let strength = (1.0 - (place as f32 + 0.5) / count as f32) * mist;
            let top = [x, y + away, width, step];
            let bottom = [x, y + height - away - step, width, step];
            sheet.panel(top, 0.0, ground, strength * above);
            sheet.panel(bottom, 0.0, ground, strength * below);
        }
    }

    pub(super) fn draw_foot(&self, sheet: &mut Sheet, [x, _, width, _]: Frame) {
        let theme = theme();
        let middle = self.size.1 - FOOT / 2.0;
        let line = [x + EDGE, self.size.1 - FOOT, width - EDGE * 2.0, 1.0];
        sheet.panel(line, 0.0, theme.text, INK_LINE);
        let live = self.crumbs.iter().enumerate();
        let live = live.map(|(index, crumb)| (crumb, Some(index)));
        let old = self.old_crumbs.iter().map(|crumb| (crumb, None));
        for (crumb, index) in old.chain(live) {
            let last = index.is_none_or(|index| index + 1 == self.crumbs.len());
            let heat = index.map_or(0.0, |index| self.form.heat(Spot::Crumb(index)));
            let shown = crumb.shown.value.clamp(0.0, 1.0);
            let strength = if last { 1.0 } else { heat * 0.8 };
            let color = shade(theme.muted, theme.text, strength);
            let left = x + EDGE + crumb.x.value;
            let quiet = shade(self.ground(), color, 0.75);
            icon_sized(
                sheet,
                crumb.icon,
                (left + 7.0, middle),
                0.72,
                (quiet, shown),
            );
            let across = crumb.frame[2];
            let (at, room) = ((left + CRUMB_ICON, middle), across - CRUMB_ICON + 1.0);
            sheet.text_within(&crumb.name, at, crumb_style(color), room, shown);
            if !last {
                let look = crumb_style(theme.muted);
                sheet.text("›", (left + across + 7.0, middle), look, 0.6 * shown);
            }
        }
        if self.pick.is_some() {
            return self.draw_pick(sheet);
        }
        let look = style(12.5, Weight::MEDIUM, theme.muted, Align::End);
        let at = (x + width - EDGE, middle);
        let left = self.draw_progress(sheet, [x, 0.0, width, 0.0]);
        self.facts.draw(sheet, at, look, facts_room(width), left);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        index::{ROOMY, WIDE},
        side::Side,
    };

    fn bar(width: i32, seek: f32, empty: f32) -> Bar {
        let width = width as f32;
        let left = Side::across(f32::from(width >= WIDE));
        let roomy = f32::from(width >= ROOMY);
        Bar::new((left, width), seek.max(roomy), [roomy, empty])
    }

    #[test]
    fn nothing_in_the_bar_overlaps_in_any_window() {
        for width in 480..=2000 {
            for seek in [0.0, 0.5, 1.0] {
                let full = bar(width, seek, 1.0);
                let past = full.empty[0] > full.forward[0] + full.forward[2];
                assert!(past || full.fits == 0.0, "{width}");
                assert!(full.fits == 1.0 || seek > 0.0, "{width}");
                assert!(full.empty[0] + EMPTY < full.view[0]);
                let ends = full.title.0 + full.title.1;
                assert!(full.fits < 1.0 || full.title.1 <= 1.0 || ends < full.empty[0]);
                let bar = bar(width, seek, 0.0);
                let (left, room) = bar.title;
                assert!(left > bar.forward[0] + bar.forward[2]);
                assert!(left + room < bar.view[0], "{width}");
                assert!(bar.view[0] + VIEW < bar.toggle[0]);
                if width as f32 >= ROOMY {
                    assert!(bar.toggle[0] + TOGGLE < bar.search[0]);
                }
                assert_eq!(bar.search[0] + bar.search[2], width as f32 - EDGE);
            }
            let title = bar(width, 0.0, 0.0).title;
            assert!(title.1 >= 120.0, "{width} {title:?}");
        }
    }
}
