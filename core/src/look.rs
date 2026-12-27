use euphony_ui::{
    theme::{Rgb, Theme, contrast, shade},
    tint::Tone,
};

use crate::{
    config::{BRIGHTER, GREYS, HUES, LEAST_CONTRAST, LIVELY},
    term::Colors,
};

pub fn solid([r, g, b, _]: [u8; 4]) -> Rgb {
    [r, g, b]
}

fn hues(ground: Rgb, up: bool, lively: f32) -> [(Rgb, Rgb); 6] {
    let step = if up { 0.01 } else { -0.01 };
    let share = LIVELY.0 + (LIVELY.1 - LIVELY.0) * lively;
    HUES.map(|hue| {
        let mut tone = Tone::of(hue);
        tone.strength *= share;
        let color = |tone: Tone| tone.within_reach().color();
        while (0.05..0.95).contains(&tone.light) && contrast(color(tone), ground) < LEAST_CONTRAST {
            tone.light += step;
        }
        let plain = color(tone);
        tone.light += BRIGHTER * step.signum();
        (plain, color(tone))
    })
}

pub fn colors(theme: &Theme, lively: f32) -> Colors {
    let (ink, ground) = (solid(theme.text), solid(theme.backdrop));
    let mut table = [[0; 3]; 256];
    let [black, white, grey, bright] = GREYS.map(|share| shade(ground, ink, share));
    (table[0], table[7], table[8], table[15]) = (black, white, grey, bright);
    let up = contrast(ground, [255; 3]) > contrast(ground, [0; 3]);
    for (index, (plain, bright)) in hues(ground, up, lively).into_iter().enumerate() {
        (table[index + 1], table[index + 9]) = (plain, bright);
    }
    for (index, color) in table[16..232].iter_mut().enumerate() {
        let step = |place: usize| match index / place % 6 {
            0 => 0,
            step => step as u8 * 40 + 55,
        };
        *color = [step(36), step(6), step(1)];
    }
    for (index, color) in table[232..].iter_mut().enumerate() {
        *color = [index as u8 * 10 + 8; 3];
    }
    Colors {
        ink,
        ground,
        cursor: solid(theme.accent),
        table,
    }
}

#[cfg(test)]
mod tests {
    use euphony_ui::theme::{Choices, DEFAULT, READY, contrast};

    use super::*;

    #[test]
    fn every_theme_keeps_its_letters_readable() {
        for (name, [accent, base, text]) in READY {
            let choices = Choices {
                accent,
                base,
                text,
                ..DEFAULT
            };
            for lively in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let colors = colors(&choices.theme(), lively);
                for index in (1..8).chain(9..16) {
                    let seen = contrast(colors.table[index], colors.ground);
                    assert!(seen >= 4.4, "{name} {index} {seen}");
                }
                assert!(contrast(colors.table[8], colors.ground) > 2.0, "{name}");
            }
        }
    }

    #[test]
    fn bright_colors_do_not_fade_and_the_slider_changes_them() {
        let strength = |lively: f32, index: usize| {
            Tone::of(colors(&DEFAULT.theme(), lively).table[index]).strength
        };
        for index in 1..7 {
            assert!(strength(0.5, index + 8) > strength(0.5, index) * 0.9);
            assert!(strength(0.0, index) < strength(0.5, index) * 0.5);
            assert!(strength(1.0, index) > strength(0.5, index) * 1.2);
        }
    }

    #[test]
    fn the_large_table_is_the_usual_one() {
        let colors = colors(&DEFAULT.theme(), 0.5);
        assert_eq!(colors.table[16], [0; 3]);
        assert_eq!(colors.table[208], [255, 135, 0]);
        assert_eq!(colors.table[231], [255; 3]);
        assert_eq!((colors.table[232], colors.table[255]), ([8; 3], [238; 3]));
    }
}
