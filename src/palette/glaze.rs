use super::{Id, percent};
use crate::{
    book::Sketch,
    form::Kind,
    material::{Finish, MATERIALS, Material, PLACES, Place},
};

const NAMES: [&str; 3] = ["Solid", "Blur", "Liquid"];
const STEP: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Material,
    Blur,
    Tint,
    SeeThrough,
    On(Place),
}

pub(super) const PARTS: [Part; 7] = [
    Part::Material,
    Part::Blur,
    Part::Tint,
    Part::On(Place::Horizon),
    Part::On(Place::Windows),
    Part::SeeThrough,
    Part::On(Place::Lock),
];

impl Part {
    fn label(self) -> &'static str {
        match self {
            Self::Material => "Material",
            Self::Blur => "Blur",
            Self::Tint => "Tint",
            Self::SeeThrough => "See through window content",
            Self::On(Place::Horizon) => "Horizon",
            Self::On(Place::Windows) => "Windows",
            Self::On(Place::Lock) => "Lock and login",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Material => {
                "Solid is the lightest. Blur and Liquid ask more of the graphics card."
            }
            Self::Blur => "",
            Self::Tint => "More tint makes words easier to read.",
            Self::SeeThrough => "When off, only the title bar and the side of a window are glass.",
            Self::On(Place::Horizon) => "The notch and everything that opens from it.",
            Self::On(Place::Windows) => "Title bars, and the applications of Euphony.",
            Self::On(Place::Lock) => "The clock, the date and every card.",
        }
    }

    fn kind(self) -> Kind {
        match self {
            Self::Material => Kind::Choice(&NAMES),
            Self::Blur | Self::Tint => Kind::Slider { step: STEP },
            Self::SeeThrough | Self::On(_) => Kind::Switch,
        }
    }

    pub fn read(self, finish: &Finish) -> f32 {
        match self {
            Self::Material => f32::from(finish.material as u8),
            Self::Blur => f32::from(finish.blur) / 100.0,
            Self::Tint => f32::from(finish.tint) / 100.0,
            Self::SeeThrough => f32::from(finish.see_through),
            Self::On(place) => f32::from(finish.places[place as usize]),
        }
    }

    pub fn write(self, finish: &mut Finish, value: f32) {
        let share = ((value.clamp(0.0, 1.0) / STEP).round() * STEP * 100.0).round() as u8;
        let on = value > 0.5;
        match self {
            Self::Material => finish.material = MATERIALS[value as usize],
            Self::Blur => finish.blur = share,
            Self::Tint => finish.tint = share,
            Self::SeeThrough => finish.see_through = on,
            Self::On(place) => finish.places[place as usize] = on,
        }
    }

    pub fn words(self, finish: &Finish) -> String {
        match self {
            Self::Material => match finish.material {
                Material::Solid => "Nothing shows through",
                Material::Blur => "Frosted",
                Material::Liquid => "Clear, bends at the edge",
            }
            .into(),
            Self::Blur | Self::Tint => percent(self.read(finish)),
            _ => String::new(),
        }
    }
}

pub(super) fn sketch(sketch: &mut Sketch<Id>) {
    let (glass, places) = PARTS.split_at(PARTS.len() - PLACES.len() - 1);
    for (title, parts) in [("", glass), ("Where it shows", places)] {
        sketch.heading(title);
        sketch.card(|sketch| {
            for (index, part) in parts.iter().enumerate() {
                if index > 0 {
                    sketch.rule();
                }
                sketch.setting(Id::Glaze(*part), part.kind(), part.label(), part.hint());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_shows_what_it_wrote_and_changes_nothing_else() {
        for part in PARTS {
            let values: &[f32] = match part.kind() {
                Kind::Choice(_) => &[0.0, 1.0, 2.0],
                Kind::Switch => &[0.0, 1.0],
                _ => &[0.0, 0.35, 1.0],
            };
            for value in values {
                let mut finish = Finish::default();
                part.write(&mut finish, *value);
                assert!((part.read(&finish) - value).abs() < 0.001, "{part:?}");
                for other in PARTS.into_iter().filter(|other| *other != part) {
                    assert_eq!(other.read(&finish), other.read(&Finish::default()));
                }
            }
        }
        for (material, name) in MATERIALS.into_iter().zip(NAMES) {
            assert_eq!(material.name(), name.to_lowercase());
        }
    }
}
