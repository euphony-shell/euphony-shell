use std::sync::Mutex;

use smithay::{
    backend::renderer::{
        Color32F, ImportAll, ImportMem, Texture,
        element::{
            AsRenderElements, Element as _, Id, Kind,
            memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
            solid::SolidColorRenderElement,
            surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
            texture::TextureRenderElement,
            utils::{Relocate, RelocateRenderElement, RescaleRenderElement},
        },
        gles::GlesTexProgram,
        utils::{CommitCounter, with_renderer_surface_state},
    },
    desktop::{LayerSurface, PopupManager, Space, Window, layer_map_for_output},
    input::pointer::{CursorImageAttributes, CursorImageStatus},
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{IsAlive, Logical, Physical, Point, Rectangle, Scale, Size},
    wayland::{
        compositor::{TraversalAction, with_states, with_surface_tree_downward},
        shell::wlr_layer::Layer,
    },
    xwayland::X11Surface,
};

use euphony_ui::{
    config::{NOTCH, NOTCH_IN_FILMS},
    controls::BUTTONS_WIDTH,
    glass::Cut,
    theme::{light, theme},
};

use crate::{
    carry::Carries,
    clients::surface_of,
    config::{GLASS_SHAPES, LABEL_WIDTH, LINE_ACTIVE, LINE_IDLE, LINE_WIDTH, TITLE_HEIGHT},
    corners::{Corners, Round, Rounded},
    desks::{Desks, Parked},
    doors::{Doors, Ghost, grown},
    glass::{self, Mark, Mask, Pane, Shaded, Tools, Wish},
    inlay,
    lock::Lock,
    login::Login,
    looks::Looks,
    motion::Motions,
    night::Night,
    panels::{ABOVE, BELOW},
    snap::Preview,
    sprites::{Gallery, Picture},
    stars::{Spot, Stars},
    sway::{self, Sway},
    switcher::Parallax,
    titles::{Title, Titles, title_place},
    wallpaper::Wall,
};

type MovingSurface<R> = RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<R>>>;

smithay::backend::renderer::element::render_elements! {
    pub Element<R> where R: ImportAll + ImportMem + Corners;
    Surface=WaylandSurfaceRenderElement<R>,
    Moving=MovingSurface<R>,
    Framed=Rounded<WaylandSurfaceRenderElement<R>>,
    FramedMoving=Rounded<MovingSurface<R>>,
    FramedStrip=Rounded<MemoryRenderBufferRenderElement<R>>,
    FramedPicture=Rounded<TextureRenderElement<R::TextureId>>,
    Arrow=MemoryRenderBufferRenderElement<R>,
    Tint=SolidColorRenderElement,
    Effect=TextureRenderElement<R::TextureId>,
    Glass=Pane,
}

pub fn backdrop() -> [f32; 4] {
    let [r, g, b] = light(theme().backdrop);
    [r, g, b, 1.0]
}

fn has_picture(panel: &LayerSurface) -> bool {
    with_renderer_surface_state(panel.wl_surface(), |state| state.buffer().is_some())
        .unwrap_or_default()
}

pub struct Scene<'a> {
    pub space: &'a Space<Window>,
    pub pointer: Point<f64, Logical>,
    pub cursor: &'a CursorImageStatus,
    pub arrow: &'a MemoryRenderBuffer,
    pub carries: &'a Carries,
    pub motions: &'a Motions,
    pub desks: &'a Desks,
    pub preview: Option<&'a Preview>,
    pub stars: &'a Stars,
    pub gallery: &'a Gallery,
    pub wall: &'a Wall,
    pub mantle: &'a Wall,
    pub sway: &'a Sway,
    pub menus: &'a [X11Surface],
    pub looks: &'a Looks,
    pub doors: &'a Doors,
    pub titles: &'a Titles,
    pub parallax: Option<&'a Parallax>,
    pub shade: &'a Id,
    pub lock: &'a Lock,
    pub night: &'a Night,
    pub login: Option<&'a Login>,
    pub filmed: bool,
}

