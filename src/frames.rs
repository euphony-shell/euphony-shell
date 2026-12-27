use crate::{
    canvas::{Area, Canvas},
    sheet::join,
};
use smithay_client_toolkit::{
    reexports::client::protocol::{wl_shm, wl_surface::WlSurface},
    shm::{
        CreatePoolError, Shm,
        slot::{Buffer, SlotPool},
    },
};

struct Frame {
    buffer: Buffer,
    touched: Vec<Area>,
    stale: Area,
}

pub struct Frames {
    pool: SlotPool,
    frames: Vec<Frame>,
    shown: Vec<Area>,
    width: u32,
    height: u32,
}

impl Frames {
    pub fn new(shm: &Shm, width: u32, height: u32) -> Result<Self, CreatePoolError> {
        Ok(Self {
            pool: SlotPool::new((width * height * 4 * 2) as usize, shm)?,
            frames: Vec::with_capacity(2),
            shown: Vec::new(),
            width,
            height,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn present(&mut self, surface: &WlSurface, paint: impl FnOnce(&mut Canvas)) -> bool {
        let Some(index) = self.free_frame() else {
            return false;
        };
        let Frame {
            buffer, touched, ..
        } = &mut self.frames[index];
        let Some(mut canvas) = buffer
            .canvas(&mut self.pool)
            .and_then(|pixels| Canvas::new(pixels, self.width, self.height, touched))
        else {
            return false;
        };
        paint(&mut canvas);
        let changed = canvas.into_changed();
        if let Err(error) = buffer.attach_to(surface) {
            eprintln!("failed to attach a frame: {error}");
            return false;
        }
        for &[left, top, right, bottom] in self.shown.iter().chain(&changed) {
            surface.damage_buffer(left, top, right - left, bottom - top);
        }
        self.shown = changed;
        true
    }

    pub fn repaint(
        &mut self,
        surface: &WlSurface,
        changed: Area,
        paint: impl FnOnce(&mut Canvas),
    ) -> bool {
        for frame in &mut self.frames {
            frame.stale = join(frame.stale, changed);
        }
        let Some(index) = self.free_frame() else {
            return false;
        };
        let Frame {
            buffer,
            touched,
            stale,
        } = &mut self.frames[index];
        touched.clear();
        let Some(mut canvas) = buffer
            .canvas(&mut self.pool)
            .and_then(|pixels| Canvas::new(pixels, self.width, self.height, touched))
        else {
            return false;
        };
        canvas.clip(stale.map(|edge| edge as f32));
        paint(&mut canvas);
        *stale = [0; 4];
        if let Err(error) = buffer.attach_to(surface) {
            eprintln!("failed to attach a frame: {error}");
            return false;
        }
        let [left, top, right, bottom] = changed;
        surface.damage_buffer(left, top, right - left, bottom - top);
        true
    }

    fn free_frame(&mut self) -> Option<usize> {
        if let Some(index) =
            (0..self.frames.len()).find(|&i| self.frames[i].buffer.canvas(&mut self.pool).is_some())
        {
            return Some(index);
        }
        let (width, height) = (self.width as i32, self.height as i32);
        match self
            .pool
            .create_buffer(width, height, width * 4, wl_shm::Format::Argb8888)
        {
            Ok((buffer, _)) => {
                self.frames.push(Frame {
                    buffer,
                    touched: Vec::new(),
                    stale: [0, 0, width, height],
                });
                Some(self.frames.len() - 1)
            }
            Err(error) => {
                eprintln!("failed to allocate a frame: {error}");
                None
            }
        }
    }
}
