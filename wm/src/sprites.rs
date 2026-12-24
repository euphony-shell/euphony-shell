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

use euphony_ui::theme::{light, theme};

const STAR_PIXELS: usize = 160;
const SPARK_PIXELS: usize = 48;
const BUBBLE_PIXELS: usize = 384;
const EFFECTS_AT_ONCE: usize = 64;

const PICTURES: usize = 6;

#[derive(Debug, Clone, Copy)]
pub enum Picture {
    Star,
    Spark,
    Bubble,
    TitleActive,
    TitleIdle,
    Line,
}

type Wall = (ErasedContextId, [(u64, Option<Box<dyn Any>>); PICTURES]);

struct Painting {
    pixels: Vec<u8>,
    side: usize,
    version: u64,
}

pub struct Gallery {
    pictures: [Painting; PICTURES],
    textures: RefCell<Vec<Wall>>,
    ids: Vec<Id>,
}

impl Picture {
    fn index(self) -> usize {
        match self {
            Self::Star => 0,
            Self::Spark => 1,
            Self::Bubble => 2,
            Self::TitleActive => 3,
            Self::TitleIdle => 4,
            Self::Line => 5,
        }
    }
}

fn painted(index: usize) -> (Vec<u8>, usize) {
    let theme = theme();
    let accent = light(theme.accent);
    let plain = |color: [u8; 4]| (paint(1, |_, _| (light(color), 1.0)), 1);
    match index {
        0 => (paint(STAR_PIXELS, |x, y| star(x, y, accent)), STAR_PIXELS),
        1 => (
            paint(SPARK_PIXELS, |x, y| spark(x, y, accent)),
            SPARK_PIXELS,
        ),
        2 => (paint(BUBBLE_PIXELS, bubble), BUBBLE_PIXELS),
        3 => plain(theme.title_active),
        4 => plain(theme.title_idle),
        _ => plain(theme.line),
    }
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            pictures: std::array::from_fn(|index| {
                let (pixels, side) = painted(index);
                Painting {
                    pixels,
                    side,
                    version: 1,
                }
            }),
            textures: RefCell::default(),
            ids: std::iter::repeat_with(Id::new)
                .take(EFFECTS_AT_ONCE)
                .collect(),
        }
    }
}

impl Gallery {
    pub fn effect_id(&self, slot: usize) -> Option<Id> {
        self.ids.get(slot).cloned()
    }

    pub fn repaint(&mut self, stars_too: bool) {
        let colored = [Picture::TitleActive, Picture::TitleIdle, Picture::Line];
        let stars = [Picture::Star, Picture::Spark];
        for picture in colored
            .into_iter()
            .chain(stars.into_iter().filter(|_| stars_too))
        {
            let painting = &mut self.pictures[picture.index()];
            painting.pixels = painted(picture.index()).0;
            painting.version += 1;
        }
    }

    pub fn hang<R>(&self, renderer: &mut R)
    where
        R: Renderer + ImportMem,
        R::TextureId: 'static,
    {
        let context = renderer.context_id().erased();
        let mut walls = self.textures.borrow_mut();
        let index = walls
            .iter()
            .position(|(other, _)| *other == context)
            .unwrap_or_else(|| {
                walls.push((context, std::array::from_fn(|_| (0, None))));
                walls.len() - 1
            });
        for (painting, (version, texture)) in self.pictures.iter().zip(&mut walls[index].1) {
            if *version == painting.version {
                continue;
            }
            let size = (painting.side as i32, painting.side as i32).into();
            let imported = renderer.import_memory(&painting.pixels, Fourcc::Argb8888, size, false);
            *version = painting.version;
            *texture = imported
                .inspect_err(|error| eprintln!("an effect is off on one screen: {error}"))
                .ok()
                .map(|texture| Box::new(texture) as Box<dyn Any>);
        }
    }

    pub fn show<R>(
        &self,
        renderer: &R,
        picture: Picture,
        id: Id,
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
        let texture = hung[picture.index()].1.as_ref()?;
        let texture = texture.downcast_ref::<R::TextureId>()?;
        let side = self.pictures[picture.index()].side as f64;
        Some(TextureRenderElement::from_static_texture(
            id,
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

fn paint(side: usize, light: impl Fn(f32, f32) -> ([f32; 3], f32)) -> Vec<u8> {
    let light = &light;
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

fn star(x: f32, y: f32, tint: [f32; 3]) -> ([f32; 3], f32) {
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
    let color = tint.map(|channel| channel + (1.0 - channel) * white);
    (color, light)
}

fn spark(x: f32, y: f32, tint: [f32; 3]) -> ([f32; 3], f32) {
    let distance = x.hypot(y);
    let light = 0.8 * (-distance * 4.0).exp() * edge(distance);
    let white = (1.0 - distance * 3.0).clamp(0.0, 1.0);
    (tint.map(|channel| channel + (1.0 - channel) * white), light)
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

    const TINT: [f32; 3] = [0.84, 0.63, 0.92];

    fn violet_star(x: f32, y: f32) -> ([f32; 3], f32) {
        star(x, y, TINT)
    }

    fn violet_spark(x: f32, y: f32) -> ([f32; 3], f32) {
        spark(x, y, TINT)
    }

    fn alpha(light: fn(f32, f32) -> ([f32; 3], f32), x: f32, y: f32) -> f32 {
        light(x, y).1
    }

    #[test]
    fn sprites_fade_out_before_their_edges() {
        for light in [violet_star, violet_spark] {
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
        for pixels in [
            paint(32, violet_star),
            paint(32, violet_spark),
            paint(32, bubble),
        ] {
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