impl Scene<'_> {
    pub fn elements<R>(&self, renderer: &mut R, output: &Output) -> Vec<Element<R>>
    where
        R: Corners + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        let Some(area) = self.space.output_geometry(output) else {
            return Vec::new();
        };
        let scale = Scale::from(output.current_scale().fractional_scale());
        let size = area.size.to_physical_precise_round(scale);
        let curtain = self.login.and_then(|login| login.curtain(size));
        let mut elements = Vec::from_iter(curtain.map(Element::Tint));
        elements.extend(self.night.veil(size).map(Element::Tint));
        if self.night.is_dark() {
            return elements;
        }
        if area.to_f64().contains(self.pointer) {
            self.push_cursor(
                renderer,
                self.pointer - area.loc.to_f64(),
                scale,
                &mut elements,
            );
        }
        let covering = self.lock.is_on() || self.lock.moving();
        if !covering {
            self.push_carries(renderer, area, scale, &mut elements);
        }
        let hidden = self.lock.hides_everything();
        if !hidden {
            self.gallery.hang(renderer);
        }
        let corners = renderer.corners();
        let glazed = theme().glass.lens > 0.0;
        let tools = glazed.then(|| renderer.tools()).flatten();
        let mut view = View {
            area,
            scale,
            renderer,
            elements,
            effects: 0,
            gallery: self.gallery,
            corners,
            tools,
            filmed: self.filmed,
        };
        if covering && !hidden {
            self.push_stars(&mut view, output, true);
        }
        let opening = covering && !self.lock.is_on();
        if opening {
            view.push_panels(output, ABOVE);
        }
        if let Some(surface) = self.lock.surface_on(output) {
            view.push_lock(surface, self.lock.alpha());
        }
        let drift = self.sway.drift(area, sway::LOCK);
        let alpha = self.lock.alpha();
        let mut papers = Vec::from_iter(self.mantle.veil(view.renderer, (area.size, drift), alpha));
        if !self.mantle.covers() {
            papers.extend(self.wall.veil(view.renderer, (area.size, drift), alpha));
        }
        if !papers.is_empty() {
            self.sway.seen(sway::LOCK);
        }
        let bare = hidden || papers.is_empty();
        view.elements
            .extend(papers.into_iter().map(Element::Effect));
        if bare {
            view.elements
                .extend(self.lock.veil(size).map(Element::Tint));
        }
        if hidden {
            return view.elements;
        }
        let desk = self.desks.on(output);
        let layers = desk.map(|desk| desk.layers()).unwrap_or_default();
        let carried = desk.and_then(|desk| desk.carried());
        let height = f64::from(area.size.h);
        let slid = layers
            .iter()
            .find(|layer| layer.parked.is_none())
            .map(|layer| layer.shift * height);
        if !opening {
            view.push_panels(output, ABOVE);
        }
        for menu in self.menus.iter().rev() {
            view.push_menu(menu);
        }
        self.push_stars(&mut view, output, false);
        self.push_parallax(&mut view, output);
        for ghost in self.doors.ghosts.iter().rev() {
            view.push_ghost(ghost);
        }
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
                view.push_framed(self.titles.of(window), window, place, Some(rect), 1.0);
            }
        }
        view.push_panels(output, BELOW);
        if !view.hides(area) {
            self.sway.seen(sway::DESKTOP);
            let drift = self.sway.drift(area, sway::DESKTOP);
            let papers = self.wall.elements(view.renderer, (area.size, drift));
            view.elements
                .extend(papers.into_iter().map(Element::Effect));
        }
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
        R: Corners + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        let carded = |parallax: &Parallax| parallax.holds(window);
        if self.stars.flying(window) || self.parallax.is_some_and(carded) {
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
            None => self.space.element_bbox(window).is_some_and(|bbox| {
                let whole = bbox.merge(title_place(place));
                whole.overlaps(view.area) && !view.hides(whole)
            }),
        };
        if visible {
            let title = self.titles.of(window);
            let presence = self.doors.presence(window);
            let shown = match presence {
                Some(presence) => {
                    let above = title.map_or(0.0, |title| f64::from(title.alpha()));
                    let content = shown.unwrap_or_else(|| place.to_f64());
                    Some(grown(content, above, presence))
                }
                None => shown,
            };
            let shown = if self.lock.alpha() > 0.0 {
                Some(self.lock.sunk(shown.unwrap_or_else(|| place.to_f64())))
            } else {
                shown
            };
            let alpha = presence.unwrap_or(1.0) as f32;
            view.push_framed(title, window, place, shown, alpha);
            self.looks.remember(&*view.renderer, window, place);
        }
    }

    fn push_parallax<R>(&self, view: &mut View<'_, R>, output: &Output)
    where
        R: Corners + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        let Some(parallax) = self.parallax.filter(|parallax| parallax.dim() > 0.0) else {
            return;
        };
        let home = |window: &Window| {
            let place = self.space.element_geometry(window)?;
            Some(self.motions.rect(window).unwrap_or_else(|| place.to_f64()))
        };
        for card in parallax.cards(home) {
            let here = parallax.output == *output || home(&card.window).is_some();
            if here && card.rect.overlaps(view.area.to_f64()) && !self.stars.flying(&card.window) {
                let corner = home(&card.window).unwrap_or(card.rect).loc.to_i32_round();
                let place = Rectangle::new(corner, card.window.geometry().size);
                let title = self.titles.of(&card.window);
                view.push_framed(title, &card.window, place, Some(card.rect), card.alpha);
            }
        }
        let shade = Rectangle::from_size(view.area.size.to_physical_precise_round(view.scale));
        view.elements.push(
            SolidColorRenderElement::new(
                self.shade.clone(),
                shade,
                CommitCounter::default(),
                Color32F::from([0.0, 0.0, 0.0, 1.0]) * parallax.dim(),
                Kind::Unspecified,
            )
            .into(),
        );
    }

    fn push_stars<R>(&self, view: &mut View<'_, R>, output: &Output, locking: bool)
    where
        R: Corners + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        let flights = self
            .stars
            .flights
            .iter()
            .filter(|flight| flight.is_locking() == locking);
        for flight in flights.clone().filter(|flight| flight.passes(output)) {
            if let Some(star) = flight.star() {
                view.push_spot(Picture::Star, &star);
            }
            for spark in flight.trail() {
                view.push_spot(Picture::Spark, &spark);
            }
        }
        let covering = self.lock.is_on() || self.lock.moving();
        for wave in self
            .stars
            .waves
            .iter()
            .rev()
            .filter(|wave| wave.is_on(output) && covering == locking)
        {
            for ring in wave.rings() {
                view.push_spot(Picture::Bubble, &ring);
            }
        }
        for flight in flights.filter(|flight| flight.is_on(output)) {
            if let Some((rect, alpha)) = flight.body() {
                let title = self.titles.of(&flight.window);
                view.push_framed(title, &flight.window, flight.place, Some(rect), alpha);
            }
        }
    }

    fn push_preview<R>(&self, view: &mut View<'_, R>)
    where
        R: Corners + ImportAll + ImportMem,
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

    pub fn alone<R>(
        &self,
        renderer: &mut R,
        window: &Window,
        scale: f64,
        corner: Point<i32, Physical>,
    ) -> Vec<Element<R>>
    where
        R: Corners + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        let scale = Scale::from(scale);
        let mut elements = Vec::new();
        let shown = window.geometry();
        let under = self.space.element_under(self.pointer);
        if under.is_some_and(|(under, _)| under == window)
            && let Some(place) = self.space.element_location(window)
        {
            let at = self.pointer - place.to_f64() + corner.to_f64().to_logical(scale);
            self.push_cursor(renderer, at, scale, &mut elements);
        }
        let start = corner - shown.loc.to_physical_precise_round(scale);
        elements.extend(inlay_elements::<R, Element<R>>(
            renderer, window, start, scale,
        ));
        elements.extend(window.render_elements(renderer, start, scale, 1.0));
        elements
    }

    fn push_carries<R>(
        &self,
        renderer: &mut R,
        area: Rectangle<i32, Logical>,
        scale: Scale<f64>,
        elements: &mut Vec<Element<R>>,
    ) where
        R: Corners + ImportAll + ImportMem,
        R::TextureId: Texture + Clone + Send + 'static,
    {
        for carry in self.carries.iter() {
            let (at, alpha) = (carry.place() - area.loc.to_f64(), carry.alpha());
            let before = elements.len();
            if carry.icon.alive() {
                elements.extend(render_elements_from_surface_tree::<R, Element<R>>(
                    renderer,
                    &carry.icon,
                    at.to_physical(scale).to_i32_round(),
                    scale,
                    alpha,
                    Kind::Unspecified,
                ));
            }
            if elements.len() > before {
                carry.remember(&*renderer);
                continue;
            }
            for look in carry.looks().iter() {
                let whole = Scale::from(1.0);
                let pieces = look.elements(&*renderer, at, whole, scale, alpha);
                elements.extend(pieces.into_iter().map(Element::Effect));
            }
        }
    }

    fn push_cursor<R>(
        &self,
        renderer: &mut R,
        at: Point<f64, Logical>,
        scale: Scale<f64>,
        elements: &mut Vec<Element<R>>,
    ) where
        R: Corners + ImportAll + ImportMem,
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
                    Err(error) => log!("cannot draw the pointer: {error}"),
                }
            }
        }
    }
}

