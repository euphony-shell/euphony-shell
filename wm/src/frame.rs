use std::sync::Mutex;

use smithay::{
    backend::renderer::{
        ImportAll, ImportMem, Renderer, Texture,
        element::{
            AsRenderElements, Kind,
            memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
            solid::SolidColorRenderElement,
            surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
            texture::TextureRenderElement,
            utils::{Relocate, RelocateRenderElement, RescaleRenderElement},
        },
    },
    desktop::{Space, Window, layer_map_for_output},
    input::pointer::{CursorImageAttributes, CursorImageStatus},
    output::Output,
    utils::{IsAlive, Logical, Point, Rectangle, Scale},
    wayland::{compositor::with_states, shell::wlr_layer::Layer},
};

use crate::{
    desks::{Desks, Parked},
    motion::Motions,
    panels::{ABOVE, BELOW},
    snap::Preview,
    sprites::{Gallery, Picture},
    stars::{Spot, Stars},
};

smithay::backend::renderer::element::render_elements! {
    pub Element<R> where R: ImportAll + ImportMem;
    Surface=WaylandSurfaceRenderElement<R>,
    Moving=RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<R>>>,
    Arrow=MemoryRenderBufferRenderElement<R>,
    Tint=SolidColorRenderElement,
    Effect=TextureRenderElement<R::TextureId>,
}

pub struct Scene<'a> {
    pub space: &'a Space<Window>,
    pub pointer: Point<f64, Logical>,
    pub cursor: &'a CursorImageStatus,
    pub arrow: &'a MemoryRenderBuffer,
    pub motions: &'a Motions,
    pub desks: &'a Desks,
    pub preview: Option<&'a Preview>,
    pub stars: &'a Stars,
    pub gallery: &'a Gallery,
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
        self.gallery.hang(renderer);
        let desk = self.desks.on(output);
        let layers = desk.map(|desk| desk.layers()).unwrap_or_default();
        let carried = desk.and_then(|desk| desk.carried());
        let height = f64::from(area.size.h);
        let slid = layers
            .iter()
            .find(|layer| layer.parked.is_none())
            .map(|layer| layer.shift * height);
        let mut view = View {
            area,
            scale,
            renderer,
            elements,
            effects: 0,
        };
        view.push_panels(output, ABOVE);
        self.push_stars(&mut view, output);
        let mut windows = self.space.elements().rev().peekable();
        if let Some(carried) = carried {
            self.push_mapped(&mut view, carried, 0.0);
        }
        if self.preview.is_some()
            && let Some(top) = windows.next_if(|window| Some(*window) != carried)
        {
            self.push_mapped(&mut view, top, 0.0);
        }
        self.push_preview(&mut view);
        for window in windows.filter(|window| Some(*window) != carried) {
            let ours = !layers.is_empty() && self.belongs(window, area);
            match slid {
                Some(shift) if ours => self.push_mapped(&mut view, window, shift),
                None if ours => {}
                _ => self.push_mapped(&mut view, window, 0.0),
            }
        }
        for layer in &layers {
            for Parked { window, offset } in layer.parked.unwrap_or_default().iter().rev() {
                let place = Rectangle::new(area.loc + *offset, window.geometry().size);
                let mut rect = place.to_f64();
                rect.loc.y += layer.shift * height;
                view.push(window, place, Some(rect), 1.0);
            }
        }
        view.push_panels(output, BELOW);
        view.elements
    }

    fn belongs(&self, window: &Window, area: Rectangle<i32, Logical>) -> bool {
        self.space.element_geometry(window).is_some_and(|place| {
            let shared = |area: Rectangle<i32, Logical>| {
                area.intersection(place)
                    .map_or(0, |shared| shared.size.w * shared.size.h)
            };
            let here = shared(area);
            here > 0
                && self
                    .space
                    .outputs()
                    .filter_map(|output| self.space.output_geometry(output))
                    .all(|other| shared(other) <= here)
        })
    }

    fn push_mapped<R>(&self, view: &mut View<'_, R>, window: &Window, shift: f64)
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        if self.stars.flying(window) {
            return;
        }
        let Some(place) = self.space.element_geometry(window) else {
            return;
        };
        let moving = self.motions.rect(window);
        let shown = (moving.is_some() || shift != 0.0).then(|| {
            let mut rect = moving.unwrap_or_else(|| place.to_f64());
            rect.loc.y += shift;
            rect
        });
        let visible = match shown {
            Some(rect) => rect.overlaps(view.area.to_f64()),
            None => self
                .space
                .element_bbox(window)
                .is_some_and(|bbox| bbox.overlaps(view.area)),
        };
        if visible {
            view.push(window, place, shown, 1.0);
        }
    }

    fn push_stars<R>(&self, view: &mut View<'_, R>, output: &Output)
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        for flight in self
            .stars
            .flights
            .iter()
            .filter(|flight| flight.is_on(output))
        {
            if let Some(star) = flight.star() {
                view.push_spot(self.gallery, Picture::Star, &star);
            }
            for spark in flight.trail() {
                view.push_spot(self.gallery, Picture::Spark, &spark);
            }
        }
        for wave in self
            .stars
            .waves
            .iter()
            .rev()
            .filter(|wave| wave.is_on(output))
        {
            for ring in wave.rings() {
                view.push_spot(self.gallery, Picture::Bubble, &ring);
            }
        }
        for flight in self
            .stars
            .flights
            .iter()
            .filter(|flight| flight.is_on(output))
        {
            if let Some((rect, alpha)) = flight.body() {
                view.push(&flight.window, flight.place, Some(rect), alpha);
            }
        }
    }

    fn push_preview<R>(&self, view: &mut View<'_, R>)
    where
        R: Renderer + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        let Some(preview) = self.preview else {
            return;
        };
        let rect = preview.rect();
        if rect.overlaps(view.area.to_f64()) {
            let corner = (rect.loc - view.area.loc.to_f64())
                .to_physical(view.scale)
                .to_i32_round::<i32>();
            let tint = SolidColorRenderElement::from_buffer(
                &preview.tint,
                corner,
                view.scale,
                preview.alpha(),
                Kind::Unspecified,
            );
            view.elements.push(tint.into());
        }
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

struct View<'a, R: Renderer + ImportAll + ImportMem> {
    area: Rectangle<i32, Logical>,
    scale: Scale<f64>,
    renderer: &'a mut R,
    elements: Vec<Element<R>>,
    effects: usize,
}

