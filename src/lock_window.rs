use std::{
    error::Error,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use euphony_ui::{
    agent,
    app::Key,
    canvas::is_empty,
    clock::{EachMinute, LocalTime},
    config::{
        LOCK_ART, LOCK_ART_HAZE, LOCK_ART_LIGHT, LOCK_ART_REACH, LOCK_BLINK, LOCK_PULL_PIXELS,
        LOCK_REST, SWAY_REACH, SWAY_ZOOM,
    },
    frames::Frames,
    front::{Front, Order, Spot, View},
    glass::{self, Panes},
    greeter::{self, Greeter, Session},
    image::Image,
    material::{self, Place},
    music::{self, Track, Wish},
    pam::{Pam, Verdict},
    power::Power,
    profile::Profile,
    remote::{News, Remote},
    settings,
    sheet::{Lines, Mark, Sheet, Target, difference},
    soft,
    spring::FrameClock,
    style,
    text::{Text, capitalized},
    theme::{self, Theme},
    vitals,
    wallpaper::{self, QUICK, Wallpaper},
    wayland_handlers,
};
use smithay_client_toolkit::{
    background_effect::{BackgroundEffectHandler, BackgroundEffectState},
    compositor::{CompositorState, FrameCallbackData},
    output::OutputState,
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, Mode as Trigger, PostAction, RegistrationToken,
            channel,
            generic::Generic,
            timer::{TimeoutAction, Timer},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, QueueHandle,
            globals::registry_queue_init,
            protocol::{
                wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_subsurface::WlSubsurface,
                wl_surface,
            },
        },
        protocols::wp::{
            alpha_modifier::v1::client::{
                wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1,
                wp_alpha_modifier_v1::WpAlphaModifierV1,
            },
            viewporter::client::wp_viewport::WpViewport,
        },
    },
    registry::RegistryState,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{AxisScroll, BTN_LEFT, PointerEvent, PointerEventKind, PointerHandler},
    },
    session_lock::{
        SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface,
        SessionLockSurfaceConfigure,
    },
    shm::{
        Shm,
        slot::{Buffer, SlotPool},
    },
};

use crate::backdrop::{Backdrop, Content, Pane, Silent, Stage};

const CLEAR: [u8; 4] = [0; 4];
const SECOND: Duration = Duration::from_secs(1);

type Attempt = (agent::Secret, usize);
type Art = (Option<std::path::PathBuf>, Option<Image>);

struct Haze {
    subsurface: WlSubsurface,
    surface: wl_surface::WlSurface,
    viewport: WpViewport,
    modifier: WpAlphaModifierSurfaceV1,
    pool: SlotPool,
    buffer: Option<Buffer>,
    alpha: u32,
    share: f32,
    part: Option<[f64; 4]>,
}

struct Screen {
    output: wl_output::WlOutput,
    lock: SessionLockSurface,
    backdrop: Backdrop,
    panes: Panes,
    content: Content,
    haze: Option<Haze>,
    album: Option<Haze>,
    shade: Pane,
    view: Option<View>,
    size: (u32, u32),
    here: bool,
    frames: Option<Frames>,
    shown: Vec<Mark>,
    pending: bool,
}

struct Locker {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    compositor: CompositorState,
    stage: Stage,
    effects: BackgroundEffectState,
    modifiers: Option<WpAlphaModifierV1>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    events: LoopHandle<'static, Locker>,
    queue: QueueHandle<Locker>,
    lock: SessionLock,
    screens: Vec<Screen>,
    front: Front,
    text: Text,
    lines: Lines,
    clock: FrameClock,
    music: mpsc::Sender<Wish>,
    art: channel::Sender<Art>,
    wanted_art: Option<std::path::PathBuf>,
    albums: [Option<Image>; 2],
    attempts: mpsc::Sender<Attempt>,
    resting: Option<RegistrationToken>,
    blinking: Option<RegistrationToken>,
    sways: bool,
    ticking: bool,
    dirty: bool,
    exit: bool,
    broken: Option<String>,
}

