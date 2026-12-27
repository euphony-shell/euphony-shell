use std::{
    error::Error,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::{
        fd::{AsRawFd, OwnedFd, RawFd},
        unix::{
            fs::{FileExt, OpenOptionsExt},
            net::UnixStream,
        },
    },
    path::PathBuf,
    ptr, slice,
    time::Instant,
};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Frame, ImportAll, ImportMem, Offscreen, Renderer, Texture,
            damage::OutputDamageTracker,
            gles::{
                GlesError, GlesRenderbuffer, GlesRenderer, GlesTexProgram, GlesTexture, Uniform,
                UniformName, UniformType, ffi,
            },
            sync::SyncPoint,
        },
    },
    desktop::Window,
    output::Output,
    reexports::{
        calloop::{Interest, Mode, PostAction, generic::Generic},
        rustix::net::sockopt::socket_peercred,
    },
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
};

use crate::{
    corners::Corners,
    frame::{Scene, backdrop},
    previews::is_ours,
    state::Euphony,
};

const SHADER: &str = include_str!("film.frag");
const PACKED: i32 = 4;
const EMPTY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const WIDEST: f64 = 4096.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Weave {
    Video,
    Colors,
}

pub struct Film {
    recorder: UnixStream,
    connection: RawFd,
    views: Vec<View>,
    window: Option<Window>,
    weave: Weave,
    area: Rectangle<i32, Physical>,
    file: File,
    path: PathBuf,
    since: Instant,
    wanted: bool,
    stale: bool,
    stock: Option<Stock>,
    taken: Option<Taken>,
}

#[derive(Debug, Clone)]
struct View {
    output: Output,
    screen: Size<i32, Physical>,
    place: Rectangle<i32, Physical>,
}

pub struct Stock {
    reels: Vec<Reel>,
    packed: GlesRenderbuffer,
    program: Option<GlesTexProgram>,
    blank: bool,
    tray: Tray,
}

struct Reel {
    picture: GlesTexture,
    fitting: Option<Size<i32, Logical>>,
    tracker: OutputDamageTracker,
    age: usize,
}

struct Subject {
    views: Vec<View>,
    window: Option<Window>,
    area: Rectangle<i32, Physical>,
}

struct Tray {
    buffer: ffi::types::GLuint,
    row: usize,
    length: usize,
}

struct Taken {
    parts: Vec<Rectangle<i32, Physical>>,
    work: SyncPoint,
}

impl Weave {
    fn packed(self, area: Size<i32, Physical>) -> Size<i32, Physical> {
        match self {
            Self::Video => (area.w / PACKED, area.h * 3 / 2).into(),
            Self::Colors => area,
        }
    }

    fn grounds(
        self,
        area: Size<i32, Physical>,
        part: Rectangle<i32, Physical>,
    ) -> Vec<(Rectangle<i32, Physical>, [f32; 4])> {
        match self {
            Self::Colors => vec![(part, EMPTY)],
            Self::Video => {
                let across = part.size.w / PACKED;
                let left = part.loc.x / PACKED;
                let light = Rectangle::new((left, part.loc.y).into(), (across, part.size.h).into());
                let hue = Rectangle::new(
                    (left, area.h + part.loc.y / 2).into(),
                    (across, part.size.h / 2).into(),
                );
                vec![(light, [16.0 / 255.0; 4]), (hue, [128.0 / 255.0; 4])]
            }
        }
    }

    fn rows(
        self,
        damage: &[Rectangle<i32, Physical>],
        area: Rectangle<i32, Physical>,
    ) -> Option<Vec<Rectangle<i32, Physical>>> {
        let mut touched = damage.iter().filter_map(|part| part.intersection(area));
        let first = touched.next()?;
        let whole = touched.fold(first, Rectangle::merge);
        let (top, bottom) = (whole.loc.y - area.loc.y, whole.loc.y + whole.size.h);
        let bottom = bottom - area.loc.y;
        let across = self.packed(area.size).w;
        let part = |from: i32, tall: i32| Rectangle::new((0, from).into(), (across, tall).into());
        Some(match self {
            Self::Colors => vec![part(top, bottom - top)],
            Self::Video => {
                let (top, bottom) = (top / 2, (bottom + 1) / 2);
                vec![
                    part(top * 2, (bottom - top) * 2),
                    part(area.size.h + top, bottom - top),
                ]
            }
        })
    }
}

