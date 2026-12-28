use std::{error::Error, num::NonZeroU32, sync::Arc};

use crate::{
    app::{App, Button, Hand, Held, Key, Mods, Phase, Point, Screen, Stroke, Turn, Waker},
    canvas::is_empty,
    clipboard::Clipboard,
    config::{TWICE_REACH, TWICE_WITHIN},
    finder,
    frames::Frames,
    places::Area,
    remote::{News, Remote},
    settings,
    sheet::{Lines, Mark, Sheet, Target, difference},
    spring::{FrameClock, Spring},
    style,
    text::Text,
    theme::{self, Theme},
    wayland_handlers,
};
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData, Region},
    output::OutputState,
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, Mode as Trigger, PostAction, generic::Generic,
            ping::make_ping,
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_keyboard, wl_pointer, wl_seat, wl_surface},
        },
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as CursorShape,
    },
    registry::RegistryState,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{
            AxisScroll, BTN_BACK, BTN_EXTRA, BTN_FORWARD, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT,
            BTN_SIDE, PointerEvent, PointerEventKind, PointerHandler,
            cursor_shape::CursorShapeManager,
        },
    },
    shell::{
        WaylandSurface,
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::Shm,
};

pub struct Shape {
    pub title: &'static str,
    pub id: &'static str,
    pub alone: bool,
    pub size: (u32, u32),
    pub least: (u32, u32),
    pub page: Option<&'static str>,
}

pub struct AppWindow {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    compositor: CompositorState,
    cursor: Option<CursorShapeManager>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pub clipboard: Clipboard,
    pub events: LoopHandle<'static, AppWindow>,
    pub queue: QueueHandle<AppWindow>,
    window: Window,
    size: (u32, u32),
    frames: Option<Frames>,
    shown: Vec<Mark>,
    text: Text,
    lines: Lines,
    pub app: Box<dyn App>,
    themes: (Theme, Theme),
    dye: Spring,
    clock: FrameClock,
    modifiers: Modifiers,
    pressed: Option<(u32, Point)>,
    entered: u32,
    hand: Hand,
    ready: bool,
    pub dirty: bool,
    moved_screens: bool,
    frame_pending: bool,
    exit: bool,
}

fn already_open(connection: &Connection, shape: &Shape) -> Result<bool, Box<dyn Error>> {
    let Ok(mut remote) = Remote::connect() else {
        return Ok(false);
    };
    let Some(window) = finder::find(connection, shape.id)? else {
        return Ok(false);
    };
    remote.ask(&format!("focus {window}"))?;
    if let Some(page) = shape.page {
        remote.ask(&format!("turn {page}"))?;
    }
    Ok(true)
}

pub fn run<A: App + 'static>(
    shape: &Shape,
    open: impl FnOnce(Waker) -> A,
) -> Result<(), Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    if shape.alone && already_open(&connection, shape)? {
        return Ok(());
    }
    let theme = theme::load();
    theme::set(theme);
    settings::follow_clock();
    let style = style::wear();
    let (globals, events) = registry_queue_init(&connection)?;
    let queue: QueueHandle<AppWindow> = events.handle();
    let mut event_loop: EventLoop<AppWindow> = EventLoop::try_new()?;
    WaylandSource::new(connection.clone(), events).insert(event_loop.handle())?;

    let compositor = CompositorState::bind(&globals, &queue)?;
    let shell = XdgShell::bind(&globals, &queue)?;
    let surface = compositor.create_surface(&queue);
    let window = shell.create_window(surface, WindowDecorations::RequestServer, &queue);
    window.set_title(shape.title);
    window.set_app_id(shape.id);
    window.set_min_size(Some(shape.least));
    window.commit();

    let (wake, wakes) = make_ping()?;
    event_loop
        .handle()
        .insert_source(wakes, |(), (), window| {
            window.app.woken();
            window.dirty = true;
        })
        .map_err(|error| error.to_string())?;
    let mut dye = Spring::default();
    dye.jump(1.0);

    let mut window = AppWindow {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &queue),
        outputs: OutputState::new(&globals, &queue),
        shm: Shm::bind(&globals, &queue)?,
        compositor,
        cursor: CursorShapeManager::bind(&globals, &queue).ok(),
        pointer: None,
        keyboard: None,
        clipboard: Clipboard::new(&globals, &queue),
        events: event_loop.handle(),
        queue,
        window,
        size: shape.size,
        frames: None,
        shown: Vec::new(),
        text: Text::open(style.font.as_ref()).ok_or("no usable font found")?,
        lines: Lines::default(),
        app: Box::new(open(Arc::new(move || wake.ping()))),
        themes: (theme, theme),
        dye,
        clock: FrameClock::default(),
        modifiers: Modifiers::default(),
        pressed: None,
        entered: 0,
        hand: Hand::Arrow,
        ready: false,
        dirty: false,
        moved_screens: false,
        frame_pending: false,
        exit: false,
    };
    window.follow_the_shell()?;
    while !window.exit {
        event_loop.dispatch(None, &mut window)?;
        window.refresh();
    }
    let AppWindow {
        app,
        window,
        clipboard,
        ..
    } = window;
    drop((window, clipboard));
    connection.flush()?;
    drop(app);
    Ok(())
}