impl<R> View<'_, R>
where
    R: Renderer + ImportAll + ImportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    fn push_spot(&mut self, gallery: &Gallery, picture: Picture, spot: &Spot) {
        let half = Point::from((spot.size / 2.0, spot.size / 2.0));
        let rect = Rectangle::new(spot.center - half, (spot.size, spot.size).into());
        self.push_picture(gallery, picture, rect, spot.alpha);
    }

    fn push_picture(
        &mut self,
        gallery: &Gallery,
        picture: Picture,
        rect: Rectangle<f64, Logical>,
        alpha: f32,
    ) {
        if !rect.overlaps(self.area.to_f64()) {
            return;
        }
        let corner = (rect.loc - self.area.loc.to_f64()).to_physical(self.scale);
        let size = rect.size.to_i32_round();
        let shown = gallery.show(&*self.renderer, picture, self.effects, corner, size, alpha);
        self.effects += 1;
        self.elements.extend(shown.map(Element::Effect));
    }

    fn push_panels(&mut self, output: &Output, layers: [Layer; 2]) {
        let map = layer_map_for_output(output);
        for panel in layers
            .into_iter()
            .flat_map(|layer| map.layers_on(layer).rev())
        {
            if let Some(place) = map.layer_geometry(panel) {
                let corner = place.loc.to_physical_precise_round(self.scale);
                self.elements.extend(panel.render_elements::<Element<R>>(
                    self.renderer,
                    corner,
                    self.scale,
                    1.0,
                ));
            }
        }
    }

    fn push(
        &mut self,
        window: &Window,
        place: Rectangle<i32, Logical>,
        shown: Option<Rectangle<f64, Logical>>,
        alpha: f32,
    ) {
        let scale = self.scale;
        let corner = (place.loc - self.area.loc).to_physical_precise_round(scale);
        let shadow = window.geometry().loc.to_physical_precise_round(scale);
        let surfaces = AsRenderElements::<R>::render_elements::<WaylandSurfaceRenderElement<R>>(
            window,
            self.renderer,
            corner - shadow,
            scale,
            alpha,
        );
        let Some(rect) = shown else {
            self.elements
                .extend(surfaces.into_iter().map(Element::from));
            return;
        };
        let stretch = Scale {
            x: rect.size.w / f64::from(place.size.w.max(1)),
            y: rect.size.h / f64::from(place.size.h.max(1)),
        };
        let shift = (rect.loc - place.loc.to_f64())
            .to_physical(scale)
            .to_i32_round();
        self.elements.extend(surfaces.into_iter().map(|surface| {
            let stretched = RescaleRenderElement::from_element(surface, corner, stretch);
            Element::from(RelocateRenderElement::from_element(
                stretched,
                shift,
                Relocate::Relative,
            ))
        }));
    }
}