fn fitting(window: Size<i32, Logical>, room: Size<i32, Physical>) -> (f64, Point<i32, Physical>) {
    let (across, down) = (f64::from(window.w.max(1)), f64::from(window.h.max(1)));
    let scale = (f64::from(room.w) / across).min(f64::from(room.h) / down);
    let spare = |room: i32, side: f64| ((f64::from(room) - side * scale) / 2.0).round() as i32;
    (scale, (spare(room.w, across), spare(room.h, down)).into())
}

fn even(area: Rectangle<f64, Physical>) -> Rectangle<i32, Physical> {
    let near = |length: f64, step: i32| (length / f64::from(step)).round() as i32 * step;
    Rectangle::new(
        (near(area.loc.x, PACKED), near(area.loc.y, 2)).into(),
        (
            near(area.size.w, PACKED).max(PACKED),
            near(area.size.h, 2).max(2),
        )
            .into(),
    )
}

fn side_by_side(screens: &[(Rectangle<i32, Logical>, f64)]) -> Vec<Rectangle<i32, Physical>> {
    let areas = screens.iter().map(|(area, _)| *area);
    let Some(whole) = areas.reduce(Rectangle::merge) else {
        return Vec::new();
    };
    let finest = screens
        .iter()
        .fold(0.0, |most: f64, (_, scale)| most.max(*scale));
    let longest = f64::from(whole.size.w.max(whole.size.h).max(1));
    let scale = finest.min(WIDEST / longest);
    screens
        .iter()
        .map(|(area, _)| {
            let corner = (area.loc - whole.loc).to_f64().to_physical(scale);
            even(Rectangle::new(
                corner,
                area.size.to_f64().to_physical(scale),
            ))
        })
        .collect()
}

fn screen_size(output: &Output) -> Option<Size<i32, Physical>> {
    let size = output.current_mode()?.size;
    Some(output.current_transform().transform_size(size))
}

fn fitted(
    area: Rectangle<i32, Physical>,
    screen: Size<i32, Physical>,
) -> Option<Rectangle<i32, Physical>> {
    let mut area = area.intersection(Rectangle::from_size(screen))?;
    area.size.w -= area.size.w % PACKED;
    area.size.h -= area.size.h % 2;
    (area.size.w > 0 && area.size.h > 0).then_some(area)
}

fn wish(text: &str) -> Option<(&str, Rectangle<i32, Physical>)> {
    let mut words = text.split(' ');
    let screen = words.next()?;
    let mut number = || words.next()?.parse::<i32>().ok().filter(|edge| *edge >= 0);
    let corner = Point::from((number()?, number()?));
    let area = Rectangle::new(corner, (number()?, number()?).into());
    words.next().is_none().then_some((screen, area))
}

impl Tray {
    fn new(card: &mut GlesRenderer, size: Size<i32, Physical>) -> Result<Self, GlesError> {
        let row = size.w as usize * 4;
        let length = row * size.h as usize;
        let mut buffer = 0;
        card.with_context(|card| unsafe {
            card.GenBuffers(1, &mut buffer);
            card.BindBuffer(ffi::PIXEL_PACK_BUFFER, buffer);
            card.BufferData(
                ffi::PIXEL_PACK_BUFFER,
                length as isize,
                ptr::null(),
                ffi::STREAM_READ,
            );
            card.BindBuffer(ffi::PIXEL_PACK_BUFFER, 0);
        })?;
        Ok(Self {
            buffer,
            row,
            length,
        })
    }