impl Haze {
    fn new(
        shm: &Shm,
        modifiers: &WpAlphaModifierV1,
        stage: &Stage,
        queue: &QueueHandle<Locker>,
        (surface, content): (&wl_surface::WlSurface, &Content),
    ) -> Option<Self> {
        let pool = SlotPool::new(4096, shm).ok()?;
        let (subsurface, sheet, viewport) = stage.sheet(queue, surface, content);
        let modifier = modifiers.get_surface(&sheet, queue, Silent);
        modifier.set_multiplier(0);
        Some(Self {
            subsurface,
            surface: sheet,
            viewport,
            modifier,
            pool,
            buffer: None,
            alpha: 0,
            share: -1.0,
            part: None,
        })
    }

    fn hang(&mut self, image: &Image, (width, height): (u32, u32)) {
        let size = (image.width as i32, image.height as i32);
        let made = self
            .pool
            .create_buffer(size.0, size.1, size.0 * 4, wl_shm::Format::Xrgb8888);
        let Ok((buffer, canvas)) = made else {
            return;
        };
        canvas.copy_from_slice(image.pixels.as_flattened());
        if buffer.attach_to(&self.surface).is_ok() {
            self.surface.damage_buffer(0, 0, size.0, size.1);
            self.viewport.set_destination(width as i32, height as i32);
            self.buffer = Some(buffer);
        }
        self.surface.commit();
    }

    fn lean(&mut self, (x, y): (f32, f32), size: (u32, u32), picture: (usize, usize)) {
        let (across, down) = (picture.0 as f64, picture.1 as f64);
        let zoom = f64::from(SWAY_ZOOM);
        let seen = (across / zoom, down / zoom);
        let by = |share: f32, reach: f32, length: f64, whole: u32| {
            f64::from(share * reach) * length / (f64::from(whole.max(1)) * zoom)
        };
        let part = [
            (across - seen.0) / 2.0 + by(x, SWAY_REACH.0, across, size.0),
            (down - seen.1) / 2.0 + by(y, SWAY_REACH.1, down, size.1),
            seen.0,
            seen.1,
        ];
        if self.buffer.is_some() && self.part != Some(part) {
            self.part = Some(part);
            let [x, y, width, height] = part;
            self.viewport.set_source(x, y, width, height);
            self.surface.commit();
        }
    }

    fn show(&mut self, share: f32) {
        let alpha = (f64::from(share.clamp(0.0, 1.0)) * f64::from(u32::MAX)) as u32;
        if alpha != self.alpha {
            self.alpha = alpha;
            self.modifier.set_multiplier(alpha);
            self.surface.commit();
        }
    }
}

impl Drop for Haze {
    fn drop(&mut self) {
        self.modifier.destroy();
        self.viewport.destroy();
        self.subsurface.destroy();
        self.surface.destroy();
    }
}

enum Checker {
    Real(Pam),
    Greeter(Greeter, Vec<Session>),
    #[cfg(debug_assertions)]
    Pretended(String),
}

impl Checker {
    fn open() -> Result<Self, String> {
        #[cfg(debug_assertions)]
        if let Ok(words) = std::env::var("EUPHONY_TEST_PASSWORD") {
            return Ok(Self::Pretended(words));
        }
        Pam::open().map(Self::Real)
    }

    fn check(&self, user: &str, (secret, session): &Attempt) -> Verdict {
        match self {
            Self::Real(pam) => pam.check(user, secret),
            Self::Greeter(greeter, sessions) => match sessions.get(*session) {
                Some(session) => greeter.check(user, secret, session),
                None => Verdict::Broken("there is no session to start".into()),
            },
            #[cfg(debug_assertions)]
            Self::Pretended(words) => {
                thread::sleep(Duration::from_millis(400));
                if secret.words() == words {
                    Verdict::Right
                } else {
                    Verdict::Wrong(None)
                }
            }
        }
    }
}

pub fn lock() -> Result<(), Box<dyn Error>> {
    let (user, account) = agent::ourselves().ok_or("this user has no name")?;
    run(Checker::open()?, user, account)
}

pub fn login() -> Result<(), Box<dyn Error>> {
    let sessions = greeter::sessions();
    if sessions.is_empty() {
        return Err("there is no session to start".into());
    }
    let account = greeter::account().ok_or("nobody is meant to log in here")?;
    let name = capitalized(&account);
    run(Checker::Greeter(Greeter::open()?, sessions), account, name)
}

