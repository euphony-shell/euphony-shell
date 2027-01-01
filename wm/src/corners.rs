use smithay::{
    backend::renderer::{
        Renderer,
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{
            GlesFrame, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType,
        },
        multigpu::MultiTexture,
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform, user_data::UserDataMap},
};

use crate::gpus::{Cards, Painter};

const SHADER: &str = include_str!("corners.frag");

pub trait Corners: Renderer {
    fn card(&mut self) -> &mut GlesRenderer;
    fn on_card<T>(
        frame: &mut Self::Frame<'_, '_>,
        work: impl FnOnce(&mut GlesFrame<'_, '_>) -> T,
    ) -> T;
    fn plain(&mut self, texture: &Self::TextureId) -> Option<GlesTexture>;
    fn start_rounding(frame: &mut Self::Frame<'_, '_>, round: &Round);
    fn stop_rounding(frame: &mut Self::Frame<'_, '_>);

    fn corners(&mut self) -> Option<GlesTexProgram> {
        let card = self.card();
        if let Some(program) = card.egl_context().user_data().get::<Program>() {
            return program.0.clone();
        }
        let program = compile(card);
        card.egl_context()
            .user_data()
            .insert_if_missing(|| Program(program.clone()));
        program
    }
}

#[derive(Debug, Clone)]
pub struct Round {
    pub program: GlesTexProgram,
    pub clip: Rectangle<f64, Physical>,
    pub radius: f64,
    pub line: f64,
}

#[derive(Debug)]
pub struct Rounded<E> {
    element: E,
    round: Round,
}

struct Program(Option<GlesTexProgram>);

fn compile(renderer: &mut GlesRenderer) -> Option<GlesTexProgram> {
    let uniforms = [
        UniformName::new("clip", UniformType::_4f),
        UniformName::new("radius", UniformType::_1f),
        UniformName::new("line", UniformType::_1f),
    ];
    renderer
        .compile_custom_texture_shader(SHADER, &uniforms)
        .inspect_err(|error| eprintln!("windows keep sharp corners: {error}"))
        .ok()
}

fn start(frame: &mut GlesFrame<'_, '_>, round: &Round) {
    let clip = round.clip;
    let edges = [clip.loc.x, clip.loc.y, clip.size.w, clip.size.h].map(|edge| edge as f32);
    frame.override_default_tex_program(
        round.program.clone(),
        vec![
            Uniform::new("clip", edges),
            Uniform::new("radius", round.radius as f32),
            Uniform::new("line", round.line as f32),
        ],
    );
}

impl Corners for GlesRenderer {
    fn card(&mut self) -> &mut GlesRenderer {
        self
    }

    fn on_card<T>(
        frame: &mut GlesFrame<'_, '_>,
        work: impl FnOnce(&mut GlesFrame<'_, '_>) -> T,
    ) -> T {
        work(frame)
    }

    fn plain(&mut self, texture: &GlesTexture) -> Option<GlesTexture> {
        Some(texture.clone())
    }

    fn start_rounding(frame: &mut GlesFrame<'_, '_>, round: &Round) {
        start(frame, round);
    }

    fn stop_rounding(frame: &mut GlesFrame<'_, '_>) {
        frame.clear_tex_program_override();
    }
}

impl Corners for Painter<'_> {
    fn card(&mut self) -> &mut GlesRenderer {
        self.as_mut()
    }

    fn on_card<T>(
        frame: &mut Self::Frame<'_, '_>,
        work: impl FnOnce(&mut GlesFrame<'_, '_>) -> T,
    ) -> T {
        work(frame.as_mut())
    }

    fn plain(&mut self, texture: &MultiTexture) -> Option<GlesTexture> {
        texture.get::<Cards>(&self.card().context_id())
    }

    fn start_rounding(frame: &mut Self::Frame<'_, '_>, round: &Round) {
        start(frame.as_mut(), round);
    }

    fn stop_rounding(frame: &mut Self::Frame<'_, '_>) {
        let frame: &mut GlesFrame<'_, '_> = frame.as_mut();
        frame.clear_tex_program_override();
    }
}

impl<E> Rounded<E> {
    pub fn new(element: E, round: &Round) -> Self {
        Self {
            element,
            round: round.clone(),
        }
    }
}

fn solid_parts(clip: Rectangle<f64, Physical>, radius: f64) -> [Rectangle<i32, Physical>; 2] {
    let inset = |x: f64, y: f64| {
        let near = Point::<f64, Physical>::from((clip.loc.x + x, clip.loc.y + y));
        let far = Point::<f64, Physical>::from((
            clip.loc.x + clip.size.w - x,
            clip.loc.y + clip.size.h - y,
        ));
        let (near, far) = (near.to_i32_ceil::<i32>(), far.to_i32_floor::<i32>());
        let size = Size::from(((far.x - near.x).max(0), (far.y - near.y).max(0)));
        Rectangle::new(near, size)
    };
    let radius = radius.ceil();
    [inset(radius, 0.0), inset(0.0, radius)]
}

impl<E: Element> Element for Rounded<E> {
    fn id(&self) -> &Id {
        self.element.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.element.current_commit()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.element.src()
    }

    fn transform(&self) -> Transform {
        self.element.transform()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.element.geometry(scale)
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        self.element.damage_since(scale, commit)
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        if self.round.line > 0.0 {
            return OpaqueRegions::default();
        }
        let corner = self.geometry(scale).loc;
        let parts = solid_parts(self.round.clip, self.round.radius);
        self.element
            .opaque_regions(scale)
            .into_iter()
            .flat_map(|region| {
                parts.into_iter().filter_map(move |mut part| {
                    part.loc -= corner;
                    region.intersection(part).filter(|part| !part.is_empty())
                })
            })
            .collect()
    }

    fn alpha(&self) -> f32 {
        self.element.alpha()
    }

    fn kind(&self) -> Kind {
        self.element.kind()
    }
}

impl<R: Corners, E: RenderElement<R>> RenderElement<R> for Rounded<E> {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        R::start_rounding(frame, &self.round);
        let drawn = self
            .element
            .draw(frame, src, dst, damage, opaque_regions, cache);
        R::stop_rounding(frame);
        drawn
    }

    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_never_called_solid() {
        let clip = Rectangle::new((10.0, 20.0).into(), (100.0, 80.0).into());
        let parts = solid_parts(clip, 12.0);
        for corner in [(10, 20), (109, 20), (10, 99), (109, 99), (13, 24)] {
            assert!(!parts.iter().any(|part| part.contains(corner)));
        }
        for middle in [(60, 20), (10, 60), (60, 99)] {
            assert!(parts.iter().any(|part| part.contains(middle)));
        }
    }

    #[test]
    fn a_tiny_window_has_no_solid_part() {
        let clip = Rectangle::new((0.0, 0.0).into(), (10.0, 10.0).into());
        assert!(solid_parts(clip, 12.0).iter().all(|part| part.is_empty()));
    }
}
