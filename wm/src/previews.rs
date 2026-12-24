use std::cell::OnceCell;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, ExportMem, ImportAll, ImportMem, Offscreen, Renderer, Texture,
            damage::OutputDamageTracker,
            element::{AsRenderElements, surface::WaylandSurfaceRenderElement},
            gles::GlesRenderbuffer,
        },
    },
    desktop::Window,
    reexports::wayland_server::{
        Client, DisplayHandle,
        protocol::{wl_buffer::WlBuffer, wl_shm},
    },
    utils::{Buffer, Point, Rectangle, Size, Transform},
    wayland::{
        compositor::with_states,
        foreign_toplevel_list::{
            ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState,
            ForeignToplevelWeakHandle,
        },
        image_capture_source::{
            ImageCaptureSource, ImageCaptureSourceHandler, ToplevelCaptureSourceHandler,
            ToplevelCaptureSourceState,
        },
        image_copy_capture::{
            BufferConstraints, CaptureFailureReason, Frame, ImageCopyCaptureHandler,
            ImageCopyCaptureState, Session, SessionRef,
        },
        shell::xdg::XdgToplevelSurfaceData,
        shm::with_buffer_contents_mut,
    },
};

use crate::{config::TRUSTED_PROGRAM, state::Euphony};

#[derive(Default)]
struct Listed(OnceCell<ForeignToplevelHandle>);

pub struct Photo {
    window: Window,
    frame: Frame,
}

fn listed(window: &Window) -> Option<&ForeignToplevelHandle> {
    window.user_data().get_or_insert(Listed::default).0.get()
}

pub fn trusted(display: &DisplayHandle, client: &Client) -> bool {
    client
        .get_credentials(display)
        .ok()
        .and_then(|owner| std::fs::read_link(format!("/proc/{}/exe", owner.pid)).ok())
        .and_then(|path| Some(path.file_name()? == TRUSTED_PROGRAM))
        .unwrap_or(false)
}

fn names(window: &Window) -> (String, String) {
    let names = window.toplevel().and_then(|toplevel| {
        with_states(toplevel.wl_surface(), |states| {
            let data = states.data_map.get::<XdgToplevelSurfaceData>()?;
            let data = data.lock().unwrap();
            Some((data.title.clone(), data.app_id.clone()))
        })
    });
    let (title, app_id) = names.unwrap_or_default();
    (title.unwrap_or_default(), app_id.unwrap_or_default())
}

impl Euphony {
    pub fn list_window(&mut self, window: &Window) {
        let (title, app_id) = names(window);
        if let Some(handle) = listed(window) {
            handle.send_title(&title);
            handle.send_app_id(&app_id);
            handle.send_done();
            return;
        }
        let handle = self.window_list.new_toplevel::<Self>(title, app_id);
        let _ = window
            .user_data()
            .get_or_insert(Listed::default)
            .0
            .set(handle);
    }

    pub fn rename_window(&mut self, window: &Window) {
        if listed(window).is_some() {
            self.list_window(window);
            self.refresh_titles();
        }
    }

    pub fn unlist_window(&mut self, window: &Window) {
        if let Some(handle) = listed(window) {
            self.window_list.remove_toplevel(handle);
        }
    }

    pub fn title_of(&self, window: &Window) -> String {
        names(window).0
    }

    pub fn app_id_of(&self, window: &Window) -> String {
        names(window).1
    }

    pub fn name_of(&self, window: &Window) -> Option<String> {
        listed(window).map(ForeignToplevelHandle::identifier)
    }

    pub fn window_named(&self, identifier: &str) -> Option<Window> {
        self.space
            .elements()
            .chain(self.desks.parked())
            .chain(self.stars.hidden())
            .find(|window| listed(window).is_some_and(|handle| handle.identifier() == identifier))
            .cloned()
    }

    fn window_behind(&self, source: &ImageCaptureSource) -> Option<Window> {
        let handle = source
            .user_data()
            .get::<ForeignToplevelWeakHandle>()?
            .upgrade()?;
        self.window_named(&handle.identifier())
    }
}

