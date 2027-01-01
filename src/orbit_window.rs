use std::{
    error::Error,
    sync::mpsc,
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use euphony_ui::{
    apps::{self, App},
    config::{
        VEIL_STRENGTH,CARET_TURN, DRIFT_FRAME, SCROLL_STEP},
    favorites, icons,
    orbit::{Action, Direction, OpenWindow, Orbit},
    remote::Remote,
    spring::FrameClock,
    style,
    text::Text,
    theme::{self, theme},
};
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData},
    foreign_toplevel_list::{ForeignToplevelList, ForeignToplevelListHandler},
    output::OutputState,
    reexports::{
        calloop::{
            EventLoop, LoopHandle, RegistrationToken, channel,
            timer::{TimeoutAction, Timer},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_keyboard, wl_pointer, wl_seat, wl_surface},
        },
        protocols::{
            ext::{
                foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
                image_capture_source::v1::client::ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
            },
            wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as CursorShape,
        },
    },
    registry::RegistryState,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{
            BTN_LEFT, BTN_RIGHT, PointerEvent, PointerEventKind, PointerHandler,
            cursor_shape::CursorShapeManager,
        },
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::Shm,
};

use crate::{
    backdrop::{Backdrop, Content, Silent, Stage},
    capture::{Capture, CaptureHandler, Picture},
};
use euphony_ui::{frames::Frames, wayland_handlers};

struct Window {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    toplevels: ForeignToplevelList,
    sources: Option<ExtForeignToplevelImageCaptureSourceManagerV1>,
    capture: Option<Capture>,
    cursor: Option<CursorShapeManager>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    layer: LayerSurface,
    backdrop: Backdrop,
    content: Content,
    frames: Option<Frames>,
    size: (u32, u32),
    events: LoopHandle<'static, Window>,
    icons: mpsc::Sender<App>,
    queue: QueueHandle<Window>,
    text: Text,
    orbit: Orbit,
    clock: FrameClock,
    skipped: f32,
    control: bool,
    command: bool,
    super_alone: bool,
    blinking: Option<RegistrationToken>,
    frame_pending: bool,
    exit: bool,
}

pub fn run() -> Result<(), Box<dyn Error>> {
    theme::set(theme::load());
    let style = style::wear();
    let connection = Connection::connect_to_env()?;
    let (globals, events) = registry_queue_init(&connection)?;
    let queue: QueueHandle<Window> = events.handle();
    let mut event_loop: EventLoop<Window> = EventLoop::try_new()?;
    WaylandSource::new(connection, events).insert(event_loop.handle())?;

    let compositor = CompositorState::bind(&globals, &queue)?;
    let layer_shell = LayerShell::bind(&globals, &queue)?;
    let surface = compositor.create_surface(&queue);
    let layer = layer_shell.create_layer_surface(
        &queue,
        surface,
        Layer::Overlay,
        Some("euphony-orbit"),
        None,
    );
    layer.set_anchor(Anchor::all());
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    let stage = Stage::bind(&globals, &queue, compositor.wl_compositor())?;
    let (backdrop, content) = stage.raise(&queue, layer.wl_surface());
    layer.commit();

    let mut window = Window {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &queue),
        outputs: OutputState::new(&globals, &queue),
        shm: Shm::bind(&globals, &queue)?,
        toplevels: ForeignToplevelList::new(&globals, &queue),
        sources: globals.bind(&queue, 1..=1, Silent).ok(),
        capture: Capture::new(&globals, &queue),
        cursor: CursorShapeManager::bind(&globals, &queue).ok(),
        pointer: None,
        keyboard: None,
        layer,
        backdrop,
        content,
        frames: None,
        size: (0, 0),
        events: event_loop.handle(),
        icons: load_icons(&event_loop.handle())?,
        queue,
        text: Text::open(style.font.as_ref()).ok_or("no usable font found")?,
        orbit: Orbit::new(apps::installed(), favorites::load(), seed()),
        clock: FrameClock::default(),
        skipped: 0.0,
        control: false,
        command: false,
        super_alone: false,
        blinking: None,
        frame_pending: false,
        exit: false,
    };
    while !window.exit {
        event_loop.dispatch(None, &mut window)?;
    }
    Ok(())
}

fn load_icons(events: &LoopHandle<'static, Window>) -> Result<mpsc::Sender<App>, Box<dyn Error>> {
    let (wanted, requests) = mpsc::channel::<App>();
    let (finished, icons) = channel::channel();
    events
        .insert_source(icons, |event, _, window| {
            if let channel::Event::Msg((app, image)) = event {
                window.orbit.add_icon(app, image);
                window.redraw();
            }
        })
        .map_err(|error| error.to_string())?;
    thread::spawn(move || {
        for app in requests {
            let image = icons::of_app(&app);
            if finished.send((app.id, image)).is_err() {
                break;
            }
        }
    });
    Ok(wanted)
}

