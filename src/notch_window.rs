use std::error::Error;

use euphony_ui::{
    clock::{LocalTime, until_next_minute},
    config::{LEAVE_DELAY, SURFACE_HEIGHT, SURFACE_WIDTH, SWELL_PUSH},
    notch::{self, Look},
    spring::{FrameClock, Spring},
    text::Text,
};
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData, Region, SurfaceData},
    foreign_toplevel_list::{ForeignToplevelList, ForeignToplevelListHandler},
    output::OutputState,
    reexports::{
        calloop::{
            EventLoop, LoopHandle, RegistrationToken,
            timer::{TimeoutAction, Timer},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Proxy, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_pointer, wl_seat, wl_surface::WlSurface},
        },
        protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as CursorShape,
    },
    registry::RegistryState,
    seat::{
        Capability, SeatHandler, SeatState,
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
    backdrop::Stage,
    capture::{Capture, CaptureHandler, Picture},
    flight::Flight,
    frames::Frames,
    wayland::wayland_handlers,
};

struct App {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    shm: Shm,
    cursor: Option<CursorShapeManager>,
    pointer: Option<wl_pointer::WlPointer>,
    layer: LayerSurface,
    layer_shell: LayerShell,
    toplevels: ForeignToplevelList,
    stage: Option<Stage>,
    capture: Option<Capture>,
    flight: Option<Flight>,
    minimized: Option<String>,
    frames: Frames,
    events: LoopHandle<'static, App>,
    leave_timer: Option<RegistrationToken>,
    queue: QueueHandle<App>,
    text: Text,
    now: LocalTime,
    spring: Spring,
    swell: Spring,
    badge: Spring,
    open: bool,
    configured: bool,
    frame_pending: bool,
    clock: FrameClock,
    exit: bool,
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, events) = registry_queue_init(&connection)?;
    let queue: QueueHandle<App> = events.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(connection, events).insert(event_loop.handle())?;

    let compositor = CompositorState::bind(&globals, &queue)?;
    let layer_shell = LayerShell::bind(&globals, &queue)?;
    let shm = Shm::bind(&globals, &queue)?;
    let surface = compositor.create_surface(&queue);
    let layer =
        layer_shell.create_layer_surface(&queue, surface, Layer::Top, Some("euphony-notch"), None);
    layer.set_anchor(Anchor::TOP);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    layer.set_size(SURFACE_WIDTH, SURFACE_HEIGHT);

    let mut app = App {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &queue),
        outputs: OutputState::new(&globals, &queue),
        frames: Frames::new(&shm, SURFACE_WIDTH, SURFACE_HEIGHT)?,
        cursor: CursorShapeManager::bind(&globals, &queue).ok(),
        toplevels: ForeignToplevelList::new(&globals, &queue),
        stage: Stage::bind(&globals, &queue, compositor.wl_compositor()).ok(),
        capture: Capture::new(&globals, &queue),
        flight: None,
        minimized: None,
        layer_shell,
        compositor,
        shm,
        pointer: None,
        layer,
        events: event_loop.handle(),
        leave_timer: None,
        queue,
        text: Text::new().ok_or("no usable font found")?,
        now: LocalTime::now().ok_or("local time is unavailable")?,
        spring: Spring::default(),
        swell: Spring::default(),
        badge: Spring::default(),
        open: false,
        configured: false,
        frame_pending: false,
        clock: FrameClock::default(),
        exit: false,
    };
    app.update_input_region()?;
    app.layer.commit();

    event_loop.handle().insert_source(
        Timer::from_duration(until_next_minute()),
        |_, _, app: &mut App| {
            if let Some(now) = LocalTime::now() {
                app.now = now;
                app.redraw();
            }
            TimeoutAction::ToDuration(until_next_minute())
        },
    )?;

    while !app.exit {
        event_loop.dispatch(None, &mut app)?;
    }
    Ok(())
}

impl App {
    fn set_open(&mut self, open: bool) {
        if self.open == open {
            return;
        }
        self.open = open;
        self.spring.set_target(if open { 1.0 } else { 0.0 });
        if let Err(error) = self.update_input_region() {
            eprintln!("failed to update the input region: {error}");
        }
        self.redraw();
    }

    fn update_input_region(&self) -> Result<(), Box<dyn Error>> {
        let shape = notch::shape_at(if self.open { 1.0 } else { 0.0 });
        let region = Region::new(&self.compositor)?;
        let left = (SURFACE_WIDTH as f32 - shape.width) / 2.0;
        region.add(left as i32, 0, shape.width as i32, shape.height as i32);
        self.layer
            .wl_surface()
            .set_input_region(Some(region.wl_region()));
        Ok(())
    }

    fn redraw(&mut self) {
        if self.configured && !self.frame_pending {
            self.draw();
        }
    }

    fn draw(&mut self) {
        let surface = self.layer.wl_surface();
        let drawn = self.frames.present(surface, |canvas| {
            let look = Look {
                progress: self.spring.value,
                swell: self.swell.value,
                badge: self.badge.value,
            };
            notch::draw(canvas, &mut self.text, &self.now, &look);
        });
        if !drawn {
            return;
        }
        if self.spring.settled() && self.swell.settled() && self.badge.settled() {
            self.clock.reset();
        } else {
            surface.frame(&self.queue, FrameCallbackData(surface.clone()));
            self.frame_pending = true;
        }
        self.layer.commit();
    }

