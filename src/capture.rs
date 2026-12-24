use euphony_ui::{
    config::PREVIEW_LIMIT,
    image::{Image, Layout},
};
use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::{
        client::{
            Connection, Dispatch, Proxy, QueueHandle, WEnum, globals::GlobalList, protocol::wl_shm,
        },
        protocols::ext::{
            foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
            image_capture_source::v1::client::{
                ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
                ext_image_capture_source_v1::ExtImageCaptureSourceV1,
            },
            image_copy_capture::v1::client::{
                ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1},
                ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
                ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
            },
        },
    },
    shm::{
        Shm,
        slot::{Buffer, SlotPool},
    },
};

use crate::backdrop::Silent;

pub struct CaptureEvents;

pub trait CaptureHandler {
    fn capture(&mut self) -> Option<(&mut Capture, &Shm)>;
    fn captured(&mut self, id: String, picture: Option<Picture>);
}

pub struct Picture {
    pub size: (u32, u32),
    buffer: Buffer,
    pool: SlotPool,
    layout: Layout,
}

impl Picture {
    pub fn normalize(&mut self) {
        if let Some(pixels) = self.buffer.canvas(&mut self.pool) {
            self.layout.normalize(pixels.as_chunks_mut().0);
        }
    }

    pub fn pixels(&mut self) -> Option<&[[u8; 4]]> {
        let pixels = self.buffer.canvas(&mut self.pool)?;
        Some(pixels.as_chunks().0)
    }

    pub fn shrink(mut self) -> Option<Image> {
        let pixels = self.buffer.canvas(&mut self.pool)?;
        Image::shrink(pixels, self.size, &self.layout, PREVIEW_LIMIT)
    }
}

struct Shot {
    frame: ExtImageCopyCaptureFrameV1,
    buffer: Buffer,
    pool: SlotPool,
}

struct Active {
    id: String,
    source: ExtImageCaptureSourceV1,
    session: ExtImageCopyCaptureSessionV1,
    size: (u32, u32),
    format: Option<wl_shm::Format>,
    shot: Option<Shot>,
}

pub struct Capture {
    sources: ExtForeignToplevelImageCaptureSourceManagerV1,
    manager: ExtImageCopyCaptureManagerV1,
    active: Option<Active>,
}

impl Capture {
    pub fn new<State>(globals: &GlobalList, queue: &QueueHandle<State>) -> Option<Self>
    where
        State: Dispatch<ExtForeignToplevelImageCaptureSourceManagerV1, Silent>
            + Dispatch<ExtImageCopyCaptureManagerV1, Silent>
            + 'static,
    {
        Some(Self {
            sources: globals.bind(queue, 1..=1, Silent).ok()?,
            manager: globals.bind(queue, 1..=1, Silent).ok()?,
            active: None,
        })
    }

    pub fn idle(&self) -> bool {
        self.active.is_none()
    }

    pub fn start<State>(
        &mut self,
        queue: &QueueHandle<State>,
        id: String,
        window: &ExtForeignToplevelHandleV1,
    ) where
        State: Dispatch<ExtImageCaptureSourceV1, Silent>
            + Dispatch<ExtImageCopyCaptureSessionV1, CaptureEvents>
            + 'static,
    {
        let source = self.sources.create_source(window, queue, Silent);
        let session = self
            .manager
            .create_session(&source, Options::empty(), queue, CaptureEvents);
        self.active = Some(Active {
            id,
            source,
            session,
            size: (0, 0),
            format: None,
            shot: None,
        });
    }

    fn finish(&mut self, succeeded: bool) -> Option<(String, Option<Picture>)> {
        let active = self.active.take()?;
        active.session.destroy();
        active.source.destroy();
        let picture = active.shot.and_then(|shot| {
            shot.frame.destroy();
            let layout = active.format.and_then(layout_of)?;
            succeeded.then_some(Picture {
                size: active.size,
                buffer: shot.buffer,
                pool: shot.pool,
                layout,
            })
        });
        Some((active.id, picture))
    }
}

impl Active {
    fn shoot<State>(&mut self, shm: &Shm, queue: &QueueHandle<State>) -> Option<()>
    where
        State: Dispatch<ExtImageCopyCaptureFrameV1, CaptureEvents> + 'static,
    {
        let (width, height) = self.size;
        let format = self.format?;
        let bytes = (width as usize) * (height as usize) * 4;
        if bytes == 0 {
            return None;
        }
        let mut pool = SlotPool::new(bytes, shm).ok()?;
        let (width, height) = (width as i32, height as i32);
        let (buffer, _) = pool.create_buffer(width, height, width * 4, format).ok()?;
        let frame = self.session.create_frame(queue, CaptureEvents);
        frame.attach_buffer(buffer.wl_buffer());
        frame.damage_buffer(0, 0, width, height);
        frame.capture();
        self.shot = Some(Shot {
            frame,
            buffer,
            pool,
        });
        Some(())
    }
}

fn layout_of(format: wl_shm::Format) -> Option<Layout> {
    let (swapped, opaque) = match format {
        wl_shm::Format::Argb8888 => (false, false),
        wl_shm::Format::Xrgb8888 => (false, true),
        wl_shm::Format::Abgr8888 => (true, false),
        wl_shm::Format::Xbgr8888 => (true, true),
        _ => return None,
    };
    Some(Layout { swapped, opaque })
}

fn finish<State: CaptureHandler>(state: &mut State, succeeded: bool) {
    let finished = state
        .capture()
        .and_then(|(capture, _)| capture.finish(succeeded));
    if let Some((id, picture)) = finished {
        state.captured(id, picture);
    }
}

impl<State> Dispatch2<ExtImageCopyCaptureSessionV1, State> for CaptureEvents
where
    State: CaptureHandler + Dispatch<ExtImageCopyCaptureFrameV1, CaptureEvents> + 'static,
{
    fn event(
        &self,
        state: &mut State,
        _: &ExtImageCopyCaptureSessionV1,
        event: <ExtImageCopyCaptureSessionV1 as Proxy>::Event,
        _: &Connection,
        queue: &QueueHandle<State>,
    ) {
        use ext_image_copy_capture_session_v1::Event;
        let Some((capture, shm)) = state.capture() else {
            return;
        };
        let Some(active) = capture
            .active
            .as_mut()
            .filter(|active| active.shot.is_none())
        else {
            return;
        };
        let failed = match event {
            Event::BufferSize { width, height } => {
                active.size = (width, height);
                false
            }
            Event::ShmFormat {
                format: WEnum::Value(format),
            } => {
                if active.format.is_none() && layout_of(format).is_some() {
                    active.format = Some(format);
                }
                false
            }
            Event::Done => active.shoot(shm, queue).is_none(),
            Event::Stopped => true,
            _ => false,
        };
        if failed {
            finish(state, false);
        }
    }
}

impl<State: CaptureHandler> Dispatch2<ExtImageCopyCaptureFrameV1, State> for CaptureEvents {
    fn event(
        &self,
        state: &mut State,
        _: &ExtImageCopyCaptureFrameV1,
        event: <ExtImageCopyCaptureFrameV1 as Proxy>::Event,
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
        use ext_image_copy_capture_frame_v1::Event;
        match event {
            Event::Ready => finish(state, true),
            Event::Failed { .. } => finish(state, false),
            _ => {}
        }
    }
}