    fn fill(&self, card: &ffi::Gles2, parts: &[Rectangle<i32, Physical>]) {
        unsafe {
            card.BindBuffer(ffi::PIXEL_PACK_BUFFER, self.buffer);
            card.ReadBuffer(ffi::COLOR_ATTACHMENT0);
            for part in parts {
                card.ReadPixels(
                    part.loc.x,
                    part.loc.y,
                    part.size.w,
                    part.size.h,
                    ffi::RGBA,
                    ffi::UNSIGNED_BYTE,
                    ptr::without_provenance_mut(self.row * part.loc.y as usize),
                );
            }
            card.ReadBuffer(ffi::NONE);
            card.BindBuffer(ffi::PIXEL_PACK_BUFFER, 0);
        }
    }

    fn pour(
        &self,
        card: &ffi::Gles2,
        parts: &[Rectangle<i32, Physical>],
        file: &File,
    ) -> io::Result<()> {
        unsafe {
            card.BindBuffer(ffi::PIXEL_PACK_BUFFER, self.buffer);
            let start = card.MapBufferRange(
                ffi::PIXEL_PACK_BUFFER,
                0,
                self.length as isize,
                ffi::MAP_READ_BIT,
            );
            let poured = if start.is_null() {
                Err(io::Error::other("the picture cannot be read"))
            } else {
                let pixels = slice::from_raw_parts(start.cast::<u8>(), self.length);
                parts.iter().try_for_each(|part| {
                    let place = self.row * part.loc.y as usize;
                    let length = self.row * part.size.h as usize;
                    file.write_all_at(&pixels[place..place + length], place as u64)
                })
            };
            card.UnmapBuffer(ffi::PIXEL_PACK_BUFFER);
            card.BindBuffer(ffi::PIXEL_PACK_BUFFER, 0);
            poured
        }
    }

    fn discard(self, card: &mut GlesRenderer) -> Result<(), GlesError> {
        card.with_context(|card| unsafe { card.DeleteBuffers(1, &self.buffer) })
    }
}

impl View {
    fn whole(output: Output, screen: Size<i32, Physical>) -> Self {
        Self {
            output,
            screen,
            place: Rectangle::from_size(screen),
        }
    }

    fn placed(&self, damage: &Rectangle<i32, Physical>) -> Rectangle<i32, Physical> {
        if self.place.size == self.screen {
            return Rectangle::new(damage.loc + self.place.loc, damage.size);
        }
        let across = f64::from(self.place.size.w) / f64::from(self.screen.w);
        let down = f64::from(self.place.size.h) / f64::from(self.screen.h);
        let (left, right) = (damage.loc.x, damage.loc.x + damage.size.w);
        let (top, bottom) = (damage.loc.y, damage.loc.y + damage.size.h);
        let before = |edge: i32, scale: f64| (f64::from(edge) * scale).floor() as i32 - 1;
        let after = |edge: i32, scale: f64| (f64::from(edge) * scale).ceil() as i32 + 1;
        let corner = Point::from((before(left, across), before(top, down)));
        let end = Point::from((after(right, across), after(bottom, down)));
        Rectangle::from_extremities(corner + self.place.loc, end + self.place.loc)
    }
}

impl Reel {
    fn new<R>(renderer: &mut R, view: &View) -> Result<Self, R::Error>
    where
        R: Offscreen<GlesTexture>,
    {
        let screen = view.screen;
        let scale = view.output.current_scale().fractional_scale();
        Ok(Self {
            picture: renderer.create_buffer(Fourcc::Abgr8888, (screen.w, screen.h).into())?,
            fitting: None,
            tracker: OutputDamageTracker::new(screen, scale, Transform::Normal),
            age: 0,
        })
    }