struct View<'a, R: Corners + ImportAll + ImportMem> {
    area: Rectangle<i32, Logical>,
    scale: Scale<f64>,
    renderer: &'a mut R,
    elements: Vec<Element<R>>,
    effects: usize,
    gallery: &'a Gallery,
    corners: Option<GlesTexProgram>,
    tools: Option<Tools>,
    filmed: bool,
}

impl<R> View<'_, R>
where
    R: Corners + ImportAll + ImportMem,
    R::TextureId: Texture + Clone + Send + 'static,
{
    fn hides(&self, place: Rectangle<i32, Logical>) -> bool {
        let line = LINE_WIDTH.ceil() as i32;
        let edge = Point::from((line, line));
        let framed = Rectangle::new(place.loc - edge, place.size + edge.to_size().upscale(2));
        let Some(mut seen) = framed.intersection(self.area) else {
            return true;
        };
        seen.loc -= self.area.loc;
        let solid = self.elements.iter().flat_map(|element| {
            let corner = element.geometry(self.scale).loc;
            let parts = element.opaque_regions(self.scale).into_iter();
            parts.map(move |part| Rectangle::new(part.loc + corner, part.size))
        });
        let seen = seen.to_f64().to_physical(self.scale).to_i32_up();
        seen.subtract_rects(solid).is_empty()
    }

    fn push_spot(&mut self, picture: Picture, spot: &Spot) {
        let half = Point::from((spot.size / 2.0, spot.size / 2.0));
        let rect = Rectangle::new(spot.center - half, (spot.size, spot.size).into());
        self.push_picture(picture, rect, spot.alpha);
    }

    fn push_picture(&mut self, picture: Picture, rect: Rectangle<f64, Logical>, alpha: f32) {
        if !rect.overlaps(self.area.to_f64()) {
            return;
        }
        let corner = (rect.loc - self.area.loc.to_f64()).to_physical(self.scale);
        let size = rect.size.to_i32_round();
        let Some(id) = self.gallery.effect_id(self.effects) else {
            return;
        };
        self.effects += 1;
        let shown = self
            .gallery
            .show(&*self.renderer, picture, id, corner, size, alpha);
        self.elements.extend(shown.map(Element::Effect));
    }

    fn push_menu(&mut self, menu: &X11Surface) {
        let Some(surface) = menu.wl_surface() else {
            return;
        };
        let place = menu.last_configure();
        if place.overlaps(self.area) {
            self.push_tree(&surface, Point::default(), place, None, 1.0, None);
        }
    }

    fn push_panels(&mut self, output: &Output, layers: [Layer; 2]) {
        let map = layer_map_for_output(output);
        let stands_in =
            |panel: &LayerSurface| panel.namespace() == NOTCH_IN_FILMS && has_picture(panel);
        let unwanted = if self.filmed && map.layers().any(stands_in) {
            NOTCH
        } else {
            NOTCH_IN_FILMS
        };
        for panel in layers
            .into_iter()
            .flat_map(|layer| map.layers_on(layer).rev())
            .filter(|panel| panel.namespace() != unwanted)
        {
            if let Some(place) = map.layer_geometry(panel) {
                let corner = place.loc.to_physical_precise_round(self.scale);
                self.elements.extend(panel.render_elements::<Element<R>>(
                    self.renderer,
                    corner,
                    self.scale,
                    1.0,
                ));
                self.push_panes(panel.wl_surface(), place.loc);
            }
        }
    }

    fn push_panes(&mut self, surface: &WlSurface, corner: Point<i32, Logical>) {
        if self.tools.is_none() {
            return;
        }
        let scale = self.scale;
        let wishes = glass::wanted(surface);
        let tallest = wishes.iter().map(|wish| wish.area.size.h).max();
        let frost = glass::frost(tallest.unwrap_or_default());
        let shapes: Vec<_> = wishes
            .into_iter()
            .take(GLASS_SHAPES)
            .map(|mut wish| {
                wish.area.loc += corner;
                bent(&wish, scale)
            })
            .collect();
        glass::with_marks(surface, |marks| {
            self.push_pane(&marks[0], shapes, None, (1.0, frost));
        });
    }

    fn push_lock(&mut self, surface: &WlSurface, alpha: f32) {
        let mut elements = render_elements_from_surface_tree::<R, Element<R>>(
            self.renderer,
            surface,
            Point::default(),
            self.scale,
            alpha,
            Kind::Unspecified,
        );
        if let Some(tools) = self.tools {
            for surface in tree_of(surface) {
                let id = Id::from_wayland_resource(&surface);
                if let Some(place) = elements.iter().position(|element| *element.id() == id) {
                    let seat = elements[place].geometry(self.scale);
                    let panes = self.panes_behind(&surface, tools, seat, alpha);
                    let below = place + 1;
                    elements.splice(below..below, panes.into_iter().map(Element::Glass));
                }
            }
        }
        self.elements.extend(elements);
    }

    fn panes_behind(
        &mut self,
        surface: &WlSurface,
        tools: Tools,
        seat: Rectangle<i32, Physical>,
        alpha: f32,
    ) -> Vec<Pane> {
        let wishes = glass::wanted(surface);
        if wishes.is_empty() {
            return Vec::new();
        }
        let context = self.renderer.context_id();
        let shown = with_renderer_surface_state(surface, |state| {
            Some((state.texture(context)?.clone(), state.current_commit()))
        });
        let Some((texture, commit)) = shown.flatten() else {
            return Vec::new();
        };
        let Some(drawn) = self.renderer.plain(&texture) else {
            return Vec::new();
        };
        let screen = self.area.size.to_physical_precise_round(self.scale);
        let look = (screen, self.scale.x, alpha, 0.0);
        glass::with_marks(surface, |marks| {
            let panes = marks.iter().zip(&wishes).filter_map(|(mark, wish)| {
                let mask = (wish.cut != Cut::Whole).then(|| Mask {
                    drawn: drawn.clone(),
                    seat,
                    commit,
                    cut: wish.cut,
                });
                let mut shape = bent(wish, self.scale);
                shape.area.loc += seat.loc.to_f64();
                Pane::new(mark, tools, vec![shape], None, mask, look)
            });
            panes.collect()
        })
    }

    fn push_pane(
        &mut self,
        mark: &Mark,
        shapes: Vec<glass::Bent<Physical>>,
        part: Option<Rectangle<i32, Physical>>,
        (alpha, frost): (f32, f32),
    ) {
        let screen = self.area.size.to_physical_precise_round(self.scale);
        let look = (screen, self.scale.x, alpha, frost);
        let pane = self
            .tools
            .and_then(|tools| Pane::new(mark, tools, shapes, part, None, look));
        self.elements.extend(pane.map(Element::Glass));
    }

    fn push_window_glass(
        &mut self,
        title: Option<&Title>,
        (place, content): (Rectangle<i32, Logical>, Rectangle<f64, Logical>),
        (whole, alpha): (bool, f32),
        round: Option<&Round>,
    ) {
        let (Some(title), Some(round)) = (title, round) else {
            return;
        };
        if theme().glass.is_plain() {
            return;
        }
        let part = (!whole).then(|| {
            let bar = Shape::new(title, place, content).bar;
            let corner = self.physical(bar.loc);
            let far = self.physical(bar.loc + bar.size.to_point());
            Rectangle::new(corner, (far - corner).to_size())
        });
        self.push_pane(
            &title.glass,
            vec![glass::Bent {
                area: round.clip,
                bend: round.radius,
                ear: (0.0, 0.0),
            }],
            part,
            (alpha, 0.0),
        );
    }

    fn physical(&self, at: Point<f64, Logical>) -> Point<i32, Physical> {
        (at - self.area.loc.to_f64())
            .to_physical(self.scale)
            .to_i32_round()
    }

    fn round(
        &self,
        title: Option<&Title>,
        place: Rectangle<i32, Logical>,
        content: Rectangle<f64, Logical>,
    ) -> Option<Round> {
        let shape = Shape::new(title?, place, content);
        let corner = self.physical(shape.frame.loc);
        let far = self.physical(shape.frame.loc + shape.frame.size.to_point());
        Some(Round {
            program: self.corners.clone()?,
            clip: Rectangle::new(corner, (far - corner).to_size()).to_f64(),
            radius: shape.radius * self.scale.x,
            line: 0.0,
        })
    }

    fn push_framed(
        &mut self,
        title: Option<&Title>,
        window: &Window,
        place: Rectangle<i32, Logical>,
        shown: Option<Rectangle<f64, Logical>>,
        alpha: f32,
    ) {
        let content = shown.unwrap_or_else(|| place.to_f64());
        let round = self.round(title, place, content);
        let surface = surface_of(window);
        for (popup, offset) in surface.iter().flat_map(PopupManager::popups_for_surface) {
            let corner = offset - popup.geometry().loc;
            self.push_tree(popup.wl_surface(), corner, place, shown, alpha, None);
        }
        if let Some(title) = title {
            self.push_title(title, place, content, alpha, round.as_ref());
        }
        if let Some(surface) = &surface {
            let corner = Point::default() - window.geometry().loc;
            for (inlay, offset) in inlay::surfaces(window) {
                self.push_tree(&inlay, corner + offset, place, shown, alpha, round.as_ref());
            }
            self.push_tree(surface, corner, place, shown, alpha, round.as_ref());
        }
        let whole = self.tools.is_some()
            && surface.is_some_and(|surface| !glass::wanted(&surface).is_empty());
        self.push_line(title, alpha, round.clone());
        self.push_window_glass(title, (place, content), (whole, alpha), round.as_ref());
    }

    fn push_ghost(&mut self, ghost: &Ghost) {
        let presence = ghost.presence();
        let title = ghost.title.as_ref();
        let above = title.map_or(0.0, |title| f64::from(title.alpha()));
        let content = grown(ghost.place.to_f64(), above, presence);
        if !content.overlaps(self.area.to_f64()) {
            return;
        }
        let round = self.round(title, ghost.place, content);
        let alpha = presence as f32;
        if let Some(title) = title {
            self.push_title(title, ghost.place, content, alpha, round.as_ref());
        }
        let corner = content.loc - self.area.loc.to_f64();
        let stretch = stretch(ghost.place, content);
        for look in &ghost.looks {
            for piece in look.elements(&*self.renderer, corner, stretch, self.scale, alpha) {
                self.elements.push(match &round {
                    Some(round) => Element::FramedPicture(Rounded::new(piece, round)),
                    None => Element::Effect(piece),
                });
            }
        }
        self.push_line(title, alpha, round.clone());
        self.push_window_glass(title, (ghost.place, content), (true, alpha), round.as_ref());
    }

    fn push_line(&mut self, title: Option<&Title>, alpha: f32, round: Option<Round>) {
        let (Some(title), Some(mut round)) = (title, round) else {
            return;
        };
        let strength = if title.is_active() {
            LINE_ACTIVE
        } else {
            LINE_IDLE
        };
        round.line = LINE_WIDTH * self.scale.x;
        round.radius += round.line;
        round.clip.loc -= Point::from((round.line, round.line));
        round.clip.size += Size::from((round.line * 2.0, round.line * 2.0));
        let glass = theme().glass;
        let strength = strength * (1.0 - glass.share * glass.liquid);
        let alpha = alpha * title.roundness() as f32 * strength;
        self.push_plain(Picture::Line, title.line.clone(), alpha, &round, round.clip);
    }

    fn push_plain(
        &mut self,
        picture: Picture,
        id: Id,
        alpha: f32,
        round: &Round,
        place: Rectangle<f64, Physical>,
    ) {
        let size = place.size.to_logical(self.scale).to_i32_round();
        let shown = self
            .gallery
            .show(&*self.renderer, picture, id, place.loc, size, alpha);
        self.elements
            .extend(shown.map(|shown| Element::FramedPicture(Rounded::new(shown, round))));
    }

    fn push_title(
        &mut self,
        title: &Title,
        place: Rectangle<i32, Logical>,
        content: Rectangle<f64, Logical>,
        alpha: f32,
        round: Option<&Round>,
    ) {
        let alpha = alpha * title.alpha();
        let Shape { bar, across, .. } = Shape::new(title, place, content);
        let buttons = f64::from(BUTTONS_WIDTH).min(f64::from(place.size.w));
        let label = (f64::from(place.size.w) - buttons).min(f64::from(LABEL_WIDTH));
        let from = f64::from(BUTTONS_WIDTH) - buttons;
        let right = bar.loc.x + bar.size.w - buttons * across;
        let look = (bar, across, alpha, round);
        self.push_strip(&title.buttons, (from, buttons), right, look);
        if label > 0.0 {
            self.push_strip(&title.label, (0.0, label), bar.loc.x, look);
        }
        let alpha = alpha * theme().glass.veil;
        let corner = self.physical(bar.loc);
        let far = self.physical(bar.loc + bar.size.to_point());
        let rect = Rectangle::new(corner, (far - corner).to_size());
        let (picture, color) = if title.is_active() {
            (Picture::TitleActive, theme().title_active)
        } else {
            (Picture::TitleIdle, theme().title_idle)
        };
        match round {
            Some(round) => {
                self.push_plain(picture, title.back.clone(), alpha, round, rect.to_f64());
            }
            None => {
                let [r, g, b] = light(color);
                let back = SolidColorRenderElement::new(
                    title.back.clone(),
                    rect,
                    CommitCounter::default(),
                    Color32F::from([r, g, b, 1.0]) * alpha,
                    Kind::Unspecified,
                );
                self.elements.push(back.into());
            }
        }
    }

    fn push_strip(
        &mut self,
        strip: &MemoryRenderBuffer,
        (from, width): (f64, f64),
        x: f64,
        (bar, across, alpha, round): StripLook,
    ) {
        let corner = Point::from((x, bar.loc.y)) - self.area.loc.to_f64();
        let size = Size::<f64, Logical>::from((width * across, bar.size.h)).to_i32_round::<i32>();
        if size.w < 1 || size.h < 1 {
            return;
        }
        let height = f64::from(TITLE_HEIGHT);
        let strip = MemoryRenderBufferRenderElement::from_buffer(
            self.renderer,
            corner
                .to_physical(self.scale)
                .to_i32_round::<i32>()
                .to_f64(),
            strip,
            Some(alpha),
            Some(Rectangle::new((from, 0.0).into(), (width, height).into())),
            Some(size),
            Kind::Unspecified,
        );
        match strip {
            Ok(strip) => self.elements.push(match round {
                Some(round) => Element::FramedStrip(Rounded::new(strip, round)),
                None => strip.into(),
            }),
            Err(error) => log!("cannot draw a title: {error}"),
        }
    }

    fn push_tree(
        &mut self,
        surface: &WlSurface,
        offset: Point<i32, Logical>,
        place: Rectangle<i32, Logical>,
        shown: Option<Rectangle<f64, Logical>>,
        alpha: f32,
        round: Option<&Round>,
    ) {
        let scale = self.scale;
        let corner = (place.loc - self.area.loc).to_physical_precise_round(scale);
        let surfaces = render_elements_from_surface_tree::<R, WaylandSurfaceRenderElement<R>>(
            self.renderer,
            surface,
            corner + offset.to_physical_precise_round(scale),
            scale,
            alpha,
            Kind::Unspecified,
        );
        let Some(rect) = shown else {
            self.elements
                .extend(surfaces.into_iter().map(|surface| match round {
                    Some(round) => Element::Framed(Rounded::new(surface, round)),
                    None => surface.into(),
                }));
            return;
        };
        let stretch = stretch(place, rect);
        let shift = (rect.loc - place.loc.to_f64())
            .to_physical(scale)
            .to_i32_round();
        self.elements.extend(surfaces.into_iter().map(|surface| {
            let stretched = RescaleRenderElement::from_element(surface, corner, stretch);
            let moved = RelocateRenderElement::from_element(stretched, shift, Relocate::Relative);
            match round {
                Some(round) => Element::FramedMoving(Rounded::new(moved, round)),
                None => moved.into(),
            }
        }));
    }
}

