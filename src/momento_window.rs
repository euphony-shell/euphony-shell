use std::{
    env,
    error::Error,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::Command,
    thread::{self, JoinHandle},
};

use euphony_ui::{
    config::SHADE,
    momento::{self, Purpose, Selection},
    remote::Remote,
    spring::{FrameClock, Spring},
    style,
    text::Text,
    theme,
};
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData},
    output::OutputState,
    reexports::{
        calloop::EventLoop,
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_keyboard, wl_output::WlOutput, wl_pointer, wl_seat, wl_surface},
        },
        protocols::{
            ext::image_capture_source::v1::client::ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
            wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as CursorShape,
        },
    },
    registry::RegistryState,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{
            BTN_LEFT, PointerEvent, PointerEventKind, PointerHandler,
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
    backdrop::{Backdrop, Content, Pane, Silent, Stage},
    capture::{Capture, CaptureHandler, Picture},
};
use euphony_ui::{frames::Frames, wayland_handlers};

struct Overlay {
    layer: LayerSurface,
    backdrop: Backdrop,
    content: Content,
    panes: [Pane; 4],
    frames: Option<Frames>,
    size: (u32, u32),
}

struct Window {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    compositor: CompositorState,
    shell: LayerShell,
    stage: Stage,
    sources: ExtOutputImageCaptureSourceManagerV1,
    capture: Capture,
    cursor: Option<CursorShapeManager>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    queue: QueueHandle<Window>,
    wanted: String,
    purpose: Purpose,
    output: Option<WlOutput>,
    picture: Option<Picture>,
    overlay: Option<Overlay>,
    text: Text,
    selection: Option<Selection>,
    dragging: bool,
    shown: Spring,
    hint: Spring,
    clock: FrameClock,
    saving: Option<JoinHandle<Option<PathBuf>>>,
    scene: Option<[u32; 4]>,
    super_alone: bool,
    frame_pending: bool,
    leaving: bool,
    exit: bool,
}

pub fn run(wanted: String, purpose: Purpose) -> Result<(), Box<dyn Error>> {
    theme::set(theme::load());
    let style = style::wear();
    let connection = Connection::connect_to_env()?;
    let (globals, events) = registry_queue_init(&connection)?;
    let queue: QueueHandle<Window> = events.handle();
    let mut event_loop: EventLoop<Window> = EventLoop::try_new()?;
    WaylandSource::new(connection.clone(), events).insert(event_loop.handle())?;
    let compositor = CompositorState::bind(&globals, &queue)?;
    let mut window = Window {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &queue),
        outputs: OutputState::new(&globals, &queue),
        shm: Shm::bind(&globals, &queue)?,
        stage: Stage::bind(&globals, &queue, compositor.wl_compositor())?,
        compositor,
        shell: LayerShell::bind(&globals, &queue)?,
        sources: globals.bind(&queue, 1..=1, Silent)?,
        capture: Capture::new(&globals, &queue).ok_or("screens cannot be captured")?,
        cursor: CursorShapeManager::bind(&globals, &queue).ok(),
        pointer: None,
        keyboard: None,
        queue,
        wanted,
        purpose,
        output: None,
        picture: None,
        overlay: None,
        text: Text::open(style.font.as_ref()).ok_or("no usable font found")?,
        selection: None,
        dragging: false,
        shown: Spring::default(),
        hint: Spring::default(),
        clock: FrameClock::default(),
        saving: None,
        scene: None,
        super_alone: false,
        frame_pending: false,
        leaving: false,
        exit: false,
    };
    while !window.exit {
        event_loop.dispatch(None, &mut window)?;
    }
    let saving = window.saving.take();
    let film = window.film();
    drop(window);
    connection.roundtrip()?;
    if let Some(mut film) = film {
        return Err(film.exec().into());
    }
    if let Some(path) = saving.and_then(|saving| saving.join().ok().flatten()) {
        Remote::connect()?.tell(&[&format!("picture {}", path.display())])?;
    }
    Ok(())
}