    fn on_frame(&mut self, surface: &WlSurface, time: u32) {
        if surface != self.layer.wl_surface() {
            self.on_flight_frame(surface, time);
            return;
        }
        self.frame_pending = false;
        let elapsed = self.clock.elapsed(time);
        for spring in [&mut self.spring, &mut self.swell, &mut self.badge] {
            spring.step(elapsed);
        }
        self.draw();
    }

    fn on_flight_frame(&mut self, surface: &WlSurface, time: u32) {
        let Some(flight) = self.flight.as_mut().filter(|flight| flight.owns(surface)) else {
            return;
        };
        let crossed = flight.step(&self.queue, time);
        let leaving = flight.leaving();
        if flight.finished() {
            self.minimized = self
                .flight
                .take()
                .filter(|_| leaving)
                .map(|flight| flight.window);
        }
        if crossed {
            self.swell.push(SWELL_PUSH);
            self.badge.set_target(f32::from(leaving));
            self.redraw();
        }
    }

    fn toggle_minimized(&mut self) {
        if let Some(flight) = &mut self.flight {
            flight.reverse();
            return;
        }
        let (Some(stage), Some(capture)) = (&self.stage, &mut self.capture) else {
            eprintln!("this compositor cannot capture windows");
            return;
        };
        let windows = self.toplevels.toplevels().iter().rev();
        let mut windows =
            windows.filter_map(|window| Some((window, self.toplevels.info(window)?.identifier)));
        let window = match &self.minimized {
            Some(minimized) => windows.find(|(_, id)| id == minimized),
            None => windows.next(),
        };
        let Some((window, id)) = window.filter(|_| capture.idle()) else {
            return;
        };
        let data = self.layer.wl_surface().data::<SurfaceData<()>>();
        let output = data.and_then(|data| data.outputs().next());
        let layer = self.layer_shell.create_layer_surface(
            &self.queue,
            self.compositor.create_surface(&self.queue),
            Layer::Top,
            Some("euphony-flight"),
            output.as_ref(),
        );
        layer.set_anchor(Anchor::all());
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        let leaving = self.minimized.is_none();
        self.flight = Flight::new(
            stage,
            &self.compositor,
            &self.queue,
            layer,
            id.clone(),
            leaving,
        );
        capture.start(&self.queue, id, window);
    }

    fn cancel_leave_timer(&mut self) {
        if let Some(token) = self.leave_timer.take() {
            self.events.remove(token);
        }
    }

    fn close_after_delay(&mut self) {
        self.cancel_leave_timer();
        let timer = Timer::from_duration(LEAVE_DELAY);
        self.leave_timer = self
            .events
            .insert_source(timer, |_, _, app: &mut App| {
                app.leave_timer = None;
                app.set_open(false);
                TimeoutAction::Drop
            })
            .ok();
    }
}

impl CaptureHandler for App {
    fn capture(&mut self) -> Option<(&mut Capture, &Shm)> {
        Some((self.capture.as_mut()?, &self.shm))
    }

    fn captured(&mut self, id: String, picture: Option<Picture>) {
        match (&mut self.flight, picture) {
            (Some(flight), Some(picture)) => flight.load(&self.queue, picture),
            _ => {
                eprintln!("failed to capture window {id}");
                self.flight = None;
            }
        }
    }
}

impl ForeignToplevelListHandler for App {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelList {
        &mut self.toplevels
    }

    fn new_toplevel(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: ExtForeignToplevelHandleV1,
    ) {
    }

    fn update_toplevel(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: ExtForeignToplevelHandleV1,
    ) {
    }

    fn toplevel_closed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        window: ExtForeignToplevelHandleV1,
    ) {
        let id = self.toplevels.info(&window).map(|info| info.identifier);
        if self.minimized.is_some() && self.minimized == id {
            self.minimized = None;
            self.badge.set_target(0.0);
            self.redraw();
        }
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if layer.wl_surface() == self.layer.wl_surface() {
            self.exit = true;
        } else {
            self.flight = None;
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        if layer.wl_surface() != self.layer.wl_surface() {
            if let Some(flight) = &mut self.flight {
                flight.configure(&self.queue, &self.shm, configure.new_size);
            }
            return;
        }
        self.configured = true;
        self.redraw();
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        queue: &QueueHandle<Self>,
        pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            match event.kind {
                PointerEventKind::Enter { serial } => {
                    self.cancel_leave_timer();
                    if let Some(cursor) = &self.cursor {
                        let device = cursor.get_shape_device(pointer, queue);
                        device.set_shape(serial, CursorShape::Pointer);
                        device.destroy();
                    }
                }
                PointerEventKind::Leave { .. } if self.open => self.close_after_delay(),
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => self.set_open(!self.open),
                PointerEventKind::Press {
                    button: BTN_RIGHT, ..
                } => self.toggle_minimized(),
                _ => {}
            }
        }
    }
}

impl SeatHandler for App {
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
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

wayland_handlers!(App, [OutputState, SeatState]);
