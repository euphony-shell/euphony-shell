use crate::theme::{Rgb, linear};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tint {
    pub hue: f32,
    pub strength: f32,
    pub light: f32,
}

impl Tint {
    pub fn of(color: Rgb, before: Self) -> Self {
        if before.color() == color {
            return before;
        }
        let [r, g, b] = color.map(|channel| f32::from(channel) / 255.0);
        let light = r.max(g).max(b);
        let spread = light - r.min(g).min(b);
        let hue = if spread == 0.0 {
            before.hue
        } else if light == r {
            ((g - b) / spread).rem_euclid(6.0) / 6.0
        } else if light == g {
            ((b - r) / spread + 2.0) / 6.0
        } else {
            ((r - g) / spread + 4.0) / 6.0
        };
        let strength = if light == 0.0 {
            before.strength
        } else {
            spread / light
        };
        Self {
            hue,
            strength,
            light,
        }
    }

    pub fn color(self) -> Rgb {
        [5.0, 3.0, 1.0].map(|start| {
            let turn = (start + self.hue * 6.0) % 6.0;
            let away = turn.min(4.0 - turn).clamp(0.0, 1.0);
            (self.light * (1.0 - self.strength * away) * 255.0).round() as u8
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    pub light: f32,
    pub strength: f32,
    pub hue: f32,
}

impl Tone {
    pub fn of(color: Rgb) -> Self {
        let [r, g, b] = color.map(linear);
        let cone = |x: f32, y: f32, z: f32| (x * r + y * g + z * b).cbrt();
        let long = cone(0.412_221_5, 0.536_332_5, 0.051_446);
        let middle = cone(0.211_903_5, 0.680_699_5, 0.107_397);
        let short = cone(0.088_302_5, 0.281_718_8, 0.629_978_7);
        let red = 1.977_998_5 * long - 2.428_592_2 * middle + 0.450_593_7 * short;
        let yellow = 0.025_904 * long + 0.782_771_8 * middle - 0.808_675_8 * short;
        Self {
            light: 0.210_454_3 * long + 0.793_617_8 * middle - 0.004_072 * short,
            strength: red.hypot(yellow),
            hue: yellow.atan2(red),
        }
    }

    pub fn color(self) -> Rgb {
        self.channels().map(channel)
    }

    pub fn within_reach(self) -> Self {
        let fits = |tone: Self| {
            let mut channels = tone.channels().into_iter();
            channels.all(|channel| (-0.0005..=1.0005).contains(&channel))
        };
        let (mut least, mut most) = (0.0, self.strength);
        if fits(self) {
            return self;
        }
        for _ in 0..10 {
            let strength = (least + most) / 2.0;
            if fits(Self { strength, ..self }) {
                least = strength;
            } else {
                most = strength;
            }
        }
        Self {
            strength: least,
            ..self
        }
    }

    fn channels(self) -> [f32; 3] {
        let (sin, cos) = self.hue.sin_cos();
        let (red, yellow) = (self.strength * cos, self.strength * sin);
        let cone = |x: f32, y: f32| (self.light + x * red + y * yellow).powi(3);
        let long = cone(0.396_337_8, 0.215_803_8);
        let middle = cone(-0.105_561_3, -0.063_854_2);
        let short = cone(-0.089_484_2, -1.291_485_5);
        [
            4.076_741_7 * long - 3.307_711_6 * middle + 0.230_969_9 * short,
            -1.268_438 * long + 2.609_757_4 * middle - 0.341_319_4 * short,
            -0.004_196_1 * long - 0.703_418_6 * middle + 1.707_614_7 * short,
        ]
    }
}

fn channel(linear: f32) -> u8 {
    let share = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (share * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_color_survives_the_way_there_and_back() {
        for number in (0..0x0100_0000_u32).step_by(997) {
            let [_, r, g, b] = number.to_be_bytes();
            let tint = Tint::of([r, g, b], Tint::default());
            assert_eq!(tint.color(), [r, g, b]);
        }
    }

    #[test]
    fn every_color_survives_the_way_the_eye_sees_it() {
        for number in (0..0x0100_0000_u32).step_by(997) {
            let [_, r, g, b] = number.to_be_bytes();
            assert_eq!(Tone::of([r, g, b]).color(), [r, g, b]);
        }
        let neon = |color| Tone::of(color).strength;
        assert!(neon([0, 255, 0]) > 0.28 && neon([255, 0, 255]) > 0.3);
        assert!(neon([128; 3]) < 0.001);
    }

    #[test]
    fn a_color_no_screen_can_show_only_loses_strength() {
        let blue = Tone::of([90, 150, 250]);
        assert_eq!(blue.within_reach(), blue);
        let loud = Tone {
            strength: 0.4,
            ..blue
        };
        let calm = loud.within_reach();
        assert!(calm.strength > blue.strength && calm.strength < 0.3);
        let shown = Tone::of(calm.color());
        assert!((shown.hue - blue.hue).abs() < 0.02);
        assert!((shown.light - blue.light).abs() < 0.01);
    }

    #[test]
    fn the_known_colors_have_their_known_hues() {
        let hue = |color| (Tint::of(color, Tint::default()).hue * 360.0).round();
        let known = [
            ([255, 0, 0], 0.0),
            ([255, 255, 0], 60.0),
            ([0, 255, 0], 120.0),
            ([0, 0, 255], 240.0),
            ([255, 0, 255], 300.0),
        ];
        for (color, degrees) in known {
            assert_eq!(hue(color), degrees, "{color:?}");
        }
    }

    #[test]
    fn grey_and_black_remember_the_hue() {
        let violet = Tint::of([120, 60, 220], Tint::default());
        let grey = Tint::of([90; 3], violet);
        assert_eq!((grey.hue, grey.strength), (violet.hue, 0.0));
        let black = Tint::of([0; 3], violet);
        assert_eq!((black.hue, black.strength), (violet.hue, violet.strength));
        assert_eq!(black.light, 0.0);
    }
}