fn seed() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos())
}

impl Window {
    fn redraw(&mut self) {
        if !self.frame_pending {
            self.draw();
        }
    }

    fn draw(&mut self) {
        if self.orbit.caret.blinks() && self.blinking.is_none() {
            self.blink();
        }
        for request in self.orbit.missing_icons() {
            if self.icons.send(request).is_err() {
                eprintln!("icons can no longer be loaded");
            }
        }
        let Some(frames) = &mut self.frames else {
            return;
        };
        let [r, g, b, a] = theme().space;
        let background = [
            r,
            g,
            b,
            (f32::from(a) * VEIL_STRENGTH * self.orbit.veil()).round() as u8,
        ];
        let drawn = frames.present(&self.content.surface, |canvas| {
            self.orbit.draw(canvas, &mut self.text);
        });
        if !drawn {
            return;
        }
        self.content.surface.commit();
        self.backdrop.show(&self.queue, background);
        if self.orbit.settled() {
            self.clock.reset();
        } else {
            self.request_frame();
        }
        self.layer.commit();
        self.request_preview();
    }

    fn blink(&mut self) {
        if let Some(timer) = self.blinking.take() {
            self.events.remove(timer);
        }
        let timer = Timer::from_duration(CARET_TURN);
        self.blinking = self
            .events
            .insert_source(timer, |_, _, window| {
                if window.orbit.caret.blinks() {
                    window.orbit.caret.turn();
                    window.redraw();
                    TimeoutAction::ToDuration(CARET_TURN)
                } else {
                    window.blinking = None;
                    TimeoutAction::Drop
                }
            })
            .ok();
    }

    fn request_preview(&mut self) {
        let (Some(sources), Some(capture), Some(id)) = (
            &self.sources,
            &mut self.capture,
            self.orbit.missing_preview(),
        ) else {
            return;
        };
        if !capture.idle() {
            return;
        }
        let window = self.toplevels.toplevels().iter().find(|window| {
            let info = self.toplevels.info(window);
            info.is_some_and(|info| info.identifier == id)
        });
        if let Some(window) = window {
            let source = sources.create_source(window, &self.queue, Silent);
            capture.start(&self.queue, id.into(), source);
        }
    }

    fn request_frame(&mut self) {
        let surface = self.layer.wl_surface();
        surface.frame(&self.queue, FrameCallbackData(surface.clone()));
        self.frame_pending = true;
    }

    fn outputs_changed(&mut self) {}

    fn save_favorites(&self, before: &[String]) {
        if self.orbit.favorites() != before
            && let Err(error) = favorites::save(self.orbit.favorites())
        {
            eprintln!("failed to save favorites: {error}");
        }
    }

    fn on_frame(&mut self, _: &wl_surface::WlSurface, time: u32) {
        self.frame_pending = false;
        let elapsed = self.clock.elapsed(time) + std::mem::take(&mut self.skipped);
        if self.orbit.drifting() && elapsed < DRIFT_FRAME {
            self.skipped = elapsed;
            self.request_frame();
            self.layer.commit();
            return;
        }
        self.orbit.step(elapsed);
        if self.orbit.finished() {
            self.exit = true;
        } else {
            self.draw();
        }
    }

    fn act(&mut self, action: Option<Action>) {
        match action {
            Some(Action::Launch(app)) => {
                if let Err(error) = app.launch() {
                    eprintln!("failed to launch {}: {error}", app.name);
                }
            }
            Some(Action::Focus(window)) => {
                let asked =
                    Remote::connect().and_then(|remote| remote.tell(&[&format!("focus {window}")]));
                if let Err(error) = asked {
                    eprintln!("failed to switch to window {window}: {error}");
                }
            }
            None => return,
        }
        self.orbit.close();
    }

    fn on_key(&mut self, event: &KeyEvent) {
        self.super_alone = matches!(event.keysym, Keysym::Super_L | Keysym::Super_R);
        if self.command {
            return;
        }
        match event.keysym {
            Keysym::Escape => self.orbit.escape(),
            Keysym::Return | Keysym::KP_Enter => self.act(self.orbit.confirm().map(Action::Launch)),
            Keysym::Tab | Keysym::Down | Keysym::Right => self.orbit.advance(Direction::Next),
            Keysym::ISO_Left_Tab | Keysym::Up | Keysym::Left => {
                self.orbit.advance(Direction::Previous);
            }
            Keysym::BackSpace => {
                self.orbit.erase();
                self.blink();
            }
            Keysym::d | Keysym::D if self.control => {
                let before = self.orbit.favorites().to_vec();
                self.orbit.toggle_selected_favorite();
                self.save_favorites(&before);
            }
            _ => match &event.utf8 {
                Some(text) => {
                    self.orbit.type_text(text);
                    self.blink();
                }
                None => return,
            },
        }
        self.redraw();
    }