impl Photo {
    pub fn develop<R>(self, renderer: &mut R)
    where
        R: Renderer + ImportAll + ImportMem + ExportMem,
        R: Offscreen<GlesRenderbuffer> + Bind<GlesRenderbuffer>,
        R::TextureId: Texture + Clone + 'static,
        R::Error: 'static,
    {
        let buffer = self.frame.buffer();
        let size = self.window.geometry().size;
        match shoot(renderer, &self.window, &buffer) {
            Ok(()) => {
                let everything = Rectangle::from_size((size.w, size.h).into());
                let now = smithay::utils::Clock::<smithay::utils::Monotonic>::new().now();
                self.frame
                    .success(Transform::Normal, Some(vec![everything]), now);
            }
            Err(error) => {
                eprintln!("cannot photograph a window: {error}");
                self.frame.fail(CaptureFailureReason::Unknown);
            }
        }
    }
}

fn shoot<R>(
    renderer: &mut R,
    window: &Window,
    buffer: &WlBuffer,
) -> Result<(), Box<dyn std::error::Error>>
where
    R: Renderer + ImportAll + ImportMem + ExportMem,
    R: Offscreen<GlesRenderbuffer> + Bind<GlesRenderbuffer>,
    R::TextureId: Texture + Clone + 'static,
    R::Error: 'static,
{
    let place = window.geometry();
    let (width, height) = (place.size.w, place.size.h);
    let elements: Vec<WaylandSurfaceRenderElement<R>> = window.render_elements(
        renderer,
        Point::from((-place.loc.x, -place.loc.y)),
        1.0.into(),
        1.0,
    );
    let size = Size::<i32, Buffer>::from((width, height));
    let mut target = renderer.create_buffer(Fourcc::Abgr8888, size)?;
    let mut canvas = renderer.bind(&mut target)?;
    OutputDamageTracker::new((width, height), 1.0, Transform::Normal)
        .render_output(renderer, &mut canvas, 0, &elements, [0.0; 4])
        .map_err(|error| error.to_string())?
        .sync
        .wait()?;
    let mapping =
        renderer.copy_framebuffer(&canvas, Rectangle::from_size(size), Fourcc::Abgr8888)?;
    let pixels = renderer.map_texture(&mapping)?;
    with_buffer_contents_mut(buffer, |start, length, layout| {
        let stride = layout.stride as usize;
        let row = width as usize * 4;
        let end = layout.offset as usize + stride * height as usize;
        if (layout.width, layout.height) != (width, height) || stride < row || end > length {
            return Err("the buffer does not match the window");
        }
        for (index, line) in pixels.chunks_exact(row).enumerate() {
            let place = layout.offset as usize + index * stride;
            let target = unsafe { std::slice::from_raw_parts_mut(start.add(place), row) };
            for (to, from) in target
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(line.as_chunks::<4>().0)
            {
                *to = [from[2], from[1], from[0], from[3]];
            }
        }
        Ok(())
    })??;
    Ok(())
}

impl ForeignToplevelListHandler for Euphony {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.window_list
    }
}

impl ImageCaptureSourceHandler for Euphony {}

impl ToplevelCaptureSourceHandler for Euphony {
    fn toplevel_capture_source_state(&mut self) -> &mut ToplevelCaptureSourceState {
        &mut self.capture_sources
    }

    fn toplevel_source_created(
        &mut self,
        source: ImageCaptureSource,
        toplevel: ForeignToplevelHandle,
    ) {
        source
            .user_data()
            .insert_if_missing(|| toplevel.downgrade());
    }
}

impl ImageCopyCaptureHandler for Euphony {
    fn image_copy_capture_state(&mut self) -> &mut ImageCopyCaptureState {
        &mut self.captures
    }

    fn capture_constraints(&mut self, source: &ImageCaptureSource) -> Option<BufferConstraints> {
        let size = self.window_behind(source)?.geometry().size;
        Some(BufferConstraints {
            size: (size.w, size.h).into(),
            shm: vec![wl_shm::Format::Argb8888],
            dma: None,
        })
    }

    fn new_session(&mut self, session: Session) {
        self.capture_sessions.push(session);
    }

    fn frame(&mut self, session: &SessionRef, frame: Frame) {
        match self.window_behind(&session.source()) {
            Some(window) => self.photos.push(Photo { window, frame }),
            None => frame.fail(CaptureFailureReason::Stopped),
        }
    }

    fn session_destroyed(&mut self, session: SessionRef) {
        self.capture_sessions.retain(|other| **other != session);
    }
}