impl AppWindow {
    fn follow_the_shell(&mut self) -> Result<(), Box<dyn Error>> {
        let Ok(remote) = Remote::connect() else {
            return Ok(());
        };
        self.events.insert_source(
            Generic::new(remote.watch()?, Interest::READ, Trigger::Level),
            |_, remote, window: &mut AppWindow| {
                for news in unsafe { remote.get_mut() }.news()? {
                    match news {
                        News::Theme => window.change_theme(),
                        News::Style => window.change_style(),
                        News::Settings => {
                            settings::follow_clock();
                            window.app.settings_changed();
                        }
                        News::Shortcuts | News::Learned(_) | News::Turn(_) => {
                            window.app.told(&news);
                        }
                        _ => continue,
                    }
                    window.dirty = true;
                }
                Ok(PostAction::Continue)
            },
        )?;
        Ok(())
    }

    fn change_theme(&mut self) {
        let (from, to) = self.themes;
        self.themes = (theme::blend(from, to, self.dye.value), theme::load());
        self.dye.nudge(-self.dye.value);
        self.dye.set_target(1.0);
        self.app.theme_changed();
    }

    fn change_style(&mut self) {
        let style = style::wear();
        if let Some(text) = Text::open(style.font.as_ref())
            && text.family() != self.text.family()
        {
            self.text = text;
            self.lines = Lines::default();
        }
        self.app.style_changed();
    }

    fn outputs_changed(&mut self) {
        self.moved_screens = true;
    }

    fn screens(&self) -> Vec<Screen> {
        self.outputs
            .outputs()
            .filter_map(|output| self.outputs.info(&output))
            .filter_map(|info| {
                let mode = info.modes.iter().find(|mode| mode.current);
                let size = info.logical_size.or(mode.map(|mode| mode.dimensions))?;
                Some(Screen {
                    name: info.name?,
                    area: Area::new(info.logical_position.unwrap_or(info.location), size),
                })
            })
            .collect()
    }

    fn refresh(&mut self) {
        if std::mem::take(&mut self.moved_screens) {
            self.app.screens_changed(&self.screens());
            self.dirty = true;
        }
        while let Some(errand) = self.app.errand() {
            self.run_errand(errand);
        }
        if let Some(title) = self.app.title() {
            self.window.set_title(title);
        }
        self.show_hand(false);
        if self.app.closed() {
            self.exit = true;
        } else if self.dirty && self.ready && !self.frame_pending {
            self.draw();
        }
    }

    fn show_hand(&mut self, again: bool) {
        let hand = self.app.hand();
        if hand == self.hand && !again {
            return;
        }
        self.hand = hand;
        if let Some((cursor, pointer)) = self.cursor.as_ref().zip(self.pointer.as_ref()) {
            let shape = match hand {
                Hand::Arrow => CursorShape::Default,
                Hand::Text => CursorShape::Text,
                Hand::Link => CursorShape::Pointer,
                Hand::Move => CursorShape::Move,
                Hand::Across => CursorShape::EwResize,
                Hand::Down => CursorShape::NsResize,
                Hand::Rising => CursorShape::NeswResize,
                Hand::Falling => CursorShape::NwseResize,
            };
            let device = cursor.get_shape_device(pointer, &self.queue);
            device.set_shape(self.entered, shape);
            device.destroy();
        }
    }

    fn mods(&self) -> Mods {
        let held = &self.modifiers;
        Mods {
            shift: held.shift,
            alt: held.alt,
            control: held.ctrl,
            logo: held.logo,
            caps: held.caps_lock,
            num: held.num_lock,
        }
    }

