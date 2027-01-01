use std::time::Instant;

use smithay::{
    backend::{
        allocator::{
            Allocator, Buffer, Fourcc, Modifier,
            dmabuf::{AnyError, Dmabuf, DmabufFlags},
            gbm::GbmDevice,
        },
        drm::DrmNode,
        egl::{EGLContext, context::ContextPriority, fence::EGLFence},
        renderer::{
            gles::{GlesError, GlesRenderer},
            multigpu::{
                ApiDevice, GpuManager, GraphicsApi, MultiRenderer,
                gbm::{Error, GbmGlesBackend, GbmGlesDevice},
            },
            sync::SyncPoint,
        },
    },
    reexports::rustix::io::dup,
    utils::DeviceFd,
};

use crate::config::{DRIVER_RECORD, SHARED_WIDTH_STEP, STUCK_AFTER, UNSEEN_AT_ONCE};

pub type Gpus = GpuManager<Cards>;
pub type Painter<'a> = MultiRenderer<'a, 'a, Cards, Cards>;

pub struct Cards(GbmGlesBackend<GlesRenderer, DeviceFd>);

#[derive(Debug)]
pub struct Card(GbmGlesDevice<GlesRenderer>);

impl Cards {
    pub fn add(
        &mut self,
        node: DrmNode,
        gbm: GbmDevice<DeviceFd>,
    ) -> Result<(), smithay::backend::egl::Error> {
        self.0.add_node(node, gbm)
    }

    pub fn remove(&mut self, node: &DrmNode) {
        self.0.remove_node(node);
    }
}

#[derive(Default)]
pub struct Unseen(Vec<(Instant, SyncPoint)>);

impl Unseen {
    pub fn add(&mut self, painter: &mut Painter<'_>) -> Result<(), Box<dyn std::error::Error>> {
        self.0.push((Instant::now(), mark(painter.as_mut())?));
        Ok(())
    }

    pub fn is_full(&mut self) -> bool {
        self.0
            .retain(|(since, work)| !work.is_reached() && since.elapsed() < STUCK_AFTER);
        self.0.len() >= UNSEEN_AT_ONCE
    }
}

pub fn mark(card: &mut GlesRenderer) -> Result<SyncPoint, GlesError> {
    let display = card.egl_context().display().clone();
    card.with_context(|card| match EGLFence::create(&display) {
        Ok(work) => {
            unsafe { card.Flush() };
            work.into()
        }
        Err(_) => {
            unsafe { card.Finish() };
            SyncPoint::signaled()
        }
    })
}

pub fn stop_driver_record() {
    unsafe { std::env::set_var(DRIVER_RECORD, "0") };
}

pub fn open() -> Result<Gpus, Box<dyn std::error::Error>> {
    Ok(GpuManager::new(Cards(GbmGlesBackend::with_factory(
        |display| {
            let context = EGLContext::new_with_priority(display, ContextPriority::High)?;
            Ok(unsafe { GlesRenderer::new(context)? })
        },
    )))?)
}

impl GraphicsApi for Cards {
    type Device = Card;
    type Error = Error;

    fn enumerate(&self, list: &mut Vec<Card>) -> Result<(), Error> {
        let mut cards = list.drain(..).map(|card| card.0).collect();
        let result = self.0.enumerate(&mut cards);
        list.extend(cards.into_iter().map(Card));
        result
    }

    fn needs_enumeration(&self) -> bool {
        self.0.needs_enumeration()
    }

    fn identifier() -> &'static str {
        "euphony"
    }
}

impl ApiDevice for Card {
    type Renderer = GlesRenderer;

    fn renderer(&self) -> &GlesRenderer {
        self.0.renderer()
    }

    fn renderer_mut(&mut self) -> &mut GlesRenderer {
        self.0.renderer_mut()
    }

    fn allocator(&mut self) -> &mut dyn Allocator<Buffer = Dmabuf, Error = AnyError> {
        self
    }

    fn node(&self) -> &DrmNode {
        self.0.node()
    }

    fn can_do_cross_device_imports(&self) -> bool {
        #[cfg(feature = "sabotage")]
        if std::env::var_os("EUPHONY_BREAK_SHARING").is_some() {
            return false;
        }
        self.0.can_do_cross_device_imports()
    }
}

impl Allocator for Card {
    type Buffer = Dmabuf;
    type Error = AnyError;

    fn create_buffer(
        &mut self,
        width: u32,
        height: u32,
        fourcc: Fourcc,
        modifiers: &[Modifier],
    ) -> Result<Dmabuf, AnyError> {
        let allocator = self.0.allocator();
        if modifiers != [Modifier::Linear] {
            return allocator.create_buffer(width, height, fourcc, modifiers);
        }
        let step = width.next_multiple_of(SHARED_WIDTH_STEP);
        let wide = allocator.create_buffer(step, height, fourcc, modifiers)?;
        match crop(&wide, width) {
            Some(cropped) => Ok(cropped),
            None => allocator.create_buffer(width, height, fourcc, modifiers),
        }
    }
}

fn crop(wide: &Dmabuf, width: u32) -> Option<Dmabuf> {
    let format = wide.format();
    let mut cropped = Dmabuf::builder(
        (width as i32, wide.height() as i32),
        format.code,
        format.modifier,
        DmabufFlags::empty(),
    );
    for ((handle, offset), stride) in wide.handles().zip(wide.offsets()).zip(wide.strides()) {
        cropped.add_plane(dup(handle).ok()?, offset, stride);
    }
    if let Some(node) = wide.node() {
        cropped.set_node(node);
    }
    cropped.build()
}