    fn paint<R>(
        &mut self,
        renderer: &mut R,
        scene: &Scene<'_>,
        view: &View,
        window: Option<&Window>,
    ) -> Result<Vec<Rectangle<i32, Physical>>, Box<dyn Error>>
    where
        R: Corners + ImportAll + ImportMem,
        R: Offscreen<GlesTexture> + Bind<GlesTexture>,
        R::TextureId: Texture + Clone + Send + 'static,
        R::Error: 'static,
    {
        let (elements, ground) = match window {
            None => (scene.elements(renderer, &view.output), backdrop()),
            Some(window) => {
                let size = window.geometry().size;
                let (scale, corner) = fitting(size, view.screen);
                if self.fitting.replace(size) != Some(size) {
                    self.tracker = OutputDamageTracker::new(view.screen, scale, Transform::Normal);
                    self.age = 0;
                }
                (scene.alone(renderer, window, scale, corner), EMPTY)
            }
        };
        let mut canvas = renderer.bind(&mut self.picture)?;
        let painted = self
            .tracker
            .render_output(renderer, &mut canvas, self.age, &elements, ground)
            .map_err(|error| error.to_string())?;
        self.age = 1;
        let damage = painted.damage.into_iter().flatten();
        Ok(damage.map(|part| view.placed(part)).collect())
    }
}

impl Stock {
    fn new<R>(
        renderer: &mut R,
        views: &[View],
        area: Size<i32, Physical>,
        weave: Weave,
    ) -> Result<Self, Box<dyn Error>>
    where
        R: Corners + Offscreen<GlesTexture>,
        R::Error: 'static,
    {
        let reels = views.iter().map(|view| Reel::new(renderer, view));
        let reels = reels.collect::<Result<_, _>>()?;
        let card = renderer.card();
        let packed = weave.packed(area);
        let uniforms = [
            UniformName::new("corner", UniformType::_2f),
            UniformName::new("screen", UniformType::_2f),
            UniformName::new("height", UniformType::_1f),
        ];
        Ok(Self {
            reels,
            packed: card.create_buffer(Fourcc::Abgr8888, (packed.w, packed.h).into())?,
            program: match weave {
                Weave::Video => Some(card.compile_custom_texture_shader(SHADER, &uniforms)?),
                Weave::Colors => None,
            },
            blank: true,
            tray: Tray::new(card, packed)?,
        })
    }

    fn pack(
        &mut self,
        card: &mut GlesRenderer,
        views: &[View],
        weave: Weave,
        area: Rectangle<i32, Physical>,
        parts: &[Rectangle<i32, Physical>],
    ) -> Result<SyncPoint, GlesError> {
        let whole = Rectangle::from_size(area.size);
        let size = weave.packed(area.size);
        let mut target = card.bind(&mut self.packed)?;
        let mut frame = card.render(&mut target, size, Transform::Normal)?;
        if std::mem::take(&mut self.blank) {
            for (ground, color) in weave.grounds(area.size, whole) {
                frame.clear(color.into(), &[ground])?;
            }
        }
        for (view, reel) in views.iter().zip(&self.reels) {
            let place = Rectangle::new(view.place.loc - area.loc, view.place.size);
            let Some(seen) = place.intersection(whole) else {
                continue;
            };
            let picture = reel.picture.size();
            let (target, source) = if self.program.is_some() {
                (
                    Rectangle::from_size(size),
                    Rectangle::from_size(picture).to_f64(),
                )
            } else {
                let across = f64::from(picture.w) / f64::from(place.size.w);
                let down = f64::from(picture.h) / f64::from(place.size.h);
                let corner = (seen.loc - place.loc).to_f64();
                let source = Rectangle::new(
                    (corner.x * across, corner.y * down).into(),
                    (
                        f64::from(seen.size.w) * across,
                        f64::from(seen.size.h) * down,
                    )
                        .into(),
                );
                (seen, source)
            };
            let grounds = weave.grounds(area.size, seen);
            let touched: Vec<_> = grounds
                .iter()
                .flat_map(|(ground, _)| parts.iter().filter_map(|part| part.intersection(*ground)))
                .map(|part| Rectangle::new(part.loc - target.loc, part.size))
                .collect();
            if touched.is_empty() {
                continue;
            }
            let uniforms = [
                Uniform::new("corner", [-place.loc.x as f32, -place.loc.y as f32]),
                Uniform::new("screen", [place.size.w as f32, place.size.h as f32]),
                Uniform::new("height", area.size.h as f32),
            ];
            frame.render_texture_from_to(
                &reel.picture,
                source,
                target,
                &touched,
                &[Rectangle::from_size(target.size)],
                Transform::Normal,
                1.0,
                self.program.as_ref(),
                uniforms
                    .get(..usize::from(self.program.is_some()) * 3)
                    .unwrap_or_default(),
            )?;
        }
        frame.with_context(|card| self.tray.fill(card, parts))?;
        frame.finish()
    }
}