fn bent(wish: &Wish<Logical>, scale: Scale<f64>) -> glass::Bent<Physical> {
    let grown = |edge: i32| f64::from(edge) * scale.x;
    glass::Bent {
        area: wish.area.to_f64().to_physical(scale),
        bend: grown(wish.bend),
        ear: (grown(wish.ear.0), grown(wish.ear.1)),
    }
}

fn tree_of(surface: &WlSurface) -> Vec<WlSurface> {
    let mut surfaces = Vec::new();
    with_surface_tree_downward(
        surface,
        (),
        |_, _, ()| TraversalAction::DoChildren(()),
        |surface, _, ()| surfaces.push(surface.clone()),
        |_, _, ()| true,
    );
    surfaces
}

pub fn inlay_elements<R, E>(
    renderer: &mut R,
    window: &Window,
    start: Point<i32, Physical>,
    scale: Scale<f64>,
) -> Vec<E>
where
    R: ImportAll + ImportMem,
    R::TextureId: Texture + Clone + 'static,
    E: From<WaylandSurfaceRenderElement<R>>,
{
    let mut elements = Vec::new();
    for (surface, offset) in inlay::surfaces(window) {
        elements.extend(render_elements_from_surface_tree::<R, E>(
            renderer,
            &surface,
            start + offset.to_physical_precise_round(scale),
            scale,
            1.0,
            Kind::Unspecified,
        ));
    }
    elements
}

type StripLook<'a> = (Rectangle<f64, Logical>, f64, f32, Option<&'a Round>);

struct Shape {
    bar: Rectangle<f64, Logical>,
    frame: Rectangle<f64, Logical>,
    across: f64,
    radius: f64,
}

impl Shape {
    fn new(
        title: &Title,
        place: Rectangle<i32, Logical>,
        content: Rectangle<f64, Logical>,
    ) -> Self {
        let stretch = stretch(place, content);
        let height = f64::from(TITLE_HEIGHT) * stretch.y;
        let corner = content.loc - Point::from((0.0, height));
        Self {
            bar: Rectangle::new(corner, (content.size.w, height).into()),
            frame: Rectangle::new(corner, (content.size.w, content.size.h + height).into()),
            across: stretch.x,
            radius: f64::from(theme().corners)
                * title.roundness()
                * stretch.x.min(stretch.y).min(1.0),
        }
    }
}

fn stretch(place: Rectangle<i32, Logical>, shown: Rectangle<f64, Logical>) -> Scale<f64> {
    Scale {
        x: shown.size.w / f64::from(place.size.w.max(1)),
        y: shown.size.h / f64::from(place.size.h.max(1)),
    }
}
