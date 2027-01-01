use std::{
    cell::RefCell,
    ffi::CString,
    hash::{DefaultHasher, Hash, Hasher},
    ptr,
    sync::Mutex,
};

use euphony_ui::{
    glass::Cut,
    material::Glass,
    theme::{light, theme},
};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            FrameContext, Offscreen,
            element::{Element, Id, RenderElement},
            gles::{
                GlesError, GlesFrame, GlesTexture,
                ffi::{self, Gles2, types::GLuint},
            },
            utils::CommitCounter,
        },
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Buffer, Logical, Physical, Rectangle, Scale, Size, user_data::UserDataMap},
    wayland::{
        background_effect::BackgroundEffectSurfaceCachedState,
        compositor::{RectangleKind, with_states},
    },
};

use crate::{
    config::{
        GLASS_EDGE, GLASS_FROST, GLASS_LEVELS, GLASS_PANES, GLASS_REACH, GLASS_SHAPES, GLASS_STEP,
    },
    corners::Corners,
    routes,
};

const COVER: &str = include_str!("glass.vert");
const DOWN: &str = include_str!("glass-down.frag");
const UP: &str = include_str!("glass-up.frag");
const PANE: &str = include_str!("glass.frag");
const HEADS: [&str; 3] = [
    "#version 300 es\n",
    "#version 300 es\n#define FADED\n",
    "#version 300 es\n#define DRAWN\n",
];
const PASS_NAMES: [&str; 4] = ["tex", "grow", "most", "near"];
const PANE_NAMES: [&str; 17] = [
    "clear", "soft", "area", "grow", "most", "boxes", "bends", "count", "unit", "liquid", "alpha",
    "base", "mask", "seat", "full", "frost", "ears",
];

#[derive(Debug, Clone, Copy)]
pub struct Bent<Kind> {
    pub area: Rectangle<f64, Kind>,
    pub bend: f64,
    pub ear: (f64, f64),
}

#[derive(Debug, Clone, Copy)]
pub struct Wish<Kind> {
    pub area: Rectangle<i32, Kind>,
    pub bend: i32,
    pub ear: (i32, i32),
    pub cut: Cut,
}

#[derive(Debug, Clone)]
pub struct Mask {
    pub drawn: GlesTexture,
    pub seat: Rectangle<i32, Physical>,
    pub commit: CommitCounter,
    pub cut: Cut,
}

#[derive(Debug, Clone, Copy)]
struct Program<const N: usize> {
    program: GLuint,
    places: [i32; N],
}

#[derive(Debug, Clone, Copy)]
pub struct Tools {
    down: Program<4>,
    up: Program<4>,
    panes: [Program<17>; 3],
}

struct Kept(Option<Tools>);

#[derive(Debug)]
pub struct Mark {
    id: Id,
    last: Mutex<(u64, CommitCounter)>,
}

#[derive(Debug)]
pub struct Pane {
    id: Id,
    commit: CommitCounter,
    area: Rectangle<i32, Physical>,
    shapes: Vec<Bent<Physical>>,
    glass: Glass,
    base: [f32; 3],
    unit: f32,
    alpha: f32,
    frost: f32,
    tools: Tools,
    mask: Option<Mask>,
}

#[derive(Default)]
struct Layers {
    room: Size<i32, Buffer>,
    downs: [Option<GlesTexture>; GLASS_LEVELS],
    ups: [Option<GlesTexture>; GLASS_LEVELS],
}

#[derive(Clone, Copy)]
struct Step {
    from: GLuint,
    from_size: Size<i32, Buffer>,
    from_room: Size<i32, Buffer>,
    to: GLuint,
    to_size: Size<i32, Buffer>,
}

pub trait Shaded: Corners {
    fn tools(&mut self) -> Option<Tools> {
        let card = self.card();
        if let Some(kept) = card.egl_context().user_data().get::<Kept>() {
            return kept.0;
        }
        let tools = card
            .with_context(|gl| unsafe { Tools::build(gl) })
            .map_err(|error| error.to_string())
            .and_then(|built| built)
            .inspect_err(|error| log!("windows stay without glass: {error}"))
            .ok();
        let kept = card.egl_context().user_data();
        kept.insert_if_missing(|| Kept(tools));
        tools
    }
}