fn run(checker: Checker, user: String, account: String) -> Result<(), Box<dyn Error>> {
    settings::follow_clock();
    let style = style::wear();
    let profile = Profile::ours();
    let name = profile.as_ref().and_then(Profile::name).unwrap_or(account);
    let porch = match &checker {
        Checker::Greeter(_, sessions) => {
            let names = sessions.iter().map(|session| session.name.clone());
            Some((names.collect(), greeter::last_session(sessions)))
        }
        _ => None,
    };

    let connection = Connection::connect_to_env()?;
    let (globals, events) = registry_queue_init(&connection)?;
    let queue: QueueHandle<Locker> = events.handle();
    let effects = glass::look_for(&globals, &queue, Place::Lock);
    let horizon = theme::load_for(material::here().map(|_| Place::Horizon));
    theme::set(Theme {
        panel: horizon.panel,
        ..theme::load()
    });
    let mut event_loop: EventLoop<Locker> = EventLoop::try_new()?;
    let handle = event_loop.handle();
    WaylandSource::new(connection.clone(), events).insert(handle.clone())?;
    let compositor = CompositorState::bind(&globals, &queue)?;
    let stage = Stage::bind(&globals, &queue, compositor.wl_compositor())?;

    let (tell, verdicts) = channel::channel();
    let (attempts, inbox) = mpsc::channel::<Attempt>();
    thread::spawn(move || {
        for attempt in inbox {
            if tell.send(checker.check(&user, &attempt)).is_err() {
                return;
            }
        }
    });
    handle.insert_source(verdicts, |event, (), locker| {
        if let channel::Event::Msg(verdict) = event {
            locker.learn(verdict);
        }
    })?;
    let (tell, tracks) = channel::channel();
    let music = if porch.is_none() {
        music::serve(move |track| {
            let _ = tell.send(track);
        })
    } else {
        mpsc::channel().0
    };
    handle.insert_source(tracks, |event, (), locker| {
        if let channel::Event::Msg(track) = event {
            locker.play(track);
        }
    })?;
    let (art, arts) = channel::channel();
    handle.insert_source(arts, |event, (), locker| {
        if let channel::Event::Msg(found) = event {
            locker.frame_art(found);
        }
    })?;
    handle.insert_source(
        Generic::new(EachMinute::begin()?, Interest::READ, Trigger::Level),
        |_, minutes, locker| {
            minutes.passed()?;
            locker.look_at_the_clock();
            Ok(PostAction::Continue)
        },
    )?;

    let time = LocalTime::now().ok_or("the time is unknown")?;
    let mut front = Front::new(name, time);
    front.follow_horizon(horizon.glass);
    front.set_face(profile.as_ref().and_then(Profile::face));
    front.set_charge(vitals::charge());
    if let Some((sessions, chosen)) = porch {
        front.stand_guard(sessions, chosen);
    }
    let lock = SessionLockState::new(&globals, &queue).lock(&queue)?;
    let mut locker = Locker {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &queue),
        outputs: OutputState::new(&globals, &queue),
        shm: Shm::bind(&globals, &queue)?,
        compositor,
        stage,
        effects,
        modifiers: globals.bind(&queue, 1..=1, Silent).ok(),
        pointer: None,
        keyboard: None,
        events: handle,
        queue,
        lock,
        screens: Vec::new(),
        front,
        text: Text::open(style.font.as_ref()).ok_or("no usable font found")?,
        lines: Lines::default(),
        clock: FrameClock::default(),
        music,
        art,
        wanted_art: None,
        albums: [None, None],
        attempts,
        resting: None,
        blinking: None,
        sways: style.sway[1],
        ticking: false,
        dirty: true,
        exit: false,
        broken: None,
    };
    locker.follow_the_shell()?;
    while !locker.exit {
        event_loop.dispatch(None, &mut locker)?;
        locker.refresh();
    }
    if let Some(broken) = locker.broken.take() {
        return Err(broken.into());
    }
    locker.lock.unlock();
    connection.roundtrip()?;
    Ok(())
}