impl Window {
    fn film(&self) -> Option<Command> {
        let mut film = Command::new(env::current_exe().ok()?);
        film.arg("film").arg(&self.wanted);
        film.args(self.scene?.map(|edge| edge.to_string()));
        if self.purpose == (Purpose::Film { sound: false }) {
            film.arg("quiet");
        }
        Some(film)
    }

    fn outputs_changed(&mut self) {
        if self.output.is_some() {
            return;
        }
        let output = self.outputs.outputs().find(|output| {
            let name = self.outputs.info(output).and_then(|info| info.name);
            name.as_ref() == Some(&self.wanted)
        });
        if let Some(output) = output {
            let source = self.sources.create_source(&output, &self.queue, Silent);
            self.capture.start(&self.queue, self.wanted.clone(), source);
            self.output = Some(output);
        }
    }

    fn raise(&mut self) {
        let surface = self.compositor.create_surface(&self.queue);
        let layer = self.shell.create_layer_surface(
            &self.queue,
            surface,
            Layer::Overlay,
            Some("euphony-momento"),
            self.output.as_ref(),
        );
        layer.set_anchor(Anchor::all());
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        let (backdrop, content) = self.stage.raise(&self.queue, layer.wl_surface());
        let panes =
            std::array::from_fn(|_| self.stage.pane(&self.queue, layer.wl_surface(), &content));
        layer.commit();
        self.overlay = Some(Overlay {
            layer,
            backdrop,
            content,
            panes,
            frames: None,
            size: (0, 0),
        });
    }

    fn redraw(&mut self) {
        if !self.frame_pending {
            self.draw();
        }
    }

    fn draw(&mut self) {
        let Some(overlay) = &mut self.overlay else {
            return;
        };
        let Some(frames) = &mut overlay.frames else {
            return;
        };
        let strength = [&self.shown, &self.hint].map(|spring| spring.value.clamp(0.0, 1.0));
        let drawn = frames.present(&overlay.content.surface, |canvas| {
            momento::draw(
                canvas,
                &mut self.text,
                overlay.size,
                self.selection,
                self.purpose,
                strength,
            );
        });
        if !drawn {
            return;
        }
        overlay.content.surface.commit();
        let shade = [0, 0, 0, (SHADE * strength[0] * 255.0).round() as u8];
        let frames = momento::shades(overlay.size, self.selection);
        for (pane, frame) in overlay.panes.iter_mut().zip(frames) {
            pane.show(&self.queue, frame, shade);
        }
        if self.shown.settled() && self.hint.settled() {
            self.clock.reset();
        } else {
            let surface = overlay.layer.wl_surface();
            surface.frame(&self.queue, FrameCallbackData(surface.clone()));
            self.frame_pending = true;
        }
        overlay.layer.commit();
    }

    fn on_frame(&mut self, _: &wl_surface::WlSurface, time: u32) {
        self.frame_pending = false;
        let elapsed = self.clock.elapsed(time);
        self.shown.step(elapsed);
        self.hint.step(elapsed);
        if self.leaving && self.shown.rests_at(false) {
            self.exit = true;
        } else {
            self.draw();
        }
    }

    fn leave(&mut self) {
        self.leaving = true;
        self.dragging = false;
        self.shown.set_target(0.0);
        self.hint.set_target(0.0);
        self.redraw();
    }