    fn on_stroke(&mut self, event: &KeyEvent, phase: Phase) -> bool {
        let taken = self.app.stroke(&Stroke {
            sign: event.keysym,
            code: event.raw_code,
            words: event.utf8.as_deref().unwrap_or_default(),
            mods: self.mods(),
            phase,
        });
        self.dirty |= taken;
        taken
    }

    fn fit_frames(&mut self) {
        let fits = |frames: &Frames| frames.size() == self.size;
        if self.frames.as_ref().is_some_and(fits) {
            return;
        }
        let (width, height) = self.size;
        self.shown.clear();
        match Frames::new(&self.shm, width, height) {
            Ok(frames) => self.frames = Some(frames),
            Err(error) => {
                eprintln!("failed to allocate frames: {error}");
                self.exit = true;
            }
        }
        if let Ok(region) = Region::new(&self.compositor) {
            region.add(0, 0, width as i32, height as i32);
            let surface = self.window.wl_surface();
            surface.set_opaque_region(Some(region.wl_region()));
        }
    }

    fn draw(&mut self) {
        self.dirty = false;
        self.fit_frames();
        let (from, to) = self.themes;
        theme::set(theme::blend(from, to, self.dye.value));
        self.app.arrange(&mut self.text);
        let mut marks = Vec::with_capacity(self.shown.len());
        let target = Target::Marks(&mut marks);
        self.app.draw(&mut Sheet::new(
            target,
            &mut self.text,
            &mut self.lines,
            self.size,
        ));
        marks.sort_unstable();
        let changed = difference(&self.shown, &marks);
        let surface = self.window.wl_surface();
        let Some(frames) = &mut self.frames else {
            return;
        };
        let painted = is_empty(changed)
            || frames.repaint(surface, changed, |canvas| {
                self.app.draw(&mut Sheet::new(
                    Target::Canvas(canvas),
                    &mut self.text,
                    &mut self.lines,
                    self.size,
                ));
            });
        self.lines.tidy();
        if painted {
            self.shown = marks;
        }
        if painted && self.app.settled() && self.dye.settled() {
            self.clock.reset();
        } else {
            surface.frame(&self.queue, FrameCallbackData(surface.clone()));
            self.frame_pending = true;
        }
        self.window.commit();
    }

    fn on_frame(&mut self, _: &wl_surface::WlSurface, time: u32) {
        self.frame_pending = false;
        let elapsed = self.clock.elapsed(time);
        self.dye.step(elapsed);
        self.app.step(elapsed);
        self.dirty = true;
    }

    fn on_key(&mut self, event: &KeyEvent, held: bool) {
        let phase = if held { Phase::Again } else { Phase::Down };
        if self.on_stroke(event, phase) {
            return;
        }
        let Modifiers {
            ctrl,
            alt,
            logo,
            shift,
            ..
        } = self.modifiers;
        let typed = || event.utf8.as_deref()?.chars().next();
        let key = match event.keysym {
            _ if logo || ctrl && alt => return,
            Keysym::Left if alt => Key::Back,
            Keysym::Right if alt => Key::Forward,
            Keysym::Up if alt => Key::Above,
            sign if ctrl => match sign.key_char() {
                Some(letter) if !letter.is_control() => Key::Control(if shift {
                    letter.to_ascii_uppercase()
                } else {
                    letter.to_ascii_lowercase()
                }),
                _ => return,
            },
            _ if alt => return,
            Keysym::Tab => Key::Next,
            Keysym::ISO_Left_Tab => Key::Previous,
            Keysym::Up => Key::Up,
            Keysym::Down => Key::Down,
            Keysym::Left => Key::Left,
            Keysym::Right => Key::Right,
            Keysym::Home => Key::First,
            Keysym::End => Key::Last,
            Keysym::Page_Up => Key::PageUp,
            Keysym::Page_Down => Key::PageDown,
            Keysym::Return | Keysym::KP_Enter => Key::Press,
            Keysym::space => Key::Space,
            Keysym::Escape => Key::Close,
            Keysym::BackSpace => Key::Erase,
            Keysym::Delete | Keysym::KP_Delete => Key::Delete,
            Keysym::F2 => Key::Rename,
            Keysym::Menu => Key::Menu,
            _ => match typed() {
                Some(letter) if !letter.is_control() => Key::Letter(letter),
                _ => return,
            },
        };
        if !(held && matches!(key, Key::Control(_) | Key::Delete | Key::Rename | Key::Menu)) {
            self.app.key(key);
            self.dirty = true;
        }
    }

