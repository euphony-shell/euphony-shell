use cosmic_text::Weight;

use crate::{
    canvas::Canvas,
    config::{EXPANDED, KNOB_HEIGHT, KNOB_TOP, KNOB_WIDTH},
    text::{Align, Style, Text},
    theme::{shade, theme},
};

const LEFT: f32 = 32.0;
const GAP: f32 = 10.0;
const INSET: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Knob {
    Sound,
    Brightness,
    Wifi,
    Bluetooth,
}

pub const KNOBS: [Knob; 4] = [Knob::Sound, Knob::Brightness, Knob::Wifi, Knob::Bluetooth];

#[derive(Debug, Default, Clone, Copy)]
pub struct Dial {
    pub value: f32,
    pub usable: bool,
    pub percent: u32,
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

    fn frame(self, width: f32) -> [f32; 4] {
        let index = self as usize;
        let left = (width - EXPANDED.width) / 2.0;
        let column = if index.is_multiple_of(2) {
            LEFT
        } else {
            EXPANDED.width - LEFT - KNOB_WIDTH
        };
        let row = (index / 2) as f32;
        let top = KNOB_TOP + row * (KNOB_HEIGHT + GAP);
        [left + column, top, KNOB_WIDTH, KNOB_HEIGHT]
    }

    pub fn share(self, x: f32, width: f32) -> f32 {
        let [left, _, across, _] = self.frame(width);
        ((x - left) / across).clamp(0.0, 1.0)
    }
}

pub fn knob_at((x, y): (f32, f32), width: f32) -> Option<Knob> {
    KNOBS.into_iter().find(|knob| {
        let [left, top, across, down] = knob.frame(width);
        (left..left + across).contains(&x) && (top..top + down).contains(&y)
    })
}

pub fn draw(canvas: &mut Canvas, text: &mut Text, dials: &[Dial; 4], width: f32, opacity: f32) {
    let limits = canvas.clip_area();
    for (knob, dial) in KNOBS.into_iter().zip(dials) {
        let frame = knob.frame(width);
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
        let style = Style {
            size: 13.0,
            weight: Weight::SEMIBOLD,
            color,
            align: Align::Start,
            floating: false,
        };
        let middle = y + down / 2.0;
        text.draw(canvas, knob.label(), (x + INSET, middle), style, opacity);
        let state = match (dial.usable, knob.slides()) {
            (false, _) => String::new(),
            (true, true) => format!("{}%", dial.percent),
            (true, false) if value > 0.5 => "On".into(),
            (true, false) => "Off".into(),
        };
        let style = Style {
            align: Align::Center,
            ..style
        };
        let place = (x + across - INSET - 14.0, middle);
        text.draw(canvas, &state, place, style, opacity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_knob_fits_the_panel_and_can_be_hit() {
        let width = 1920.0;
        let left = (width - EXPANDED.width) / 2.0;
        for knob in KNOBS {
            let [x, y, across, down] = knob.frame(width);
            assert!(x >= left && x + across <= left + EXPANDED.width);
            assert!(y + down <= EXPANDED.height);
            let middle = (x + across / 2.0, y + down / 2.0);
            assert_eq!(knob_at(middle, width), Some(knob));
            assert_eq!(knob.share(middle.0, width), 0.5);
        }
        assert_eq!(knob_at((width / 2.0, KNOB_TOP + 5.0), width), None);
    }
}