impl Locker {
    fn follow_the_shell(&mut self) -> Result<(), Box<dyn Error>> {
        let Ok(remote) = Remote::connect() else {
            return Ok(());
        };
        self.events.insert_source(
            Generic::new(remote.watch()?, Interest::READ, Trigger::Level),
            |_, remote, locker: &mut Self| {
                for news in unsafe { remote.get_mut() }.news()? {
                    match news {
                        News::Noted(app) => locker.front.note(app),
                        News::Power => locker.front.set_charge(vitals::charge()),
                        News::Settings => settings::follow_clock(),
                        _ => continue,
                    }
                    locker.dirty = true;
                }
                Ok(PostAction::Continue)
            },
        )?;
        Ok(())
    }

    fn outputs_changed(&mut self) {
        let outputs: Vec<_> = self.outputs.outputs().collect();
        self.screens
            .retain(|screen| outputs.contains(&screen.output));
        for output in outputs {
            if self.screens.iter().all(|screen| screen.output != output) {
                let screen = self.cover(output);
                self.screens.push(screen);
            }
        }
    }

    fn cover(&self, output: wl_output::WlOutput) -> Screen {
        let queue = &self.queue;
        let surface = self.compositor.create_surface(queue);
        let lock = self.lock.create_lock_surface(surface, &output, queue);
        let surface = lock.wl_surface();
        let (backdrop, content) = self.stage.raise(queue, surface);
        let haze = || {
            let modifiers = self.modifiers.as_ref()?;
            Haze::new(
                &self.shm,
                modifiers,
                &self.stage,
                queue,
                (surface, &content),
            )
        };
        let (haze, album) = (haze(), haze());
        let shade = self.stage.pane(queue, surface, &content);
        Screen {
            output,
            backdrop,
            panes: Panes::new(&self.effects, &content.surface, queue),
            content,
            haze,
            album,
            shade,
            lock,
            view: None,
            size: (0, 0),
            here: false,
            frames: None,
            shown: Vec::new(),
            pending: false,
        }
    }

    fn learn(&mut self, verdict: Verdict) {
        if let Verdict::Broken(reason) = &verdict {
            self.broken = Some(reason.clone());
            self.exit = true;
            return;
        }
        self.front.answer(verdict);
        self.wait_for_rest();
        self.count_down();
        self.dirty = true;
    }

    fn count_down(&self) {
        let Some(next) = self.front.next_count() else {
            return;
        };
        let timer = Timer::from_duration(next);
        let counting = self.events.insert_source(timer, |_, (), locker| {
            locker.front.count_down(Instant::now());
            locker.dirty = true;
            let next = locker.front.next_count();
            next.map_or(TimeoutAction::Drop, TimeoutAction::ToDuration)
        });
        if let Err(error) = counting {
            log!("the seconds are not counted: {error}");
        }
    }

    fn play(&mut self, track: Option<Track>) {
        let art = track.as_ref().and_then(|track| track.song.art.clone());
        if track.is_some() && art != self.wanted_art {
            self.wanted_art.clone_from(&art);
            let tell = self.art.clone();
            thread::spawn(move || {
                let image = art.as_deref().and_then(large_art);
                let _ = tell.send((art, image));
            });
        }
        self.front.set_track(track);
        self.count_seconds();
        self.dirty = true;
    }

    fn frame_art(&mut self, (path, image): Art) {
        if path != self.wanted_art {
            return;
        }
        if let Some(image) = &image {
            let side = LOCK_ART as usize;
            let size = (LOCK_ART_HAZE, LOCK_ART_HAZE * 9 / 16);
            let mut album = soft::cover(&image.pixels, (side, side), size);
            if let Some(album) = &mut album {
                soft::blur(album, LOCK_ART_REACH);
                soft::dim(album, LOCK_ART_LIGHT);
            }
            if album.is_some() {
                self.albums[1] = std::mem::replace(&mut self.albums[0], album);
            }
        }
        self.front.set_cover(image);
        self.dirty = true;
    }

    fn count_seconds(&mut self) {
        if self.ticking || !self.front.is_playing() {
            return;
        }
        let ticking = self
            .events
            .insert_source(Timer::from_duration(SECOND), |_, (), locker| {
                locker.dirty = true;
                if locker.front.is_playing() {
                    TimeoutAction::ToDuration(SECOND)
                } else {
                    locker.ticking = false;
                    TimeoutAction::Drop
                }
            });
        self.ticking = ticking.is_ok();
    }

