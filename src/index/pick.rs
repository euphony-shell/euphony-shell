use std::{
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
};

use cosmic_text::Weight;

use super::{EDGE, FOOT, Index, Spot, change::Act};
use crate::{
    folder::{Entry, Shape},
    form::{Kind, Place},
    pictures,
    sheet::{Frame, Sheet},
    spring::Spring,
    text::Align,
    theme::{shade, theme},
    widgets::{button, style},
};

const BUTTONS: (f32, f32, f32) = (68.0, 98.0, 24.0);
const GAP: f32 = 8.0;
const QUIET: f32 = 0.35;

#[derive(Default)]
pub(super) struct Pick {
    pub ready: Spring,
    answer: Option<PathBuf>,
}

pub(super) fn fits(entry: &Entry) -> bool {
    match entry.shape {
        Shape::Folder => true,
        Shape::File => pictures::is_picture(entry.name.as_ref()),
        Shape::Odd => false,
    }
}

impl Drop for Pick {
    fn drop(&mut self) {
        if let Some(answer) = &self.answer {
            let _ = io::stdout().write_all(answer.as_os_str().as_bytes());
        }
    }
}

impl Index {
    pub(super) fn may(&self, act: Act) -> bool {
        self.pick.is_none() || matches!(act, Act::Open | Act::Details)
    }

    pub(super) fn pick_places(&self) -> Vec<(Spot, Kind, Place)> {
        if self.pick.is_none() {
            return Vec::new();
        }
        let (small, wide, tall) = BUTTONS;
        let top = self.size.1 - (FOOT + tall) / 2.0;
        let right = self.size.0
            - EDGE
            - if self.detailed() {
                super::details::ROOM
            } else {
                0.0
            };
        let place = |x: f32, across| Place::new([x, top, across, tall], tall / 2.0).still();
        let cancel = place(right - wide - GAP - small, small);
        vec![
            (Spot::Cancel, Kind::Drawn, cancel),
            (Spot::Use, Kind::Drawn, place(right - wide, wide)),
        ]
    }

    pub(super) fn use_picked(&mut self) {
        let picture = self.picked_picture();
        if let Some(pick) = self.pick.as_mut().filter(|_| picture.is_some()) {
            pick.answer = picture;
            self.closed = true;
        }
    }

    pub(super) fn ready_to_pick(&mut self) {
        let ready = self.picked_picture().is_some();
        if let Some(pick) = &mut self.pick {
            pick.ready.set_target(f32::from(ready));
        }
    }

    pub(super) fn draw_pick(&self, sheet: &mut Sheet) {
        let Some(pick) = &self.pick else { return };
        let frame = |spot| self.form.frame(spot).unwrap_or_default();
        let heat = self.form.heat(Spot::Cancel);
        button(sheet, frame(Spot::Cancel), "Cancel", heat, 1.0);
        let theme = theme();
        let [x, y, width, height]: Frame = frame(Spot::Use);
        let ready = pick.ready.value.clamp(0.0, 1.0);
        let shown = ready * (0.88 + 0.12 * self.form.heat(Spot::Use));
        let place = [x, y, width, height];
        sheet.panel(place, height / 2.0, theme.text, 0.06 * (1.0 - ready));
        sheet.panel(place, height / 2.0, theme.accent, shown);
        let color = shade(theme.muted, theme.on_accent, ready);
        let look = style(13.0, Weight::SEMIBOLD, color, Align::Center);
        let middle = (x + width / 2.0, y + height / 2.0);
        sheet.text("Use picture", middle, look, 1.0 - QUIET * (1.0 - ready));
    }
}

#[cfg(test)]
impl Pick {
    pub fn answer(&self) -> Option<&std::path::Path> {
        self.answer.as_deref()
    }
}
