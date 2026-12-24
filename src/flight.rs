use euphony_ui::{
    config::{MINIMIZE_SECONDS, SWALLOW_AT},
    genie::{self, Funnel},
    spring::{FrameClock, Ramp},
};
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData, Region},
    reexports::client::{
        Dispatch, QueueHandle,
        protocol::{wl_buffer::WlBuffer, wl_callback::WlCallback, wl_surface::WlSurface},
    },
    shell::{WaylandSurface, wlr_layer::LayerSurface},
    shm::Shm,
};

use crate::{
    backdrop::{Backdrop, Content, Silent, Stage},
    capture::Picture,
    frames::Frames,
};

pub struct Flight {
    pub window: String,
    layer: LayerSurface,
    backdrop: Backdrop,
    content: Content,
    picture: Option<Picture>,
    frames: Option<Frames>,
    screen: (f32, f32),
    progress: Ramp,
    clock: FrameClock,
    leaving: bool,
    swallowed: bool,
    frame_pending: bool,
}

impl Flight {
    pub fn new<State>(
        stage: &Stage,
        compositor: &CompositorState,
        queue: &QueueHandle<State>,
        layer: LayerSurface,
        window: String,
        leaving: bool,
    ) -> Option<Self>
    where
        State: crate::backdrop::StageEvents,
    {
        let (backdrop, content) = stage.raise(queue, layer.wl_surface());
        let nothing = Region::new(compositor).ok()?;
        for surface in [layer.wl_surface(), &content.surface] {
            surface.set_input_region(Some(nothing.wl_region()));
        }
        layer.commit();
        let mut progress = Ramp::new(MINIMIZE_SECONDS);
        if !leaving {
            progress.value = 1.0;
            progress.head_to(0.0, MINIMIZE_SECONDS);
        }
        Some(Self {
            window,
            layer,
            backdrop,
            content,
            picture: None,
            frames: None,
            screen: (0.0, 0.0),
            progress,
            clock: FrameClock::default(),
            leaving,
            swallowed: !leaving,
            frame_pending: false,
        })
    }

    pub fn owns(&self, surface: &WlSurface) -> bool {
        self.layer.wl_surface() == surface
    }

    pub fn leaving(&self) -> bool {
        self.leaving
    }

    pub fn reverse(&mut self) {
        self.leaving = !self.leaving;
        self.progress
            .head_to(f32::from(self.leaving), MINIMIZE_SECONDS);
    }

    pub fn finished(&self) -> bool {
        self.picture.is_some() && self.progress.settled()
    }

    pub fn configure<State>(
        &mut self,
        queue: &QueueHandle<State>,
        shm: &Shm,
        (width, height): (u32, u32),
    ) where
        State: Dispatch<WlBuffer, Silent> + Dispatch<WlCallback, FrameCallbackData> + 'static,
    {
        self.screen = (width as f32, height as f32);
        self.frames = Frames::new(shm, width, height).ok();
        self.backdrop.resize(width, height);
        self.backdrop.show(queue, [0; 4]);
        self.layer.commit();
        self.draw(queue);
    }

    pub fn load<State>(&mut self, queue: &QueueHandle<State>, mut picture: Picture)
    where
        State: Dispatch<WlCallback, FrameCallbackData> + 'static,
    {
        picture.normalize();
        self.picture = Some(picture);
        self.draw(queue);
    }

    pub fn step<State>(&mut self, queue: &QueueHandle<State>, time: u32) -> bool
    where
        State: Dispatch<WlCallback, FrameCallbackData> + 'static,
    {
        self.frame_pending = false;
        self.progress.step(self.clock.elapsed(time));
        self.draw(queue);
        let inside = self.progress.value >= SWALLOW_AT;
        std::mem::replace(&mut self.swallowed, inside) != inside
    }

    fn draw<State>(&mut self, queue: &QueueHandle<State>)
    where
        State: Dispatch<WlCallback, FrameCallbackData> + 'static,
    {
        let (Some(frames), Some(picture)) = (&mut self.frames, &mut self.picture) else {
            return;
        };
        if self.frame_pending {
            return;
        }
        let size = picture.size;
        let Some(pixels) = picture.pixels() else {
            return;
        };
        let window = genie::centered(self.screen, (size.0 as f32, size.1 as f32));
        let progress = self.progress.value;
        let funnel = Funnel::at(progress, window, genie::mouth(self.screen.0));
        let drawn = frames.present(&self.content.surface, |canvas| {
            canvas.pour(
                pixels,
                (size.0 as usize, size.1 as usize),
                &funnel,
                genie::opacity_at(progress),
            );
        });
        if drawn {
            self.content.surface.commit();
        }
        let surface = self.layer.wl_surface();
        surface.frame(queue, FrameCallbackData(surface.clone()));
        self.frame_pending = true;
        self.layer.commit();
    }
}
