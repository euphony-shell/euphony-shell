use cosmic_text::Weight;

use crate::{
    canvas::Canvas,
    config::{EXPANDED, GATE_HEIGHT, GATES},
    text::{Align, Style, Text},
    theme::theme,
};

const STAR_LEFT: f32 = 16.0;
const LABEL_LEFT: f32 = 29.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Symmetry,
    Canvas,
}

impl Gate {
    pub const ALL: [Self; 2] = [Self::Symmetry, Self::Canvas];

    pub fn command(self) -> &'static str {
        match self {
            Self::Symmetry => "symmetry",
            Self::Canvas => "canvas",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Symmetry => "Symmetry",
            Self::Canvas => "Canvas",
        }
    }

    pub fn frame(self, center: f32) -> [f32; 4] {
        let (left, top, across) = GATES[self as usize];
        let edge = center - EXPANDED.width / 2.0;
        [edge + left, top, across, GATE_HEIGHT]
    }
}

pub fn gate_at((x, y): (f32, f32), center: f32) -> Option<Gate> {
    Gate::ALL.into_iter().find(|gate| {
        let [left, top, across, down] = gate.frame(center);
        (left..left + across).contains(&x) && (top..top + down).contains(&y)
    })
}

pub fn draw(canvas: &mut Canvas, text: &mut Text, center: f32, opacity: f32) {
    let style = Style {
        size: 12.0,
        weight: Weight::SEMIBOLD,
        color: theme().text,
        align: Align::Start,
        floating: false,
    };
    for gate in Gate::ALL {
        let frame = gate.frame(center);
        let [x, y, _, down] = frame;
        let middle = y + down / 2.0;
        canvas.panel(frame, down / 2.0, theme().text, 0.09 * opacity);
        canvas.star((x + STAR_LEFT, middle), 5.0, true, theme().accent, opacity);
        let place = (x + LABEL_LEFT, middle);
        text.draw(canvas, gate.label(), place, style, opacity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{knobs::knob_at, power::power_at};

    #[test]
    fn the_gates_are_inside_the_panel_and_alone_there() {
        let center = 960.0;
        let left = center - EXPANDED.width / 2.0;
        assert_eq!(gate_at((center, 16.0), center), None);
        for gate in Gate::ALL {
            let [x, y, across, down] = gate.frame(center);
            assert!(x > left && x + across < left + 310.0 && y > 0.0);
            let middle = (x + across / 2.0, y + down / 2.0);
            assert_eq!(gate_at(middle, center), Some(gate));
            assert_eq!(gate_at((x - 2.0, middle.1), center), None);
            let others = (knob_at(middle, center), power_at(middle, center));
            assert_eq!(others, (None, None));
        }
    }
}