    fn take(&mut self, whole: bool) {
        let (Some(picture), Some(overlay)) = (&mut self.picture, &self.overlay) else {
            return;
        };
        let size = picture.size();
        let area = match self.selection {
            Some(selection) if !whole => {
                let share = |edge: u32, from: u32, to: u32| {
                    (u64::from(edge) * u64::from(to) / u64::from(from.max(1))) as u32
                };
                let [x, y, across, down] = selection.area(overlay.size);
                let left = share(x, overlay.size.0, size.0);
                let top = share(y, overlay.size.1, size.1);
                let right = share(x + across, overlay.size.0, size.0);
                let bottom = share(y + down, overlay.size.1, size.1);
                [left, top, right - left, bottom - top]
            }
            _ => [0, 0, size.0, size.1],
        };
        if !self.purpose.accepts(area) {
            return self.forget_selection();
        }
        if self.purpose != Purpose::Picture {
            self.scene = Some(area);
            return self.leave();
        }
        let colors = momento::cut(picture.pixels(), size.0, area);
        self.saving = Some(thread::spawn(move || {
            momento::save(&colors, (area[2], area[3]))
                .inspect_err(|error| eprintln!("failed to save a screenshot: {error}"))
                .ok()
        }));
        self.leave();
    }

    fn forget_selection(&mut self) {
        self.selection = None;
        self.hint.set_target(1.0);
        self.redraw();
    }

    fn on_pointer(&mut self, event: &PointerEvent) {
        let point = (event.position.0 as f32, event.position.1 as f32);
        match event.kind {
            PointerEventKind::Press {
                button: BTN_LEFT, ..
            } => {
                self.selection = Some(Selection::start(point));
                self.dragging = true;
                self.hint.set_target(0.0);
            }
            PointerEventKind::Press { .. } => return self.leave(),
            PointerEventKind::Motion { .. } if self.dragging => {
                if let Some(selection) = &mut self.selection {
                    selection.stretch(point);
                }
            }
            PointerEventKind::Release {
                button: BTN_LEFT, ..
            } if self.dragging => {
                self.dragging = false;
                if self.selection.is_some_and(|selection| selection.is_cut()) {
                    return self.take(false);
                }
                return self.forget_selection();
            }
            _ => return,
        }
        self.redraw();
    }
}

impl CaptureHandler for Window {
    fn capture(&mut self) -> Option<(&mut Capture, &Shm)> {
        Some((&mut self.capture, &self.shm))
    }

    fn captured(&mut self, screen: String, picture: Option<Picture>) {
        match picture {
            Some(picture) => {
                self.picture = Some(picture);
                self.raise();
            }
            None => {
                eprintln!("failed to capture the screen {screen}");
                self.exit = true;
            }
        }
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
        let (Some(overlay), Some(picture)) = (&mut self.overlay, &self.picture) else {
            return;
        };
        let (width, height) = configure.new_size;
        if overlay.size != (width, height) {
            match Frames::new(&self.shm, width, height) {
                Ok(frames) => overlay.frames = Some(frames),
                Err(error) => {
                    eprintln!("failed to allocate frames: {error}");
                    self.exit = true;
                    return;
                }
            }
            overlay.size = (width, height);
            overlay.backdrop.resize(width, height);
            picture.show(overlay.layer.wl_surface());
            self.shown.set_target(1.0);
            self.hint.set_target(1.0);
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
            if let (PointerEventKind::Enter { serial }, Some(cursor)) = (&event.kind, &self.cursor)
            {
                let device = cursor.get_shape_device(pointer, queue);
                device.set_shape(*serial, CursorShape::Crosshair);
                device.destroy();
            }
            if !self.leaving {
                self.on_pointer(event);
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
        self.super_alone = matches!(event.keysym, Keysym::Super_L | Keysym::Super_R);
        if self.leaving {
            return;
        }
        match event.keysym {
            Keysym::Escape => self.leave(),
            Keysym::Return | Keysym::KP_Enter => self.take(true),
            Keysym::s | Keysym::S => {
                if let Purpose::Film { sound } = &mut self.purpose {
                    *sound = !*sound;
                    self.redraw();
                }
            }
            _ => {}
        }
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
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
            self.leave();
        }
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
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
            self.keyboard = self.seats.get_keyboard(queue, &seat, None).ok();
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

wayland_handlers!(Window, [OutputState, SeatState]);