impl<R: Corners> Shaded for R {}

unsafe fn compile(gl: &Gles2, kind: GLuint, text: &str) -> Result<GLuint, String> {
    let text = CString::new(text).map_err(|error| error.to_string())?;
    unsafe {
        let shader = gl.CreateShader(kind);
        gl.ShaderSource(shader, 1, &text.as_ptr().cast(), ptr::null());
        gl.CompileShader(shader);
        let mut fine = 0;
        gl.GetShaderiv(shader, ffi::COMPILE_STATUS, &mut fine);
        if fine != 0 {
            return Ok(shader);
        }
        let mut words = [0_u8; 512];
        let mut length = 0;
        gl.GetShaderInfoLog(shader, 512, &mut length, words.as_mut_ptr().cast());
        gl.DeleteShader(shader);
        Err(String::from_utf8_lossy(&words[..length.max(0) as usize]).into_owned())
    }
}

impl<const N: usize> Program<N> {
    unsafe fn build(gl: &Gles2, text: &str, names: [&str; N]) -> Result<Self, String> {
        unsafe {
            let cover = compile(gl, ffi::VERTEX_SHADER, COVER)?;
            let paint = compile(gl, ffi::FRAGMENT_SHADER, text)?;
            let program = gl.CreateProgram();
            for shader in [cover, paint] {
                gl.AttachShader(program, shader);
            }
            gl.LinkProgram(program);
            for shader in [cover, paint] {
                gl.DetachShader(program, shader);
                gl.DeleteShader(shader);
            }
            let mut fine = 0;
            gl.GetProgramiv(program, ffi::LINK_STATUS, &mut fine);
            if fine == 0 {
                gl.DeleteProgram(program);
                return Err("the glass shader does not link".into());
            }
            let places = names.map(|name| {
                CString::new(name).map_or(-1, |name| {
                    gl.GetUniformLocation(program, name.as_ptr().cast())
                })
            });
            Ok(Self { program, places })
        }
    }
}

impl Tools {
    unsafe fn build(gl: &Gles2) -> Result<Self, String> {
        unsafe {
            Ok(Self {
                down: Program::build(gl, DOWN, PASS_NAMES)?,
                up: Program::build(gl, UP, PASS_NAMES)?,
                panes: {
                    let build = |cut: Cut| {
                        let text = format!("{}{PANE}", HEADS[cut as usize]);
                        Program::build(gl, &text, PANE_NAMES)
                    };
                    [build(Cut::Whole)?, build(Cut::Faded)?, build(Cut::Drawn)?]
                },
            })
        }
    }
}

impl Default for Mark {
    fn default() -> Self {
        Self {
            id: Id::new(),
            last: Mutex::default(),
        }
    }
}

impl Mark {
    fn commit(&self, look: u64) -> CommitCounter {
        let mut last = self.last.lock().unwrap();
        if last.0 != look {
            last.0 = look;
            last.1.increment();
        }
        last.1
    }
}

#[derive(Default)]
struct Marks([Mark; GLASS_PANES]);

pub fn with_marks<T>(surface: &WlSurface, work: impl FnOnce(&[Mark]) -> T) -> T {
    with_states(surface, |states| {
        states.data_map.insert_if_missing_threadsafe(Marks::default);
        work(&states.data_map.get::<Marks>().unwrap().0)
    })
}

pub fn wanted(surface: &WlSurface) -> Vec<Wish<Logical>> {
    with_states(surface, |states| {
        let mut cached = states
            .cached_state
            .get::<BackgroundEffectSurfaceCachedState>();
        let region = cached.current().blur_region.as_ref();
        let parts = region.map_or(&[][..], |region| &region.rects);
        shapes(parts.iter().map(|(kind, part)| {
            let added = matches!(kind, RectangleKind::Add);
            (added, *part)
        }))
    })
}