    fn look_at_the_clock(&mut self) {
        if let Some(time) = LocalTime::now() {
            self.front.set_time(time);
        }
        self.front.set_charge(vitals::charge());
        self.dirty = true;
    }

    fn wait_for_rest(&mut self) {
        let waiting = [self.resting.take(), self.blinking.take()];
        for timer in waiting.into_iter().flatten() {
            self.events.remove(timer);
        }
        if !self.front.is_awake() || self.front.is_checking() {
            return;
        }
        let timer = Timer::from_duration(LOCK_BLINK);
        let blinking = self.events.insert_source(timer, |_, (), locker| {
            locker.front.blink();
            locker.dirty = true;
            TimeoutAction::ToDuration(LOCK_BLINK)
        });
        self.blinking = blinking.ok();
        let timer = Timer::from_duration(LOCK_REST);
        let resting = self.events.insert_source(timer, |_, (), locker| {
            locker.resting = None;
            locker.front.rest();
            locker.wait_for_rest();
            locker.dirty = true;
            TimeoutAction::Drop
        });
        self.resting = resting.ok();
    }

    fn refresh(&mut self) {
        if self.front.is_gone() && self.lock.is_locked() {
            self.exit = true;
        }
        if self.exit || !std::mem::take(&mut self.dirty) {
            return;
        }
        let time = *self.front.time();
        for screen in &mut self.screens {
            if let Some(view) = &mut screen.view {
                view.tell(&time, &mut self.text);
            }
        }
        for index in 0..self.screens.len() {
            self.draw(index);
        }
        self.lines.tidy();
        let still = self.screens.iter().all(|screen| !screen.pending);
        if still {
            self.clock.reset();
        }
    }

    fn draw(&mut self, index: usize) {
        let screen = &mut self.screens[index];
        let (Some(view), Some(frames)) = (&screen.view, &mut screen.frames) else {
            return;
        };
        if screen.pending {
            return;
        }
        if let Some(haze) = &mut screen.haze {
            if self.sways
                && let Some(image) = &view.haze
            {
                haze.lean(view.sway(), screen.size, (image.width, image.height));
            }
            haze.show(self.front.haze() * f32::from(haze.buffer.is_some()));
        }
        if let Some(album) = &mut screen.album {
            let share = self.front.covered();
            if let Some(now) = self.albums[0].as_ref().filter(|_| album.share != share) {
                album.share = share;
                match &self.albums[1] {
                    Some(before) if share < 1.0 => {
                        album.hang(&soft::blend(before, now, share), screen.size);
                    }
                    _ => album.hang(now, screen.size),
                }
            }
            album.show(self.front.album() * f32::from(album.buffer.is_some()));
        }
        let (width, height) = screen.size;
        screen
            .shade
            .show(&self.queue, [0, 0, width, height], self.front.shade());
        let mut marks = Vec::with_capacity(screen.shown.len());
        let target = Target::Marks(&mut marks);
        let mut sheet = Sheet::new(target, &mut self.text, &mut self.lines, screen.size);
        self.front.draw(&mut sheet, view);
        let panes = std::mem::take(&mut sheet.panes);
        screen.panes.show(&self.compositor, panes);
        marks.sort_unstable();
        let changed = difference(&screen.shown, &marks);
        let surface = &screen.content.surface;
        let painted = is_empty(changed)
            || frames.repaint(surface, changed, |canvas| {
                canvas.wipe();
                self.front.draw(
                    &mut Sheet::new(
                        Target::Canvas(canvas),
                        &mut self.text,
                        &mut self.lines,
                        screen.size,
                    ),
                    view,
                );
            });
        if painted {
            screen.shown = marks;
        }
        let root = screen.lock.wl_surface();
        if !(painted && self.front.settled() && view.settled()) {
            root.frame(&self.queue, FrameCallbackData(root.clone()));
            screen.pending = true;
        }
        surface.commit();
        root.commit();
    }