    fn refresh_windows(&mut self, closed: Option<&ExtForeignToplevelHandleV1>) {
        let windows = self
            .toplevels
            .toplevels()
            .iter()
            .filter(|window| Some(*window) != closed)
            .filter_map(|window| self.toplevels.info(window))
            .filter(|info| !info.app_id.is_empty())
            .map(|info| OpenWindow {
                id: info.identifier,
                app_id: info.app_id,
            })
            .collect();
        self.orbit.set_windows(windows);
        self.redraw();
    }
}

impl CaptureHandler for Window {
    fn capture(&mut self) -> Option<(&mut Capture, &Shm)> {
        Some((self.capture.as_mut()?, &self.shm))
    }

    fn captured(&mut self, id: String, picture: Option<Picture>) {
        let image = picture.and_then(Picture::shrink);
        if image.is_none() {
            eprintln!("failed to capture window {id}");
        }
        self.orbit.add_preview(&id, image);
        self.redraw();
    }
}

impl LayerShellHandler for Window {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let (width, height) = configure.new_size;
        if self.size != (width, height) {
            match Frames::new(&self.shm, width, height) {
                Ok(frames) => self.frames = Some(frames),
                Err(error) => {
                    eprintln!("failed to allocate frames: {error}");
                    self.exit = true;
                    return;
                }
            }
            self.size = (width, height);
            self.backdrop.resize(width, height);
            self.orbit.resize(width as f32, height as f32);
        }
        self.redraw();
    }
}

impl PointerHandler for Window {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        queue: &QueueHandle<Self>,
        pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let point = (event.position.0 as f32, event.position.1 as f32);
            match event.kind {
                PointerEventKind::Enter { serial } => {
                    if let Some(cursor) = &self.cursor {
                        let device = cursor.get_shape_device(pointer, queue);
                        device.set_shape(serial, CursorShape::Default);
                        device.destroy();
                    }
                    if self.orbit.hover(point) {
                        self.redraw();
                    }
                }
                PointerEventKind::Motion { .. } => {
                    if self.orbit.hover(point) {
                        self.redraw();
                    }
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => {
                    let before = self.orbit.favorites().to_vec();
                    let action = self.orbit.click(point);
                    self.save_favorites(&before);
                    self.act(action);
                    self.redraw();
                }
                PointerEventKind::Press {
                    button: BTN_RIGHT, ..
                } => {
                    self.orbit.open_search(point);
                    self.blink();
                    self.redraw();
                }
                PointerEventKind::Axis { vertical, .. } => {
                    let steps = if vertical.value120 != 0 {
                        vertical.value120 as f32 / 120.0
                    } else if vertical.discrete != 0 {
                        vertical.discrete as f32
                    } else {
                        vertical.absolute as f32 / SCROLL_STEP
                    };
                    if self.orbit.scroll(point, steps) {
                        self.redraw();
                    }
                }
                _ => {}
            }
        }
    }
}

impl KeyboardHandler for Window {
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
        self.orbit.listen(true);
        self.redraw();
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
        self.orbit.listen(false);
        self.redraw();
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
        self.on_key(&event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        let is_super = matches!(event.keysym, Keysym::Super_L | Keysym::Super_R);
        if is_super && std::mem::take(&mut self.super_alone) {
            self.orbit.close();
            self.redraw();
        }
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
        self.control = modifiers.ctrl;
        self.command = modifiers.logo;
    }
}

impl SeatHandler for Window {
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
            let repeat = Box::new(|window: &mut Window, _: &wl_keyboard::WlKeyboard, event| {
                window.on_key(&event);
            });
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

impl ForeignToplevelListHandler for Window {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelList {
        &mut self.toplevels
    }

    fn new_toplevel(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: ExtForeignToplevelHandleV1,
    ) {
        self.refresh_windows(None);
    }

    fn update_toplevel(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: ExtForeignToplevelHandleV1,
    ) {
        self.refresh_windows(None);
    }

    fn toplevel_closed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        window: ExtForeignToplevelHandleV1,
    ) {
        self.refresh_windows(Some(&window));
    }
}

wayland_handlers!(Window, [OutputState, SeatState]);
