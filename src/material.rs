use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Material {
    #[default]
    Solid,
    Blur,
    Liquid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Horizon,
    Windows,
    Lock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finish {
    pub material: Material,
    pub blur: u8,
    pub tint: u8,
    pub see_through: bool,
    pub places: [bool; PLACES.len()],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glass {
    pub lens: f32,
    pub share: f32,
    pub liquid: f32,
    pub reach: f32,
    pub tone: f32,
    pub veil: f32,
    pub sheer: f32,
}

pub const MATERIALS: [Material; 3] = [Material::Solid, Material::Blur, Material::Liquid];
pub const PLACES: [Place; 3] = [Place::Horizon, Place::Windows, Place::Lock];
pub const PLAIN: Glass = Glass {
    lens: 0.0,
    share: 0.0,
    liquid: 0.0,
    reach: 0.5,
    tone: 1.0,
    veil: 1.0,
    sheer: 1.0,
};
const VEILS: [f32; 2] = [0.6, 0.34];
const TINTS: f32 = 0.6;
const PLATES: f32 = 0.8;
const THINNEST: f32 = 0.04;
const INK: (f32, f32) = (0.2, 0.6);
const NOWHERE: u8 = u8::MAX;

static HERE: AtomicU8 = AtomicU8::new(NOWHERE);

pub fn welcome(place: Option<Place>) {
    HERE.store(
        place.map_or(NOWHERE, |place| place as u8),
        Ordering::Relaxed,
    );
}

pub fn here() -> Option<Place> {
    PLACES
        .get(usize::from(HERE.load(Ordering::Relaxed)))
        .copied()
}

impl Default for Finish {
    fn default() -> Self {
        Self {
            material: Material::Solid,
            blur: 50,
            tint: 50,
            see_through: true,
            places: [true; PLACES.len()],
        }
    }
}

impl Place {
    pub fn setting(self) -> &'static str {
        match self {
            Self::Horizon => "glass-horizon",
            Self::Windows => "glass-windows",
            Self::Lock => "glass-lock",
        }
    }

    pub fn named(setting: &str) -> Option<Self> {
        PLACES.into_iter().find(|place| place.setting() == setting)
    }
}

impl Material {
    pub fn name(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Blur => "blur",
            Self::Liquid => "liquid",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        MATERIALS
            .into_iter()
            .find(|material| material.name() == name)
    }
}

impl Glass {
    pub fn chosen(finish: &Finish, place: Place) -> Self {
        let thickness = match finish.material {
            Material::Solid => return PLAIN,
            Material::Blur => VEILS[0],
            Material::Liquid => VEILS[1],
        };
        let tint = f32::from(finish.tint) / 100.0;
        let tone = (thickness + (tint - 0.5) * TINTS).clamp(THINNEST, 1.0);
        let on = finish.places[place as usize];
        let veil = if on { tone } else { 1.0 };
        Self {
            lens: 1.0,
            share: f32::from(on),
            liquid: f32::from(finish.material == Material::Liquid),
            reach: f32::from(finish.blur) / 100.0,
            tone,
            veil,
            sheer: if finish.see_through { veil } else { 1.0 },
        }
    }

    pub fn blend(self, to: Self, share: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * share;
        Self {
            lens: mix(self.lens, to.lens),
            share: mix(self.share, to.share),
            liquid: mix(self.liquid, to.liquid),
            reach: mix(self.reach, to.reach),
            tone: mix(self.tone, to.tone),
            veil: mix(self.veil, to.veil),
            sheer: mix(self.sheer, to.sheer),
        }
    }

    pub fn ink(self) -> f32 {
        INK.0 + INK.1 * self.tone
    }

    pub fn plate(self) -> f32 {
        1.0 - self.share * (1.0 - self.veil * PLATES)
    }

    pub fn mist(self) -> f32 {
        self.sheer.powi(4)
    }

    pub fn is_plain(self) -> bool {
        self.share <= 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_is_never_glass() {
        let finish = Finish {
            tint: 0,
            ..Finish::default()
        };
        for place in PLACES {
            assert_eq!(Glass::chosen(&finish, place), PLAIN);
        }
        assert!(PLAIN.is_plain());
        assert_eq!((PLAIN.plate(), PLAIN.mist()), (1.0, 1.0));
    }

    #[test]
    fn more_tint_hides_more_and_never_everything_or_nothing() {
        for material in [Material::Blur, Material::Liquid] {
            let glass = |tint| {
                let finish = Finish {
                    material,
                    tint,
                    ..Finish::default()
                };
                Glass::chosen(&finish, Place::Windows)
            };
            let veil = |tint| glass(tint).veil;
            assert!(veil(0) >= THINNEST && veil(0) < veil(50) && veil(50) < veil(100));
            assert!(veil(100) < 1.0);
            assert!(glass(0).ink() > 0.2 && glass(100).ink() < 0.8);
        }
    }

    #[test]
    fn the_content_can_stay_solid() {
        let finish = Finish {
            material: Material::Blur,
            see_through: false,
            ..Finish::default()
        };
        let glass = Glass::chosen(&finish, Place::Windows);
        assert!(glass.veil < 1.0 && glass.sheer == 1.0);
    }

    #[test]
    fn every_place_is_chosen_alone() {
        for place in PLACES {
            assert_eq!(Place::named(place.setting()), Some(place));
            let mut finish = Finish {
                material: Material::Liquid,
                ..Finish::default()
            };
            finish.places[place as usize] = false;
            for other in PLACES {
                let glass = Glass::chosen(&finish, other);
                assert_eq!(glass.is_plain(), other == place);
                assert_eq!(
                    (glass.veil, glass.lens),
                    if other == place {
                        (1.0, 1.0)
                    } else {
                        (glass.tone, 1.0)
                    }
                );
            }
        }
    }
}