impl Film {
    fn is_due(&self) -> bool {
        match &self.taken {
            Some(taken) => taken.work.is_reached(),
            None => self.wanted && self.stale,
        }
    }

    fn shows(&self, output: &Output) -> bool {
        self.views.iter().any(|view| view.output == *output)
    }

    fn names(&self) -> String {
        let names: Vec<_> = self.views.iter().map(|view| view.output.name()).collect();
        names.join(",")
    }

    fn shoot<R>(
        &mut self,
        renderer: &mut R,
        scene: &Scene<'_>,
    ) -> Result<Option<OwnedFd>, Box<dyn Error>>
    where
        R: Corners + ImportAll + ImportMem,
        R: Offscreen<GlesTexture> + Bind<GlesTexture>,
        R::TextureId: Texture + Clone + Send + 'static,
        R::Error: 'static,
    {
        self.stale = false;
        let stock = match &mut self.stock {
            Some(stock) => stock,
            None => {
                let stock = Stock::new(renderer, &self.views, self.area.size, self.weave)?;
                self.stock.insert(stock)
            }
        };
        let mut damage = Vec::new();
        for (view, reel) in self.views.iter().zip(&mut stock.reels) {
            damage.extend(reel.paint(renderer, scene, view, self.window.as_ref())?);
        }
        let Some(parts) = self.weave.rows(&damage, self.area) else {
            return Ok(None);
        };
        let card = renderer.card();
        let work = stock.pack(card, &self.views, self.weave, self.area, &parts)?;
        let signal = work.export();
        self.taken = Some(Taken { parts, work });
        if signal.is_none() {
            self.develop(card)?;
        }
        Ok(signal)
    }

    fn develop(&mut self, card: &mut GlesRenderer) -> Result<(), Box<dyn Error>> {
        let (Some(taken), Some(stock)) = (self.taken.take(), &self.stock) else {
            return Ok(());
        };
        card.with_context(|card| stock.tray.pour(card, &taken.parts, &self.file))??;
        self.wanted = false;
        self.recorder.write_all(b"shot\n")?;
        Ok(())
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Euphony {
    pub fn start_film(&mut self, wish: &str, stream: &UnixStream) {
        let subject = self.part_of_screen(wish);
        self.begin_film(subject, Weave::Video, stream);
    }

    pub fn start_sharing(&mut self, wish: &str, stream: &UnixStream) {
        let subject = self.whole_of(wish);
        self.begin_film(subject, Weave::Colors, stream);
    }

    fn begin_film(
        &mut self,
        subject: Result<Subject, &'static str>,
        weave: Weave,
        stream: &UnixStream,
    ) {
        let film = subject
            .map_err(Into::into)
            .and_then(|subject| self.prepare_film(subject, weave, stream));
        match film {
            Ok(film) => {
                eprintln!("{} is being recorded", film.names());
                self.film = Some(film);
                self.announce_film();
            }
            Err(error) => {
                eprintln!("cannot record: {error}");
                let _ = (&*stream).write_all(b"cut\n");
            }
        }
    }

    fn every_screen(&self) -> Result<Subject, &'static str> {
        let mut views = Vec::new();
        let mut areas = Vec::new();
        for output in self.space.outputs() {
            let area = self.space.output_geometry(output);
            let (Some(screen), Some(area)) = (screen_size(output), area) else {
                continue;
            };
            views.push(View::whole(output.clone(), screen));
            areas.push((area, output.current_scale().fractional_scale()));
        }
        let places = side_by_side(&areas);
        for (view, place) in views.iter_mut().zip(&places) {
            view.place = *place;
        }
        let area = places.into_iter().reduce(Rectangle::merge);
        Ok(Subject {
            views,
            window: None,
            area: area.ok_or("there is no screen")?,
        })
    }

    fn part_of_screen(&self, text: &str) -> Result<Subject, &'static str> {
        if text == "screens" {
            return self.every_screen();
        }
        let (name, area) = wish(text).ok_or("the area is unclear")?;
        let output = self.screen_named(name)?;
        let screen = screen_size(&output).ok_or("the screen has no size")?;
        let area = fitted(area, screen).ok_or("the area is empty")?;
        Ok(Subject {
            views: vec![View::whole(output, screen)],
            window: None,
            area,
        })
    }

