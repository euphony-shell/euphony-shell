use euphony_ui::config::Rgba;
use smithay_client_toolkit::{
    compositor::SurfaceData,
    dispatch2::Dispatch2,
    globals::GlobalData,
    reexports::{
        client::{
            Connection, Dispatch, Proxy, QueueHandle,
            globals::{BindError, GlobalList},
            protocol::{
                wl_buffer::WlBuffer, wl_compositor::WlCompositor,
                wl_subcompositor::WlSubcompositor, wl_subsurface::WlSubsurface,
                wl_surface::WlSurface,
            },
        },
        protocols::wp::{
            single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1,
            viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
        },
    },
    subcompositor::{SubcompositorState, SubsurfaceData},
};

pub struct Silent;

impl<I: Proxy, State> Dispatch2<I, State> for Silent {
    fn event(&self, _: &mut State, _: &I, _: I::Event, _: &Connection, _: &QueueHandle<State>) {}
}

pub trait StageEvents:
    Dispatch<WpViewport, Silent>
    + Dispatch<WlSurface, SurfaceData<()>>
    + Dispatch<WlSubsurface, SubsurfaceData>
    + 'static
{
}

impl<State> StageEvents for State where
    State: Dispatch<WpViewport, Silent>
        + Dispatch<WlSurface, SurfaceData<()>>
        + Dispatch<WlSubsurface, SubsurfaceData>
        + 'static
{
}

pub struct Stage {
    viewporter: WpViewporter,
    pixels: WpSinglePixelBufferManagerV1,
    subcompositor: SubcompositorState,
}

impl Stage {
    pub fn bind<State>(
        globals: &GlobalList,
        queue: &QueueHandle<State>,
        compositor: &WlCompositor,
    ) -> Result<Self, BindError>
    where
        State: Dispatch<WpViewporter, Silent>
            + Dispatch<WpSinglePixelBufferManagerV1, Silent>
            + Dispatch<WlSubcompositor, GlobalData>
            + 'static,
    {
        Ok(Self {
            viewporter: globals.bind(queue, 1..=1, Silent)?,
            pixels: globals.bind(queue, 1..=1, Silent)?,
            subcompositor: SubcompositorState::bind(compositor.clone(), globals, queue)?,
        })
    }

    pub fn raise<State: StageEvents>(
        &self,
        queue: &QueueHandle<State>,
        surface: &WlSurface,
    ) -> (Backdrop, Content) {
        let (subsurface, content) = self.subcompositor.create_subsurface(surface.clone(), queue);
        let backdrop = Backdrop {
            surface: surface.clone(),
            viewport: self.viewporter.get_viewport(surface, queue, Silent),
            pixels: self.pixels.clone(),
            shown: None,
        };
        let content = Content {
            subsurface,
            surface: content,
        };
        (backdrop, content)
    }

    pub fn sheet<State: StageEvents>(
        &self,
        queue: &QueueHandle<State>,
        surface: &WlSurface,
        content: &Content,
    ) -> (WlSubsurface, WlSurface, WpViewport) {
        let (subsurface, sheet) = self.subcompositor.create_subsurface(surface.clone(), queue);
        subsurface.place_below(&content.surface);
        let viewport = self.viewporter.get_viewport(&sheet, queue, Silent);
        (subsurface, sheet, viewport)
    }

    pub fn pane<State: StageEvents>(
        &self,
        queue: &QueueHandle<State>,
        surface: &WlSurface,
        content: &Content,
    ) -> Pane {
        let (subsurface, pane) = self.subcompositor.create_subsurface(surface.clone(), queue);
        subsurface.place_below(&content.surface);
        Pane {
            subsurface,
            backdrop: Backdrop {
                viewport: self.viewporter.get_viewport(&pane, queue, Silent),
                surface: pane,
                pixels: self.pixels.clone(),
                shown: None,
            },
        }
    }
}

pub struct Pane {
    subsurface: WlSubsurface,
    backdrop: Backdrop,
}

impl Pane {
    pub fn show<State>(
        &mut self,
        queue: &QueueHandle<State>,
        [x, y, width, height]: [u32; 4],
        color: Rgba,
    ) where
        State: Dispatch<WlBuffer, Silent> + 'static,
    {
        if width > 0 && height > 0 {
            self.subsurface.set_position(x as i32, y as i32);
            self.backdrop.resize(width, height);
            self.backdrop.show(queue, color);
        } else {
            self.backdrop.hide();
        }
        self.backdrop.surface.commit();
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.subsurface.destroy();
        self.backdrop.surface.destroy();
    }
}

pub struct Content {
    pub surface: WlSurface,
    subsurface: WlSubsurface,
}

impl Drop for Content {
    fn drop(&mut self) {
        self.subsurface.destroy();
        self.surface.destroy();
    }
}

pub struct Backdrop {
    surface: WlSurface,
    viewport: WpViewport,
    pixels: WpSinglePixelBufferManagerV1,
    shown: Option<(Rgba, WlBuffer)>,
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        self.viewport.destroy();
        if let Some((_, buffer)) = &self.shown {
            buffer.destroy();
        }
    }
}

impl Backdrop {
    pub fn resize(&self, width: u32, height: u32) {
        self.viewport.set_destination(width as i32, height as i32);
    }

    fn hide(&mut self) {
        if let Some((_, buffer)) = self.shown.take() {
            self.surface.attach(None, 0, 0);
            buffer.destroy();
        }
    }

    pub fn show<State>(&mut self, queue: &QueueHandle<State>, color: Rgba)
    where
        State: Dispatch<WlBuffer, Silent> + 'static,
    {
        if self
            .shown
            .as_ref()
            .is_some_and(|(shown, _)| *shown == color)
        {
            return;
        }
        let [r, g, b, a] = color.map(|channel| u32::from(channel) * 0x0101_0101);
        let premultiply = |channel: u32| (u64::from(channel) * u64::from(a) / 0xffff_ffff) as u32;
        let (r, g, b) = (premultiply(r), premultiply(g), premultiply(b));
        let buffer = self
            .pixels
            .create_u32_rgba_buffer(r, g, b, a, queue, Silent);
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, 1, 1);
        if let Some((_, previous)) = self.shown.replace((color, buffer)) {
            previous.destroy();
        }
    }
}