fn shapes<Kind>(parts: impl Iterator<Item = (bool, Rectangle<i32, Kind>)>) -> Vec<Wish<Kind>> {
    let mut wishes: Vec<Wish<Kind>> = Vec::new();
    let mut open = false;
    for (added, part) in parts {
        if !added {
            if let Some(wish) = wishes.last_mut().filter(|wish| wish.area == part) {
                wish.cut = if open { Cut::Drawn } else { Cut::Faded };
                open = false;
            }
            continue;
        }
        if let Some(Wish { area, bend, .. }) = wishes.last_mut().filter(|_| open) {
            let inset = part.loc.x - area.loc.x;
            let even = part.loc.y - area.loc.y == inset
                && area.size.w - part.size.w == inset * 2
                && area.size.h - part.size.h == inset * 2;
            if inset >= 0 && even {
                *bend = inset;
                open = false;
                continue;
            }
        }
        if let Some(Wish { area, ear, .. }) = wishes.last_mut().filter(|_| !open) {
            let wide = area.loc.x - part.loc.x;
            let under = part.loc.y - area.loc.y;
            let even = part.size.w - area.size.w == wide * 2 && part.size.h == wide;
            if wide > 0 && even && (0..area.size.h).contains(&under) {
                *ear = (wide, under);
                continue;
            }
        }
        if wishes.len() == GLASS_PANES {
            break;
        }
        wishes.push(Wish {
            area: part,
            bend: 0,
            ear: (0, 0),
            cut: Cut::Whole,
        });
        open = true;
    }
    wishes.retain(|wish| !wish.area.is_empty());
    wishes
}

pub fn frost(height: i32) -> f32 {
    let (clear, full) = GLASS_FROST;
    routes::smooth(routes::between(f64::from(height), clear, full)) as f32
}

fn half(size: Size<i32, Buffer>) -> Size<i32, Buffer> {
    ((size.w + 1) / 2, (size.h + 1) / 2).into()
}

impl Pane {
    pub fn new(
        mark: &Mark,
        tools: Tools,
        shapes: Vec<Bent<Physical>>,
        part: Option<Rectangle<i32, Physical>>,
        mask: Option<Mask>,
        (screen, scale, alpha, frost): (Size<i32, Physical>, f64, f32, f32),
    ) -> Option<Self> {
        let theme = theme();
        let whole = shapes
            .iter()
            .map(|shape| shape.area)
            .reduce(Rectangle::merge)?;
        let edge = (GLASS_EDGE * scale).ceil() as i32;
        let mut area = part.unwrap_or_else(|| whole.to_i32_up());
        area.loc -= (edge, edge).into();
        area.size += (edge * 2, edge * 2).into();
        let area = area.intersection(Rectangle::from_size(screen))?;
        if area.is_empty() || alpha <= 0.0 {
            return None;
        }
        let glass = theme.glass;
        let mut look = DefaultHasher::new();
        for Bent { area, bend, ear } in &shapes {
            let numbers = [area.loc.x, area.loc.y, area.size.w, area.size.h];
            numbers.map(f64::to_bits).hash(&mut look);
            [*bend, ear.0, ear.1].map(f64::to_bits).hash(&mut look);
        }
        [glass.liquid, glass.reach, frost]
            .map(f32::to_bits)
            .hash(&mut look);
        theme.panel[..3].hash(&mut look);
        if let Some(mask) = &mask {
            glass.tone.to_bits().hash(&mut look);
            let drawn = mask.commit.distance(Some(CommitCounter::default()));
            drawn.hash(&mut look);
        }
        Some(Self {
            id: mark.id.clone(),
            commit: mark.commit(look.finish()),
            area,
            shapes,
            glass,
            base: light(theme.panel),
            unit: scale as f32,
            alpha,
            frost,
            tools,
            mask,
        })
    }