    fn on_frame(&mut self, surface: &wl_surface::WlSurface, time: u32) {
        let elapsed = self.clock.elapsed(time);
        let awake = self.front.is_awake();
        self.front.step(elapsed);
        if awake != self.front.is_awake() {
            self.wait_for_rest();
        }
        for screen in &mut self.screens {
            if screen.lock.wl_surface() == surface {
                screen.pending = false;
            }
            if let Some(view) = &mut screen.view {
                view.step(elapsed);
            }
        }
        self.dirty = true;
    }

    fn on_key(&mut self, event: &KeyEvent) {
        self.front.point(None);
        let key = match event.keysym {
            Keysym::Return | Keysym::KP_Enter => Key::Press,
            Keysym::Escape => Key::Close,
            Keysym::BackSpace => Key::Erase,
            Keysym::space => Key::Space,
            Keysym::Tab => {
                self.front.choose_next_session();
                self.dirty = true;
                return;
            }
            Keysym::u | Keysym::U if event.utf8.as_deref() == Some("\u{15}") => Key::Control('u'),
            _ => {
                let letters = event.utf8.as_deref().unwrap_or_default().chars();
                for letter in letters.filter(|letter| !letter.is_control()) {
                    self.front.key(Key::Letter(letter));
                }
                Key::Next
            }
        };
        if let Some(secret) = self.front.key(key)
            && self.attempts.send((secret, self.front.session())).is_err()
        {
            self.broken = Some("nobody checks the password".into());
            self.exit = true;
        }
        self.wait_for_rest();
        self.dirty = true;
    }

    fn end_everything(&mut self, power: Power) {
        let (action, trouble) = match power {
            Power::Restart => ("Reboot", "The laptop could not restart"),
            _ => ("PowerOff", "The laptop could not shut down"),
        };
        if let Err(error) = vitals::ask_logind(action) {
            log!("{action} failed: {error}");
            self.front.complain(trouble);
        }
    }

    fn follow(&mut self, surface: &wl_surface::WlSurface, at: (f64, f64)) {
        let screen = self.screens.iter_mut().find(|screen| {
            screen.lock.wl_surface() == surface || screen.content.surface == *surface
        });
        if let Some(view) = screen.and_then(|screen| screen.view.as_mut()) {
            view.point((at.0 as f32, at.1 as f32));
            self.dirty = true;
        }
    }

    fn hold_line(&mut self, surface: &wl_surface::WlSurface, at: (f64, f64)) {
        let screen = self.screens.iter().find(|screen| {
            screen.lock.wl_surface() == surface || screen.content.surface == *surface
        });
        if let Some(view) = screen.and_then(|screen| screen.view.as_ref()) {
            self.front.hold_line(view, at.0 as f32);
            self.dirty = true;
        }
    }

    fn release_line(&mut self) {
        if let Some(wish) = self.front.release_line() {
            let _ = self.music.send(wish);
            self.dirty = true;
        }
    }

    fn on_scroll(&mut self, scroll: &AxisScroll) {
        let steps = if scroll.value120 != 0 {
            scroll.value120 as f32 / 120.0
        } else if scroll.discrete != 0 {
            scroll.discrete as f32
        } else {
            scroll.absolute as f32 / LOCK_PULL_PIXELS
        };
        if steps != 0.0 {
            self.front.pull(-steps.clamp(-1.0, 1.0));
            self.dirty = true;
        }
    }

    fn spot(&self, surface: &wl_surface::WlSurface, at: (f64, f64)) -> Option<Spot> {
        let screen = self.screens.iter().find(|screen| {
            screen.lock.wl_surface() == surface || screen.content.surface == *surface
        })?;
        let at = (at.0 as f32, at.1 as f32);
        Some(self.front.spot_at(screen.view.as_ref()?, at))
    }
}

fn hung() -> Option<Wallpaper> {
    let file = wallpaper::lock_place().filter(|file| file.exists())?;
    wallpaper::read(&file).ok()
}

fn large_art(path: &std::path::Path) -> Option<Image> {
    let pixels = wallpaper::cover(path, (LOCK_ART, LOCK_ART), QUICK).ok()?;
    let solid = |&[b, g, r, _]: &[u8; 4]| [b, g, r, 255];
    Some(Image {
        pixels: pixels.as_chunks::<4>().0.iter().map(solid).collect(),
        width: LOCK_ART as usize,
        height: LOCK_ART as usize,
    })
}

