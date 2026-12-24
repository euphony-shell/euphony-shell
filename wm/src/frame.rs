use std::sync::Mutex;

use smithay::{
    backend::renderer::{
        ImportAll, ImportMem, Renderer, Texture,
        element::{
            AsRenderElements, Kind,
            memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
            surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
        },
    },
    desktop::{Space, Window},
    input::pointer::{CursorImageAttributes, CursorImageStatus},
    output::Output,
    utils::{IsAlive, Logical, Point, Scale},
    wayland::compositor::with_states,
};

smithay::backend::renderer::element::render_elements! {
    pub Element<R> where R: ImportAll + ImportMem;
    Surface=WaylandSurfaceRenderElement<R>,
    Arrow=MemoryRenderBufferRenderElement<R>,
}

pub struct Scene<'a> {
    pub space: &'a Space<Window>,
    pub pointer: Point<f64, Logical>,
    pub cursor: &'a CursorImageStatus,
    pub arrow: &'a MemoryRenderBuffer,
}

impl Scene<'_> {
    pub fn elements<R>(&self, renderer: &mut R, output: &Output) -> Vec<Element<R>>
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        let Some(area) = self.space.output_geometry(output) else {
            return Vec::new();
        };
        let scale = Scale::from(output.current_scale().fractional_scale());
        let mut elements = Vec::new();
        if area.to_f64().contains(self.pointer) {
            self.push_cursor(
                renderer,
                self.pointer - area.loc.to_f64(),
                scale,
                &mut elements,
            );
        }
        for window in self.space.elements_for_output(output).rev() {
            let Some(place) = self.space.element_location(window) else {
                continue;
            };
            let corner = place - window.geometry().loc - area.loc;
            elements.extend(AsRenderElements::<R>::render_elements::<Element<R>>(
                window,
                renderer,
                corner.to_physical_precise_round(scale),
                scale,
                1.0,
            ));
        }
        elements
    }

    fn push_cursor<R>(
        &self,
        renderer: &mut R,
        at: Point<f64, Logical>,
        scale: Scale<f64>,
        elements: &mut Vec<Element<R>>,
    ) where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        match self.cursor {
            CursorImageStatus::Hidden => {}
            CursorImageStatus::Surface(surface) if surface.alive() => {
                let hotspot = with_states(surface, |states| {
                    states
                        .data_map
                        .get::<Mutex<CursorImageAttributes>>()
                        .map(|attributes| attributes.lock().unwrap().hotspot)
                        .unwrap_or_default()
                });
                elements.extend(render_elements_from_surface_tree::<R, Element<R>>(
                    renderer,
                    surface,
                    (at - hotspot.to_f64()).to_physical(scale).to_i32_round(),
                    scale,
                    1.0,
                    Kind::Cursor,
                ));
            }
            _ => {
                let arrow = MemoryRenderBufferRenderElement::from_buffer(
                    renderer,
                    at.to_physical(scale),
                    self.arrow,
                    None,
                    None,
                    None,
                    Kind::Cursor,
                );
                match arrow {
                    Ok(arrow) => elements.push(arrow.into()),
                    Err(error) => eprintln!("cannot draw the pointer: {error}"),
                }
            }
        }
    }
}