    fn capture(&self, frame: &mut GlesFrame<'_, '_>, layers: &mut Layers) -> Result<(), GlesError> {
        let area = self.area;
        let mut sizes = [half((area.size.w, area.size.h).into()); GLASS_LEVELS];
        for level in 1..GLASS_LEVELS {
            sizes[level] = half(sizes[level - 1]);
        }
        let liquid = self.glass.liquid;
        let (clear, soft) = (liquid > 0.0, liquid < 1.0 || self.frost > 0.0);
        layers.fit(frame, sizes[0], (clear, soft))?;
        let id = |texture: &Option<GlesTexture>| texture.as_ref().map_or(0, GlesTexture::tex_id);
        let downs = layers.downs.each_ref().map(id);
        let ups = layers.ups.each_ref().map(id);
        let rooms = layers.rooms();
        let step = |(from, one): (GLuint, usize), (to, other): (GLuint, usize)| Step {
            from,
            from_size: sizes[one],
            from_room: rooms[one],
            to,
            to_size: sizes[other],
        };
        let reach = GLASS_REACH.0 + GLASS_REACH.1 * self.glass.reach;
        let reach = reach * self.unit;
        frame.with_context(|gl| unsafe {
            let before = State::save(gl);
            let mut desk = 0;
            gl.GenFramebuffers(1, &mut desk);
            gl.Disable(ffi::BLEND);
            gl.Disable(ffi::SCISSOR_TEST);
            gl.BindFramebuffer(ffi::DRAW_FRAMEBUFFER, desk);
            attach(gl, downs[0]);
            gl.BlitFramebuffer(
                area.loc.x,
                area.loc.y,
                area.loc.x + area.size.w,
                area.loc.y + area.size.h,
                0,
                0,
                sizes[0].w,
                sizes[0].h,
                ffi::COLOR_BUFFER_BIT,
                ffi::LINEAR,
            );
            gl.BindFramebuffer(ffi::FRAMEBUFFER, desk);
            let Tools { down, up, .. } = &self.tools;
            if soft {
                for level in 1..GLASS_LEVELS {
                    let way = step((downs[level - 1], level - 1), (downs[level], level));
                    pass(gl, down, &way, reach);
                }
                let last = GLASS_LEVELS - 1;
                let mut from = (downs[last], last);
                for level in (0..last).rev() {
                    let to = (ups[level], level);
                    pass(gl, up, &step(from, to), reach);
                    from = to;
                }
            }
            if clear {
                let way = step((downs[0], 0), (ups[GLASS_LEVELS - 1], 0));
                pass(gl, up, &way, reach);
            }
            gl.DeleteFramebuffers(1, &desk);
            before.restore(gl);
        })
    }

