use cosmic_text::Weight;

use crate::{
    canvas::Canvas,
    config::{EXPANDED, POWER_HEIGHT, POWER_TOP, WRONG},
    text::{Align, Style, Text},
    theme::theme,
};

const EDGE: f32 = 32.0;
const GAP: f32 = 10.0;
pub const SURE: &str = "Click again";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    Lock,
    Suspend,
    Restart,
    ShutDown,
}

pub const POWERS: [Power; 4] = [Power::Lock, Power::Suspend, Power::Restart, Power::ShutDown];

impl Power {
    pub fn ends_everything(self) -> bool {
        matches!(self, Self::Restart | Self::ShutDown)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Lock => "Lock",
            Self::Suspend => "Suspend",
            Self::Restart => "Restart",
            Self::ShutDown => "Shut down",
        }
    }

    pub fn frame(self, center: f32) -> [f32; 4] {
        let count = POWERS.len() as f32;
        let across = (EXPANDED.width - EDGE * 2.0 - GAP * (count - 1.0)) / count;
        let left = center - EXPANDED.width / 2.0 + EDGE;
        let x = left + self as usize as f32 * (across + GAP);
        [x, POWER_TOP, across, POWER_HEIGHT]
    }
}

pub fn power_at((x, y): (f32, f32), center: f32) -> Option<Power> {
    POWERS.into_iter().find(|power| {
        let [left, top, across, down] = power.frame(center);
        (left..left + across).contains(&x) && (top..top + down).contains(&y)
    })
}

pub fn draw(canvas: &mut Canvas, text: &mut Text, heat: [f32; 4], center: f32, opacity: f32) {
    for (power, heat) in POWERS.into_iter().zip(heat) {
        let heat = heat.clamp(0.0, 1.0);
        let frame = power.frame(center);
        let [x, y, across, down] = frame;
        canvas.panel(frame, down / 2.0, theme().text, 0.09 * opacity);
        canvas.panel(frame, down / 2.0, WRONG, heat * opacity);
        let middle = (x + across / 2.0, y + down / 2.0);
        for (words, color, shown) in [
            (power.label(), theme().text, 1.0 - heat * 2.0),
            (SURE, [255; 4], heat * 2.0 - 1.0),
        ] {
            if shown > 0.0 {
                let style = Style {
                    size: 12.0,
                    weight: Weight::SEMIBOLD,
                    color,
                    align: Align::Center,
                    floating: false,
                };
                text.draw(canvas, words, middle, style, opacity * shown);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::SURFACE_HEIGHT, knobs::knob_at};

    #[test]
    fn every_button_fits_below_the_knobs_and_can_be_hit() {
        let center = 960.0;
        let right = center + EXPANDED.width / 2.0;
        for power in POWERS {
            let [x, y, across, down] = power.frame(center);
            assert!(x + across <= right && y + down < EXPANDED.height);
            let middle = (x + across / 2.0, y + down / 2.0);
            assert_eq!(power_at(middle, center), Some(power));
            assert_eq!(knob_at(middle, center), None);
        }
        assert_eq!(power_at((center, 10.0), center), None);
        assert!(EXPANDED.height < SURFACE_HEIGHT as f32);
    }
}
