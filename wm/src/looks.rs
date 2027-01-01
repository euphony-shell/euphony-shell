use std::{any::Any, cell::RefCell};

use smithay::{
    backend::renderer::{
        ErasedContextId, ImportAll, Renderer, Texture,
        element::{Id, Kind, texture::TextureRenderElement},
        utils::{RendererSurfaceStateUserData, SurfaceView},
    },
    desktop::Window,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Physical, Point, Rectangle, Scale, Size, Transform},
    wayland::compositor::{TraversalAction, with_surface_tree_downward},
};

use crate::{clients::surface_of, inlay};

#[derive(Default)]
pub struct Looks(RefCell<Vec<(Window, Look)>>);

pub struct Look {
    context: ErasedContextId,
    pub place: Rectangle<i32, Logical>,
    pieces: Vec<Piece>,
}

struct Piece {
    id: Id,
    offset: Point<f64, Logical>,
    texture: Box<dyn Any>,
    view: SurfaceView,
    scale: i32,
    transform: Transform,
}

impl Looks {
    pub fn remember<R>(&self, renderer: &R, window: &Window, place: Rectangle<i32, Logical>)
    where
        R: Renderer + ImportAll,
        R::TextureId: Texture + Clone + 'static,
    {
        let Some(look) = Look::capture(renderer, window, place) else {
            return;
        };
        let mut looks = self.0.borrow_mut();
        let old = looks
            .iter_mut()
            .find(|(other, old)| other == window && old.context == look.context);
        match old {
            Some((_, old)) => *old = look,
            None => looks.push((window.clone(), look)),
        }
    }

    pub fn take(&mut self, window: &Window) -> Vec<Look> {
        self.0
            .get_mut()
            .extract_if(.., |(other, _)| other == window)
            .map(|(_, look)| look)
            .collect()
    }
}

impl Look {
    fn capture<R>(renderer: &R, window: &Window, place: Rectangle<i32, Logical>) -> Option<Self>
    where
        R: Renderer + ImportAll,
        R::TextureId: Texture + Clone + 'static,
    {
        let mut pieces = Vec::new();
        let corner = Point::default() - window.geometry().loc;
        for (surface, offset) in inlay::surfaces(window) {
            gather(renderer, &surface, corner + offset, &mut pieces);
        }
        gather(renderer, &surface_of(window)?, corner, &mut pieces);
        Self::of(renderer, place, pieces)
    }

    pub fn of_surface<R>(renderer: &R, surface: &WlSurface) -> Option<Self>
    where
        R: Renderer + ImportAll,
        R::TextureId: Texture + Clone + 'static,
    {
        let mut pieces = Vec::new();
        gather(renderer, surface, Point::default(), &mut pieces);
        Self::of(renderer, Rectangle::default(), pieces)
    }

    fn of<R: Renderer>(
        renderer: &R,
        place: Rectangle<i32, Logical>,
        pieces: Vec<Piece>,
    ) -> Option<Self>
    where
        R::TextureId: 'static,
    {
        (!pieces.is_empty()).then(|| Self {
            context: renderer.context_id().erased(),
            place,
            pieces,
        })
    }

    pub fn is_like(&self, other: &Self) -> bool {
        self.context == other.context
    }

    pub fn elements<R>(
        &self,
        renderer: &R,
        corner: Point<f64, Logical>,
        stretch: Scale<f64>,
        scale: Scale<f64>,
        alpha: f32,
    ) -> Vec<TextureRenderElement<R::TextureId>>
    where
        R: Renderer,
        R::TextureId: Texture + Clone + 'static,
    {
        if self.context != renderer.context_id().erased() {
            return Vec::new();
        }
        self.pieces
            .iter()
            .filter_map(|piece| {
                let texture = piece.texture.downcast_ref::<R::TextureId>()?;
                let at: Point<f64, Physical> =
                    (corner + piece.offset.upscale(stretch)).to_physical(scale);
                let size: Size<i32, Logical> =
                    piece.view.dst.to_f64().upscale(stretch).to_i32_round();
                Some(TextureRenderElement::from_static_texture(
                    piece.id.clone(),
                    renderer.context_id(),
                    at,
                    texture.clone(),
                    piece.scale,
                    piece.transform,
                    Some(alpha),
                    Some(piece.view.src),
                    Some(size),
                    None,
                    Kind::Unspecified,
                ))
            })
            .collect()
    }
}

fn gather<R>(
    renderer: &R,
    surface: &WlSurface,
    corner: Point<i32, Logical>,
    pieces: &mut Vec<Piece>,
) where
    R: Renderer + ImportAll,
    R::TextureId: Texture + Clone + 'static,
{
    with_surface_tree_downward(
        surface,
        corner.to_f64(),
        |_, states, at| {
            let view = states
                .data_map
                .get::<RendererSurfaceStateUserData>()
                .and_then(|data| data.lock().unwrap().view());
            match view {
                Some(view) => TraversalAction::DoChildren(*at + view.offset.to_f64()),
                None => TraversalAction::SkipChildren,
            }
        },
        |_, states, at| {
            let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else {
                return;
            };
            let data = data.lock().unwrap();
            if let (Some(view), Some(texture)) = (data.view(), data.texture(renderer.context_id()))
            {
                pieces.push(Piece {
                    id: Id::new(),
                    offset: *at + view.offset.to_f64(),
                    texture: Box::new(texture.clone()),
                    view,
                    scale: data.buffer_scale(),
                    transform: data.buffer_transform(),
                });
            }
        },
        |_, _, _| true,
    );
}