    fn on_press(&mut self, button: u32, time: u32, at: Point) {
        match button {
            BTN_LEFT => {
                self.app.press(at);
                let twice = self.pressed.take().is_some_and(|(before, place)| {
                    let near = (at.0 - place.0).hypot(at.1 - place.1) <= TWICE_REACH;
                    near && time.wrapping_sub(before) <= TWICE_WITHIN
                });
                if twice {
                    self.app.press_twice(at);
                } else {
                    self.pressed = Some((time, at));
                }
            }
            BTN_RIGHT => self.app.press_other(at),
            BTN_SIDE | BTN_BACK => self.app.key(Key::Back),
            BTN_EXTRA | BTN_FORWARD => self.app.key(Key::Forward),
            _ => {}
        }
    }

    fn on_scroll(&mut self, scroll: &AxisScroll, time: u32) {
        let steps = if scroll.value120 != 0 {
            scroll.value120 as f32 / 120.0
        } else {
            scroll.discrete as f32
        };
        if steps != 0.0 {
            self.app.scroll(Turn::Wheel(steps));
        } else if scroll.absolute != 0.0 {
            let by = scroll.absolute as f32;
            self.app.scroll(Turn::Drag { by, time });
        }
        if scroll.stop {
            self.app.scroll(Turn::Release { time });
        }
    }
}

fn known_button(button: u32) -> Option<Button> {
    match button {
        BTN_LEFT => Some(Button::Left),
        BTN_MIDDLE => Some(Button::Middle),
        BTN_RIGHT => Some(Button::Right),
        _ => None,
    }
}

impl WindowHandler for AppWindow {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = self.app.may_close();
        self.dirty = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let (width, height) = configure.new_size;
        let size = (
            width.map_or(self.size.0, NonZeroU32::get),
            height.map_or(self.size.1, NonZeroU32::get),
        );
        if self.size != size || !self.ready {
            self.size = size;
            self.app.resize((size.0 as f32, size.1 as f32));
        }
        self.app.activate(configure.is_activated());
        self.ready = true;
        self.dirty = true;
    }
}

impl PointerHandler for AppWindow {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let point = (event.position.0 as f32, event.position.1 as f32);
            match &event.kind {
                PointerEventKind::Enter { serial } => {
                    self.entered = *serial;
                    self.app.point(Some(point));
                    self.show_hand(true);
                }
                PointerEventKind::Motion { .. } => self.app.point(Some(point)),
                PointerEventKind::Leave { .. } => self.app.point(None),
                PointerEventKind::Press {
                    button,
                    time,
                    serial,
                } => {
                    self.clipboard.serial = *serial;
                    let known = known_button(*button);
                    let mods = self.mods();
                    if !known.is_some_and(|known| self.app.button(known, true, point, mods)) {
                        self.on_press(*button, *time, point);
                    }
                }
                PointerEventKind::Release { button, .. } => {
                    let known = known_button(*button);
                    let mods = self.mods();
                    let taken =
                        known.is_some_and(|known| self.app.button(known, false, point, mods));
                    if !taken && *button == BTN_LEFT {
                        self.app.release();
                    }
                }
                PointerEventKind::Axis { vertical, time, .. } => self.on_scroll(vertical, *time),
            }
            self.dirty = true;
        }
    }
}

impl KeyboardHandler for AppWindow {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
        self.app.hold(Held::default());
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        serial: u32,
        event: KeyEvent,
    ) {
        self.clipboard.serial = serial;
        self.on_key(&event, false);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_key(&event, true);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.on_stroke(&event, Phase::Up);
        self.app.key_released();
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
        self.modifiers = modifiers;
        self.app.hold(Held {
            control: modifiers.ctrl,
            shift: modifiers.shift,
        });
    }
}

impl SeatHandler for AppWindow {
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
            self.clipboard.sit(queue, &seat);
            let repeat = Box::new(
                |window: &mut AppWindow, _: &wl_keyboard::WlKeyboard, event| {
                    window.on_key(&event, true);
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

wayland_handlers!(AppWindow, [OutputState, SeatState]);