    fn show(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        damage: &[Rectangle<i32, Physical>],
        layers: &Layers,
    ) -> Result<(), GlesError> {
        let area = self.area;
        let room = layers.room.to_f64();
        let size = half((area.size.w, area.size.h).into()).to_f64();
        let id = |texture: &Option<GlesTexture>| texture.as_ref().map_or(0, GlesTexture::tex_id);
        let pictures = [id(&layers.ups[GLASS_LEVELS - 1]), id(&layers.ups[0])];
        let grow = [
            size.w / room.w / f64::from(area.size.w),
            size.h / room.h / f64::from(area.size.h),
        ];
        let most = [(size.w - 0.5) / room.w, (size.h - 0.5) / room.h];
        let mut boxes = [[0.0_f32; 4]; GLASS_SHAPES];
        let mut bends = [0.0_f32; GLASS_SHAPES];
        let mut ears = [[0.0_f32; 2]; GLASS_SHAPES];
        for (index, shape) in self.shapes.iter().take(GLASS_SHAPES).enumerate() {
            let Bent { area, bend, ear } = shape;
            boxes[index] = [area.loc.x, area.loc.y, area.size.w, area.size.h].map(|n| n as f32);
            bends[index] = *bend as f32;
            ears[index] = [ear.0 as f32, (area.loc.y + ear.1) as f32];
        }
        let count = self.shapes.len().min(GLASS_SHAPES) as i32;
        frame.with_context(|gl| unsafe {
            let before = State::save(gl);
            let cut = self.mask.as_ref().map_or(Cut::Whole, |mask| mask.cut);
            let Program { program, places } = self.tools.panes[cut as usize];
            gl.UseProgram(program);
            for (index, picture) in pictures.into_iter().enumerate() {
                gl.ActiveTexture(ffi::TEXTURE0 + index as u32);
                gl.BindTexture(ffi::TEXTURE_2D, picture);
                gl.Uniform1i(places[index], index as i32);
            }
            let [x, y, w, h] = [area.loc.x, area.loc.y, area.size.w, area.size.h].map(|n| n as f32);
            gl.Uniform4f(places[2], x, y, w, h);
            gl.Uniform2f(places[3], grow[0] as f32, grow[1] as f32);
            gl.Uniform2f(places[4], most[0] as f32, most[1] as f32);
            gl.Uniform4fv(places[5], GLASS_SHAPES as i32, boxes.as_ptr().cast());
            gl.Uniform1fv(places[6], GLASS_SHAPES as i32, bends.as_ptr());
            gl.Uniform1i(places[7], count);
            gl.Uniform1f(places[8], self.unit);
            gl.Uniform1f(places[9], self.glass.liquid);
            gl.Uniform1f(places[10], self.alpha);
            gl.Uniform1f(places[15], self.frost);
            gl.Uniform2fv(places[16], GLASS_SHAPES as i32, ears.as_ptr().cast());
            let [r, g, b] = self.base;
            gl.Uniform3f(places[11], r, g, b);
            if let Some(mask) = &self.mask {
                gl.ActiveTexture(ffi::TEXTURE2);
                gl.BindTexture(ffi::TEXTURE_2D, mask.drawn.tex_id());
                soften(gl);
                gl.Uniform1i(places[12], 2);
                let seat = mask.seat;
                let [x, y, w, h] = [seat.loc.x, seat.loc.y, seat.size.w, seat.size.h];
                gl.Uniform4f(places[13], x as f32, y as f32, w as f32, h as f32);
                gl.Uniform1f(places[14], 1.0 / self.glass.ink());
            }
            gl.Enable(ffi::BLEND);
            gl.BlendFunc(ffi::ONE, ffi::ONE_MINUS_SRC_ALPHA);
            gl.Enable(ffi::SCISSOR_TEST);
            for part in damage {
                let seen = Rectangle::new(part.loc + area.loc, part.size);
                if let Some(seen) = seen.intersection(area) {
                    gl.Scissor(seen.loc.x, seen.loc.y, seen.size.w, seen.size.h);
                    gl.DrawArrays(ffi::TRIANGLES, 0, 3);
                }
            }
            for unit in [ffi::TEXTURE2, ffi::TEXTURE1] {
                gl.ActiveTexture(unit);
                gl.BindTexture(ffi::TEXTURE_2D, 0);
            }
            before.restore(gl);
        })
    }
}

struct State {
    frame: i32,
    view: [i32; 4],
    cut: [i32; 4],
    cutting: bool,
    blending: bool,
}

impl State {
    unsafe fn save(gl: &Gles2) -> Self {
        let (mut frame, mut view, mut cut) = (0, [0; 4], [0; 4]);
        unsafe {
            gl.GetIntegerv(ffi::FRAMEBUFFER_BINDING, &mut frame);
            gl.GetIntegerv(ffi::VIEWPORT, view.as_mut_ptr());
            gl.GetIntegerv(ffi::SCISSOR_BOX, cut.as_mut_ptr());
            Self {
                frame,
                view,
                cut,
                cutting: gl.IsEnabled(ffi::SCISSOR_TEST) == ffi::TRUE,
                blending: gl.IsEnabled(ffi::BLEND) == ffi::TRUE,
            }
        }
    }

    unsafe fn restore(self, gl: &Gles2) {
        let set = |kind, on| unsafe {
            if on {
                gl.Enable(kind)
            } else {
                gl.Disable(kind)
            }
        };
        set(ffi::SCISSOR_TEST, self.cutting);
        set(ffi::BLEND, self.blending);
        unsafe {
            gl.BindFramebuffer(ffi::FRAMEBUFFER, self.frame as GLuint);
            gl.Viewport(self.view[0], self.view[1], self.view[2], self.view[3]);
            gl.Scissor(self.cut[0], self.cut[1], self.cut[2], self.cut[3]);
            gl.ActiveTexture(ffi::TEXTURE0);
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            gl.UseProgram(0);
        }
    }
}