    fn whole_of(&self, text: &str) -> Result<Subject, &'static str> {
        if text == "screens" {
            return self.every_screen();
        }
        let (output, window, screen) = match text.split_once(' ') {
            Some(("screen", name)) => {
                let output = self.screen_named(name)?;
                let size = screen_size(&output);
                (output, None, size)
            }
            Some(("window", name)) => {
                let window = self.window_named(name).ok_or("there is no such window")?;
                let output = self.screen_of(&window).or_else(|| self.active_output());
                let size = window.geometry().size;
                let size = Size::from((size.w, size.h));
                (
                    output.ok_or("there is no screen")?,
                    Some(window),
                    Some(size),
                )
            }
            _ => return Err("it is unclear what to share"),
        };
        let screen = screen.ok_or("the screen has no size")?;
        let area = fitted(Rectangle::from_size(screen), screen).ok_or("there is nothing to see")?;
        Ok(Subject {
            views: vec![View::whole(output, screen)],
            window,
            area,
        })
    }

    fn screen_named(&self, name: &str) -> Result<Output, &'static str> {
        let mut screens = self.space.outputs();
        let screen = screens.find(|output| output.name() == name);
        screen.cloned().ok_or("there is no such screen")
    }

    fn prepare_film(
        &self,
        subject: Subject,
        weave: Weave,
        stream: &UnixStream,
    ) -> Result<Film, Box<dyn Error>> {
        if self.film.is_some() {
            return Err("something is already being recorded".into());
        }
        if !is_ours(socket_peercred(stream)?.pid.as_raw_pid()) {
            return Err("this program may not see the screen".into());
        }
        let Subject {
            views,
            window,
            area,
        } = subject;
        let folder = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set")?;
        let name = format!("euphony-film-{}", self.socket.to_string_lossy());
        let path = PathBuf::from(folder).join(name);
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let film = Film {
            recorder: stream.try_clone()?,
            connection: stream.as_raw_fd(),
            views,
            window,
            weave,
            area,
            file,
            path,
            since: Instant::now(),
            wanted: false,
            stale: true,
            stock: None,
            taken: None,
        };
        let (across, down) = (area.size.w, area.size.h);
        let packed = weave.packed(area.size);
        film.file.set_len(packed.w as u64 * packed.h as u64 * 4)?;
        let place = film.path.display();
        (&film.recorder).write_all(format!("rolling\t{across}\t{down}\t{place}\n").as_bytes())?;
        Ok(film)
    }

    pub fn want_shot(&mut self, stream: &UnixStream) {
        if let Some(film) = &mut self.film
            && film.connection == stream.as_raw_fd()
        {
            film.wanted = true;
        }
    }

    pub fn recorder_left(&mut self, stream: &UnixStream) {
        if let Some(film) = &self.film
            && film.connection == stream.as_raw_fd()
        {
            self.cut_film();
        }
    }

    pub fn cut_film(&mut self) {
        if let Some(mut film) = self.film.take() {
            let _ = film.recorder.write_all(b"cut\n");
            self.used_stock = film.stock.take();
            eprintln!("the recording is over");
            self.idle.touched();
            self.announce_film();
        }
    }

    pub fn announce_film(&mut self) {
        let news = match &self.film {
            Some(film) => {
                let screens = film.names();
                format!("filming\t{screens}\t{}\n", film.since.elapsed().as_secs())
            }
            None => "filming\n".into(),
        };
        self.watchers.tell(&news);
    }

    pub fn film_waits(&self) -> bool {
        self.used_stock.is_some() || self.film.as_ref().is_some_and(Film::is_due)
    }

    pub fn film_screen(&self) -> Option<&Output> {
        match self.film.as_ref()?.views.as_slice() {
            [view] => Some(&view.output),
            _ => None,
        }
    }

    pub fn screen_painted(&mut self, output: &Output) {
        if let Some(film) = &mut self.film
            && (film.window.is_some() || film.shows(output))
        {
            film.stale = true;
        }
    }

    pub fn window_lost(&mut self, window: &Window) {
        if self
            .film
            .as_ref()
            .is_some_and(|film| film.window.as_ref() == Some(window))
        {
            self.cut_film();
        }
    }

    pub fn screen_lost(&mut self, output: &Output) {
        if self.film.as_ref().is_some_and(|film| film.shows(output)) {
            self.cut_film();
        }
    }

    pub fn roll_film<R>(&mut self, renderer: &mut R)
    where
        R: Corners + ImportAll + ImportMem,
        R: Offscreen<GlesTexture> + Bind<GlesTexture>,
        R::TextureId: Texture + Clone + Send + 'static,
        R::Error: 'static,
    {
        if let Some(stock) = self.used_stock.take()
            && let Err(error) = stock.tray.discard(renderer.card())
        {
            eprintln!("a recording left something on the card: {error}");
        }
        let Some(mut film) = self.film.take_if(|film| film.is_due()) else {
            return;
        };
        let rolled = match film.taken {
            Some(_) => film.develop(renderer.card()).map(|()| None),
            None => film.shoot(renderer, &self.scene()),
        };
        self.film = Some(film);
        match rolled {
            Ok(Some(signal)) => self.wake_when_ready(signal),
            Ok(None) => {}
            Err(error) => {
                eprintln!("cannot go on recording: {error}");
                self.cut_film();
            }
        }
    }

    fn wake_when_ready(&mut self, signal: OwnedFd) {
        let signal = Generic::new(signal, Interest::READ, Mode::OneShot);
        let waiting = self
            .handle
            .insert_source(signal, |_, _, _| Ok(PostAction::Remove));
        if let Err(error) = waiting {
            eprintln!("cannot wait for a picture: {error}");
            self.cut_film();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: i32, y: i32, across: i32, down: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (across, down).into())
    }

    #[test]
    fn a_wish_names_a_screen_and_an_area() {
        assert_eq!(
            wish("eDP-1 10 20 640 480"),
            Some(("eDP-1", area(10, 20, 640, 480)))
        );
        assert_eq!(wish("eDP-1 10 20 640"), None);
        assert_eq!(wish("eDP-1 10 20 640 480 5"), None);
        assert_eq!(wish("eDP-1 -10 20 640 480"), None);
    }

    #[test]
    fn an_area_stays_on_the_screen_and_fits_the_encoder() {
        let screen = Size::from((1920, 1080));
        assert_eq!(
            fitted(area(0, 0, 1920, 1080), screen),
            Some(area(0, 0, 1920, 1080))
        );
        assert_eq!(
            fitted(area(7, 9, 603, 401), screen),
            Some(area(7, 9, 600, 400))
        );
        assert_eq!(
            fitted(area(1800, 1000, 600, 400), screen),
            Some(area(1800, 1000, 120, 80))
        );
        assert_eq!(fitted(area(1918, 0, 600, 400), screen), None);
        assert_eq!(fitted(area(3000, 0, 600, 400), screen), None);
    }

    #[test]
    fn screens_stand_in_one_picture_as_they_stand_on_the_desk() {
        let desk = |x: i32, y: i32, across: i32, down: i32| {
            Rectangle::<i32, Logical>::new((x, y).into(), (across, down).into())
        };
        assert!(side_by_side(&[]).is_empty());
        let same = [
            (desk(1920, 0, 1920, 1080), 1.0),
            (desk(0, 0, 1920, 1080), 1.0),
        ];
        let places = vec![area(1920, 0, 1920, 1080), area(0, 0, 1920, 1080)];
        assert_eq!(side_by_side(&same), places);
        let mixed = [
            (desk(0, -540, 960, 540), 2.0),
            (desk(0, 0, 1920, 1080), 1.0),
        ];
        let places = vec![area(0, 0, 1920, 1080), area(0, 1080, 3840, 2160)];
        assert_eq!(side_by_side(&mixed), places);
        let vast = [
            (desk(0, 0, 3840, 2160), 1.0),
            (desk(3840, 0, 3840, 2160), 1.0),
        ];
        let whole = side_by_side(&vast).into_iter().reduce(Rectangle::merge);
        assert_eq!(whole, Some(area(0, 0, 4096, 1152)));
    }

    #[test]
    fn damage_lands_where_its_screen_stands() {
        let output = Output::new(
            "eDP-1".into(),
            smithay::output::PhysicalProperties {
                size: (0, 0).into(),
                subpixel: smithay::output::Subpixel::Unknown,
                make: String::new(),
                model: String::new(),
                serial_number: String::new(),
            },
        );
        let mut view = View::whole(output, (1920, 1080).into());
        view.place = area(1920, 0, 1920, 1080);
        assert_eq!(view.placed(&area(10, 20, 30, 40)), area(1930, 20, 30, 40));
        view.place = area(100, 0, 960, 540);
        assert_eq!(view.placed(&area(10, 20, 30, 40)), area(104, 9, 17, 22));
    }

    #[test]
    fn only_changed_rows_are_read() {
        let film = area(100, 50, 640, 480);
        let rows = |damage: &[Rectangle<_, _>]| Weave::Video.rows(damage, film);
        assert_eq!(rows(&[area(0, 0, 90, 40)]), None);
        assert_eq!(
            rows(&[film]),
            Some(vec![area(0, 0, 160, 480), area(0, 480, 160, 240)])
        );
        assert_eq!(
            rows(&[area(200, 61, 10, 2), area(300, 70, 10, 5)]),
            Some(vec![area(0, 10, 160, 16), area(0, 485, 160, 8)])
        );
        let rows = |damage: &[Rectangle<_, _>]| Weave::Colors.rows(damage, film);
        assert_eq!(rows(&[film]), Some(vec![area(0, 0, 640, 480)]));
        assert_eq!(
            rows(&[area(200, 61, 10, 2)]),
            Some(vec![area(0, 11, 640, 2)])
        );
        assert_eq!(rows(&[area(0, 0, 90, 40)]), None);
    }

    #[test]
    fn a_window_that_changes_its_size_still_fits() {
        let room = Size::from((800, 600));
        let fit = |across, down| fitting(Size::from((across, down)), room);
        assert_eq!(fit(800, 600), (1.0, (0, 0).into()));
        assert_eq!(fit(1600, 600), (0.5, (0, 150).into()));
        assert_eq!(fit(400, 600), (1.0, (200, 0).into()));
        assert!(fit(0, 0).0.is_finite());
    }
}