impl BackgroundEffectHandler for Locker {
    fn background_effect_state(&mut self) -> &mut BackgroundEffectState {
        &mut self.effects
    }

    fn update_capabilities(&mut self) {}
}

impl SessionLockHandler for Locker {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        self.dirty = true;
    }

    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        self.broken = Some("the window manager did not lock".into());
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: SessionLockSurface,
        configure: SessionLockSurfaceConfigure,
        _: u32,
    ) {
        let size = configure.new_size;
        let Some(screen) = self
            .screens
            .iter_mut()
            .find(|screen| screen.lock.wl_surface() == surface.wl_surface())
        else {
            return;
        };
        if size.0 == 0 || size.1 == 0 || size == screen.size {
            screen.lock.wl_surface().commit();
            return;
        }
        screen.size = size;
        screen.pending = false;
        screen.shown.clear();
        screen.backdrop.resize(size.0, size.1);
        screen.backdrop.show(&self.queue, CLEAR);
        let paper = hung();
        let mut view = View::new(size, paper.as_ref());
        view.here.jump(f32::from(screen.here));
        if let Some((sheet, haze)) = screen.haze.as_mut().zip(view.haze.as_ref()) {
            sheet.hang(haze, size);
        }
        if let Some(album) = &mut screen.album {
            album.share = -1.0;
        }
        screen.view = Some(view);
        match Frames::new(&self.shm, size.0, size.1) {
            Ok(frames) => screen.frames = Some(frames),
            Err(error) => {
                self.broken = Some(format!("failed to allocate frames: {error}"));
                self.exit = true;
            }
        }
        self.dirty = true;
    }
}

impl PointerHandler for Locker {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let spot = self.spot(&event.surface, event.position);
            match &event.kind {
                PointerEventKind::Motion { .. } => {
                    if self.front.holds_line() {
                        self.hold_line(&event.surface, event.position);
                    } else {
                        self.dirty |= self.front.point(spot);
                    }
                    if self.sways {
                        self.follow(&event.surface, event.position);
                    }
                }
                PointerEventKind::Axis { vertical, .. } => self.on_scroll(vertical),
                PointerEventKind::Leave { .. } => {
                    self.release_line();
                    self.dirty |= self.front.point(None);
                }
                PointerEventKind::Release { button, .. } if *button == BTN_LEFT => {
                    self.release_line();
                    self.dirty |= self.front.point(spot);
                }
                PointerEventKind::Press { button, .. } if *button == BTN_LEFT => {
                    if spot == Some(Spot::Line) {
                        self.hold_line(&event.surface, event.position);
                    }
                    if let Some(spot) = spot {
                        match self.front.press(spot) {
                            Some(Order::Music(wish)) => {
                                let _ = self.music.send(wish);
                            }
                            Some(Order::Power(power)) => self.end_everything(power),
                            None => {}
                        }
                        self.wait_for_rest();
                        self.dirty = true;
                    }
                }
                _ => {}
            }
        }
    }
}

impl KeyboardHandler for Locker {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        let first = self.screens.iter().all(|screen| screen.shown.is_empty());
        for screen in &mut self.screens {
            screen.here = screen.lock.wl_surface() == surface;
            if let Some(view) = &mut screen.view {
                let here = f32::from(screen.here);
                if first {
                    view.here.jump(here);
                }
                view.here.set_target(here);
            }
        }
        self.dirty = true;
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_key(&event);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_repeat(&event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.front.hold(modifiers.caps_lock);
        self.dirty = true;
    }
}

impl Locker {
    fn on_repeat(&mut self, event: &KeyEvent) {
        if event.keysym == Keysym::BackSpace {
            self.on_key(event);
        }
    }
}

impl SeatHandler for Locker {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        queue: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(queue, &seat).ok();
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            let repeat = Box::new(
                |locker: &mut Self, _: &wl_keyboard::WlKeyboard, event: KeyEvent| {
                    locker.on_repeat(&event);
                },
            );
            self.keyboard = self
                .seats
                .get_keyboard_with_repeat(queue, &seat, None, self.events.clone(), repeat)
                .ok();
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer
            && let Some(pointer) = self.pointer.take()
        {
            pointer.release();
        }
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

wayland_handlers!(Locker, [OutputState, SeatState]);
