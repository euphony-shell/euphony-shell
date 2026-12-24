use std::{any::Any, cell::RefCell, f32::consts::TAU};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            ErasedContextId, ImportMem, Renderer, Texture,
            element::{Id, Kind, texture::TextureRenderElement},
        },
    },
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
};

use crate::config::STAR_COLOR;

const STAR_PIXELS: usize = 160;
const SPARK_PIXELS: usize = 48;
const BUBBLE_PIXELS: usize = 384;
const EFFECTS_AT_ONCE: usize = 64;

const PICTURES: usize = 3;

#[derive(Debug, Clone, Copy)]
pub enum Picture {
    Star,
    Spark,
    Bubble,
}

type Wall = (ErasedContextId, Vec<Box<dyn Any>>);

pub struct Gallery {
    pictures: [(Vec<u8>, usize); PICTURES],
    textures: RefCell<Vec<Wall>>,
    ids: Vec<Id>,
}

impl Picture {
    fn index(self) -> usize {
        match self {
            Self::Star => 0,
            Self::Spark => 1,
            Self::Bubble => 2,
        }
    }
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            pictures: [
                (paint(STAR_PIXELS, star), STAR_PIXELS),
                (paint(SPARK_PIXELS, spark), SPARK_PIXELS),
                (paint(BUBBLE_PIXELS, bubble), BUBBLE_PIXELS),
            ],
            textures: RefCell::default(),
            ids: std::iter::repeat_with(Id::new)
                .take(EFFECTS_AT_ONCE)
                .collect(),
        }
    }
}

impl Gallery {
    pub fn hang<R>(&self, renderer: &mut R)
    where
        R: Renderer + ImportMem,
        R::TextureId: 'static,
    {
        let context = renderer.context_id().erased();
        let mut textures = self.textures.borrow_mut();
        if textures.iter().any(|(other, _)| *other == context) {
            return;
        }
        let imported: Result<Vec<Box<dyn Any>>, R::Error> = self
            .pictures
            .iter()
            .map(|(pixels, side)| {
                let size = (*side as i32, *side as i32).into();
                let texture = renderer.import_memory(pixels, Fourcc::Argb8888, size, false)?;
                Ok(Box::new(texture) as Box<dyn Any>)
            })
            .collect();
        let imported = imported.unwrap_or_else(|error| {
            eprintln!("effects are off on one screen: {error}");
            Vec::new()
        });
        textures.push((context, imported));
    }

    pub fn show<R>(
        &self,
        renderer: &R,
        picture: Picture,
        slot: usize,
        corner: Point<f64, Physical>,
        size: Size<i32, Logical>,
        alpha: f32,
    ) -> Option<TextureRenderElement<R::TextureId>>
    where
        R: Renderer,
        R::TextureId: Texture + Clone + 'static,
    {
        let context = renderer.context_id();
        let textures = self.textures.borrow();
        let (_, hung) = textures
            .iter()
            .find(|(other, _)| *other == context.erased())?;
        let texture = hung.get(picture.index())?.downcast_ref::<R::TextureId>()?;
        let side = self.pictures[picture.index()].1 as f64;
        Some(TextureRenderElement::from_static_texture(
            self.ids.get(slot)?.clone(),
            context,
            corner,
            texture.clone(),
            1,
            Transform::Normal,
            Some(alpha),
            Some(Rectangle::from_size((side, side).into())),
            Some(size),
            None,
            Kind::Unspecified,
        ))
    }
}

fn paint(side: usize, light: fn(f32, f32) -> ([f32; 3], f32)) -> Vec<u8> {
    let half = side as f32 / 2.0;
    let place = |index: usize| (index as f32 + 0.5 - half) / half;
    (0..side)
        .flat_map(|row| (0..side).map(move |column| (place(column), place(row))))
        .flat_map(|(x, y)| {
            let (color, alpha) = light(x, y);
            let alpha = alpha.clamp(0.0, 1.0);
            let [r, g, b] = color.map(|channel| (channel.clamp(0.0, 1.0) * alpha * 255.0) as u8);
            [b, g, r, (alpha * 255.0) as u8]
        })
        .collect()
}

fn edge(distance: f32) -> f32 {
    let left = (1.0 - distance).clamp(0.0, 1.0);
    left * left * (3.0 - 2.0 * left)
}

fn star(x: f32, y: f32) -> ([f32; 3], f32) {
    let distance = x.hypot(y);
    let core = (-distance * distance * 90.0).exp();
    let halo = 0.45 * (-distance * 6.5).exp();
    let ray = |along: f32, across: f32| {
        (-across.abs() * 55.0 / (1.0 - along.abs()).max(0.05)).exp()
            * (1.0 - along.abs()).max(0.0).powi(2)
    };
    let rays = 0.95 * (ray(x, y) + ray(y, x));
    let light = (core + halo + rays) * edge(distance);
    let white = (core + rays * 0.7).clamp(0.0, 1.0);
    let color = STAR_COLOR.map(|channel| channel + (1.0 - channel) * white);
    (color, light)
}

fn spark(x: f32, y: f32) -> ([f32; 3], f32) {
    let distance = x.hypot(y);
    let light = 0.8 * (-distance * 4.0).exp() * edge(distance);
    let white = (1.0 - distance * 3.0).clamp(0.0, 1.0);
    (
        STAR_COLOR.map(|channel| channel + (1.0 - channel) * white),
        light,
    )
}

fn bubble(x: f32, y: f32) -> ([f32; 3], f32) {
    let distance = x.hypot(y);
    let rim = (-((distance - 0.93) * 34.0).powi(2)).exp();
    let film = if distance < 0.93 {
        0.16 * (distance / 0.93).powi(5)
    } else {
        0.0
    };
    let angle = y.atan2(x) + distance * 2.0;
    let hue = |offset: f32| 0.78 + 0.22 * (angle * 2.0 + offset * TAU).cos();
    let color = [hue(0.0), hue(0.62), hue(0.33)];
    (color, rim * 0.75 + film)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(light: fn(f32, f32) -> ([f32; 3], f32), x: f32, y: f32) -> f32 {
        light(x, y).1
    }

    #[test]
    fn sprites_fade_out_before_their_edges() {
        for light in [star, spark] {
            assert!(alpha(light, 0.0, 0.0) > 0.7);
            for step in 0..64 {
                let angle = step as f32 / 64.0 * TAU;
                assert!(alpha(light, angle.cos(), angle.sin()) < 0.01);
            }
        }
        assert!(alpha(bubble, 1.0, 0.0) < 0.02);
    }

    #[test]
    fn colors_never_exceed_their_opacity() {
        for pixels in [paint(32, star), paint(32, spark), paint(32, bubble)] {
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|[b, g, r, a]| b <= a && g <= a && r <= a)
            );
        }
    }
}