unsafe fn attach(gl: &Gles2, texture: GLuint) {
    unsafe {
        gl.FramebufferTexture2D(
            ffi::DRAW_FRAMEBUFFER,
            ffi::COLOR_ATTACHMENT0,
            ffi::TEXTURE_2D,
            texture,
            0,
        );
    }
}

unsafe fn pass(gl: &Gles2, tool: &Program<4>, step: &Step, reach: f32) {
    let (from, room) = (step.from_size.to_f64(), step.from_room.to_f64());
    let to = step.to_size.to_f64();
    let grow = [from.w / to.w / room.w, from.h / to.h / room.h].map(|share| share as f32);
    let most = [(from.w - 0.5) / room.w, (from.h - 0.5) / room.h].map(|edge| edge as f32);
    let near = grow.map(|share| share * 0.5 * reach);
    unsafe {
        attach(gl, step.to);
        gl.Viewport(0, 0, step.to_size.w, step.to_size.h);
        gl.UseProgram(tool.program);
        gl.ActiveTexture(ffi::TEXTURE0);
        gl.BindTexture(ffi::TEXTURE_2D, step.from);
        gl.Uniform1i(tool.places[0], 0);
        gl.Uniform2f(tool.places[1], grow[0], grow[1]);
        gl.Uniform2f(tool.places[2], most[0], most[1]);
        gl.Uniform2f(tool.places[3], near[0], near[1]);
        gl.DrawArrays(ffi::TRIANGLES, 0, 3);
    }
}

impl Layers {
    fn rooms(&self) -> [Size<i32, Buffer>; GLASS_LEVELS] {
        let mut rooms = [self.room; GLASS_LEVELS];
        for level in 1..GLASS_LEVELS {
            rooms[level] = half(rooms[level - 1]);
        }
        rooms
    }

    fn fit(
        &mut self,
        frame: &mut GlesFrame<'_, '_>,
        size: Size<i32, Buffer>,
        (clear, soft): (bool, bool),
    ) -> Result<(), GlesError> {
        let round = |edge: i32| (edge + GLASS_STEP - 1) / GLASS_STEP * GLASS_STEP;
        let room = Size::from((round(size.w), round(size.h)));
        if room != self.room {
            *self = Self {
                room,
                ..Self::default()
            };
        }
        let rooms = self.rooms();
        let last = GLASS_LEVELS - 1;
        let mut ready = |place: &mut Option<GlesTexture>, wanted: bool, room| {
            if !wanted {
                *place = None;
            } else if place.is_none() {
                let mut guard = frame.renderer();
                let made: GlesTexture = guard.as_mut().create_buffer(Fourcc::Abgr8888, room)?;
                smooth(guard.as_mut(), &made)?;
                *place = Some(made);
            }
            Ok::<_, GlesError>(())
        };
        for (level, room) in rooms.into_iter().enumerate() {
            ready(&mut self.downs[level], soft || level == 0, room)?;
            if level < last {
                ready(&mut self.ups[level], soft, room)?;
            }
        }
        ready(&mut self.ups[last], clear, rooms[0])
    }
}

fn smooth(
    card: &mut smithay::backend::renderer::gles::GlesRenderer,
    texture: &GlesTexture,
) -> Result<(), GlesError> {
    let id = texture.tex_id();
    card.with_context(|gl| unsafe {
        gl.BindTexture(ffi::TEXTURE_2D, id);
        soften(gl);
        gl.BindTexture(ffi::TEXTURE_2D, 0);
    })
}

unsafe fn soften(gl: &Gles2) {
    for (name, value) in [
        (ffi::TEXTURE_MIN_FILTER, ffi::LINEAR),
        (ffi::TEXTURE_MAG_FILTER, ffi::LINEAR),
        (ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE),
        (ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE),
    ] {
        unsafe { gl.TexParameteri(ffi::TEXTURE_2D, name, value as i32) };
    }
}

