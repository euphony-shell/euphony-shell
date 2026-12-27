use cosmic_text::Weight;

use crate::{
    canvas::Canvas,
    config::{EXPANDED, KNOB_HEIGHT, KNOB_TOP, KNOB_WIDTH, Rgba},
    text::{Align, Style, Text},
    theme::{shade, theme},
    widgets::{Icon, icon_paths},
};

const LEFT: f32 = 32.0;
const GAP: f32 = 10.0;
const INSET: f32 = 16.0;
const DOOR: f32 = 36.0;
pub const NAME_ROOM: f32 = 104.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Knob {
    Sound,
    Brightness,
    Wifi,
    Bluetooth,
}

pub const KNOBS: [Knob; 4] = [Knob::Sound, Knob::Brightness, Knob::Wifi, Knob::Bluetooth];

#[derive(Debug, Default, Clone, Copy)]
pub struct Dial<'a> {
    pub value: f32,
    pub usable: bool,
    pub percent: u32,
    pub name: Option<&'a str>,
}

impl Knob {
    pub fn slides(self) -> bool {
        matches!(self, Self::Sound | Self::Brightness)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Sound => "Sound",
            Self::Brightness => "Brightness",
            Self::Wifi => "Wi-Fi",
            Self::Bluetooth => "Bluetooth",
        }
    }

    fn frame(self, center: f32) -> [f32; 4] {
        let index = self as usize;
        let left = center - EXPANDED.width / 2.0;
        let column = if index.is_multiple_of(2) {
            LEFT
        } else {
            EXPANDED.width - LEFT - KNOB_WIDTH
        };
        let row = (index / 2) as f32;
        let top = KNOB_TOP + row * (KNOB_HEIGHT + GAP);
        [left + column, top, KNOB_WIDTH, KNOB_HEIGHT]
    }

    pub fn door(self, x: f32, center: f32) -> Option<&'static str> {
        let page = match self {
            Self::Sound | Self::Brightness => return None,
            Self::Wifi => "symmetry wifi",
            Self::Bluetooth => "symmetry bluetooth",
        };
        let [left, _, across, _] = self.frame(center);
        (x >= left + across - DOOR).then_some(page)
    }

    pub fn share(self, x: f32, center: f32) -> f32 {
        let [left, _, across, _] = self.frame(center);
        ((x - left) / across).clamp(0.0, 1.0)
    }
}

pub fn style(color: Rgba) -> Style {
    Style {
        size: 13.0,
        weight: Weight::SEMIBOLD,
        color,
        align: Align::Start,
        floating: false,
    }
}

pub fn knob_at((x, y): (f32, f32), center: f32) -> Option<Knob> {
    KNOBS.into_iter().find(|knob| {
        let [left, top, across, down] = knob.frame(center);
        (left..left + across).contains(&x) && (top..top + down).contains(&y)
    })
}

pub fn draw(
    canvas: &mut Canvas,
    text: &mut Text,
    dials: &[Dial<'_>; 4],
    center: f32,
    opacity: f32,
) {
    let limits = canvas.clip_area();
    for (knob, dial) in KNOBS.into_iter().zip(dials) {
        let frame = knob.frame(center);
        let [x, y, across, down] = frame;
        let radius = down / 2.0;
        let opacity = opacity * if dial.usable { 1.0 } else { 0.4 };
        let value = dial.value.clamp(0.0, 1.0);
        canvas.panel(frame, radius, theme().text, 0.09 * opacity);
        let color = if knob.slides() {
            canvas.clip([x, limits[1], x + across * value, limits[3]]);
            canvas.panel(frame, radius, theme().accent, 0.42 * opacity);
            canvas.clip(limits);
            theme().text
        } else {
            canvas.panel(frame, radius, theme().accent, value * opacity);
            shade(theme().text, theme().on_accent, value)
        };
        let style = style(color);
        let middle = y + down / 2.0;
        text.draw(canvas, knob.label(), (x + INSET, middle), style, opacity);
        let state = match (dial.usable, knob.slides()) {
            (false, _) => String::new(),
            (true, true) => format!("{}%", dial.percent),
            (true, false) if value > 0.5 => dial.name.unwrap_or("On").into(),
            (true, false) => "Off".into(),
        };
        let (align, end) = if knob.slides() {
            (Align::Center, INSET + 14.0)
        } else {
            (Align::End, DOOR)
        };
        let place = (x + across - end, middle);
        text.draw(canvas, &state, place, Style { align, ..style }, opacity);
        if !knob.slides() {
            let center = (x + across - DOOR / 2.0 - 2.0, middle);
            for path in icon_paths(Icon::After, center).into_iter().flatten() {
                canvas.stroke(&path, 1.6, color, 0.7 * opacity);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_knob_fits_the_panel_and_can_be_hit() {
        let center = 960.0;
        let left = center - EXPANDED.width / 2.0;
        for knob in KNOBS {
            let [x, y, across, down] = knob.frame(center);
            assert!(x >= left && x + across <= left + EXPANDED.width);
            assert!(y + down <= EXPANDED.height);
            let middle = (x + across / 2.0, y + down / 2.0);
            assert_eq!(knob_at(middle, center), Some(knob));
            assert_eq!(knob.share(middle.0, center), 0.5);
            assert_eq!(knob.door(middle.0, center), None);
            let edge = knob.door(x + across - 4.0, center);
            assert_eq!(edge.is_some(), !knob.slides());
        }
        assert_eq!(knob_at((center, KNOB_TOP + 5.0), center), None);
    }
}