impl Element for Pane {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        let size = (f64::from(self.area.size.w), f64::from(self.area.size.h));
        Rectangle::from_size(size.into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.area
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }

    fn is_framebuffer_effect(&self) -> bool {
        true
    }
}

impl<R: Corners> RenderElement<R> for Pane {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        _dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        let Some(layers) = cache.and_then(|cache| cache.get::<RefCell<Layers>>()) else {
            return Ok(());
        };
        let shown = R::on_card(frame, |frame| self.show(frame, damage, &layers.borrow()));
        if let Err(error) = shown {
            log!("cannot draw glass: {error}");
        }
        Ok(())
    }

    fn capture_framebuffer(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        _dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), R::Error> {
        let layers = cache.get_or_insert(RefCell::<Layers>::default);
        let seen = R::on_card(frame, |frame| self.capture(frame, &mut layers.borrow_mut()));
        if let Err(error) = seen {
            log!("cannot look behind glass: {error}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    type Told = (Rectangle<i32, Logical>, i32, Cut);

    fn told(parts: impl Iterator<Item = (bool, Rectangle<i32, Logical>)>) -> Vec<Told> {
        let wishes = shapes(parts).into_iter();
        wishes
            .map(|wish| (wish.area, wish.bend, wish.cut))
            .collect()
    }

    #[test]
    fn an_inner_part_tells_how_much_a_corner_bends() {
        let [whole, inner] = [part(10, 0, 100, 40), part(24, 14, 72, 12)];
        let added = [(true, whole), (true, inner)];
        assert_eq!(told(added.into_iter()), [(whole, 14, Cut::Whole)]);
    }

    #[test]
    fn a_wider_part_tells_where_glass_flows_outwards() {
        let [whole, inner] = [part(10, 0, 100, 90), part(24, 14, 72, 62)];
        let ear = part(4, 32, 112, 6);
        let wishes = |parts: &[_]| {
            let wishes = shapes(parts.iter().map(|part| (true, *part))).into_iter();
            wishes.map(|wish| (wish.bend, wish.ear)).collect::<Vec<_>>()
        };
        assert_eq!(wishes(&[whole, inner, ear]), [(14, (6, 32))]);
        let lower = part(4, 90, 112, 6);
        let apart = [(14, (0, 0)), (0, (0, 0))];
        assert_eq!(wishes(&[whole, inner, lower]), apart);
    }

    #[test]
    fn a_part_taken_back_follows_what_is_drawn() {
        let [whole, inner] = [part(10, 0, 100, 40), part(24, 14, 72, 12)];
        let faded = [(true, whole), (true, inner), (false, whole)];
        let drawn = [(true, whole), (false, whole)];
        let both = faded.into_iter().chain(drawn);
        let wishes = [(whole, 14, Cut::Faded), (whole, 0, Cut::Drawn)];
        assert_eq!(told(both), wishes);
        let hole = [(true, whole), (false, inner)];
        assert_eq!(told(hole.into_iter()), [(whole, 0, Cut::Whole)]);
    }

    #[test]
    fn parts_of_other_programs_stay_square_and_few() {
        let parts = [part(0, 0, 50, 50), part(60, 0, 50, 50), part(0, 0, 0, 9)];
        let square = |index: usize| (parts[index], 0, Cut::Whole);
        let added = parts.map(|part| (true, part));
        assert_eq!(told(added.into_iter()), [square(0), square(1)]);
        let many = (0..90).map(|index| (true, part(index * 20, 0, 10, 10)));
        assert_eq!(told(many).len(), GLASS_PANES);
    }

    #[test]
    fn a_panel_turns_milky_as_it_grows() {
        let steps: Vec<f32> = (0..400).map(frost).collect();
        assert_eq!((steps[32], steps[399]), (0.0, 1.0));
        assert!(steps.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(steps.windows(2).all(|pair| pair[1] - pair[0] < 0.02));
    }

    #[test]
    fn a_mark_changes_only_with_the_look() {
        let mark = Mark::default();
        let first = mark.commit(7);
        assert_eq!(mark.commit(7), first);
        assert_ne!(mark.commit(8), first);
    }
}
