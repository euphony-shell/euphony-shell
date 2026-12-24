use std::error::Error;

use euphony_ui::{
    clock::{LocalTime, until_next_minute},
    config::{COLLAPSED, DOTS_VISIBLE, LEAVE_DELAY, SURFACE_HEIGHT, SWELL_PUSH},
    notch::{self, BUTTONS, Button, Look},
    remote::{Mode, News, Remote, Status},
    spring::{FrameClock, Spring},
    text::Text,
};
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData, Region},
    output::OutputState,
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, Mode as Trigger, PostAction, RegistrationToken,
            generic::Generic,
            timer::{TimeoutAction, Timer},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Proxy, QueueHandle,
            backend::ObjectId,
            globals::registry_queue_init,
            protocol::{wl_output::WlOutput, wl_pointer, wl_seat, wl_surface::WlSurface},
        },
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

use crate::{frames::Frames, wayland::wayland_handlers};

struct Bar {
    output: WlOutput,
    layer: LayerSurface,
    frames: Option<Frames>,
    width: u32,
    status: Status,
    open: Spring,
    wide: Spring,
    away: Spring,
    hover: [Spring; 3],
    swell: Spring,
    stars: Spring,
    is_open: bool,
    leaving: Option<RegistrationToken>,
    frame_pending: bool,
    clock: FrameClock,
}

struct App {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    compositor: CompositorState,
    layer_shell: LayerShell,
    cursor: Option<CursorShapeManager>,
    pointer: Option<wl_pointer::WlPointer>,
    events: LoopHandle<'static, App>,
    queue: QueueHandle<App>,
    text: Text,
    now: LocalTime,
    bars: Vec<Bar>,
    statuses: Vec<Status>,
    guided: bool,
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, events) = registry_queue_init(&connection)?;
    let queue: QueueHandle<App> = events.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(connection, events).insert(event_loop.handle())?;

    let mut app = App {
        registry: RegistryState::new(&globals),
        seats: SeatState::new(&globals, &queue),
        outputs: OutputState::new(&globals, &queue),
        shm: Shm::bind(&globals, &queue)?,
        compositor: CompositorState::bind(&globals, &queue)?,
        layer_shell: LayerShell::bind(&globals, &queue)?,
        cursor: CursorShapeManager::bind(&globals, &queue).ok(),
        pointer: None,
        events: event_loop.handle(),
        queue,
        text: Text::new().ok_or("no usable font found")?,
        now: LocalTime::now().ok_or("local time is unavailable")?,
        bars: Vec::new(),
        statuses: Vec::new(),
        guided: false,
    };
    app.follow_the_shell(&event_loop.handle())?;

    event_loop.handle().insert_source(
        Timer::from_duration(until_next_minute()),
        |_, _, app: &mut App| {
            if let Some(now) = LocalTime::now() {
                app.now = now;
                app.redraw_all();
            }
            TimeoutAction::ToDuration(until_next_minute())
        },
    )?;
    loop {
        event_loop.dispatch(None, &mut app)?;
    }
}

impl Bar {
    fn owns(&self, surface: &WlSurface) -> bool {
        self.layer.wl_surface() == surface
    }

    fn settled(&self) -> bool {
        [&self.open, &self.wide, &self.away, &self.swell, &self.stars]
            .into_iter()
            .chain(&self.hover)
            .all(Spring::settled)
    }

    fn step(&mut self, elapsed: f32) {
        for spring in [
            &mut self.open,
            &mut self.wide,
            &mut self.away,
            &mut self.swell,
            &mut self.stars,
        ]
        .into_iter()
        .chain(&mut self.hover)
        {
            spring.step(elapsed);
        }
    }

    fn follow(&mut self) {
        let mode = self.status.mode;
        if mode == Mode::Covered {
            self.is_open = false;
        }
        self.open.set_target(f32::from(self.is_open));
        self.wide.set_target(f32::from(mode == Mode::Filled));
        self.away.set_target(f32::from(mode == Mode::Covered));
        let stars = self.status.stars.min(DOTS_VISIBLE);
        self.stars.set_target(stars as f32);
    }

    fn point_at(&mut self, button: Option<Button>) {
        for (spring, own) in self.hover.iter_mut().zip(BUTTONS) {
            spring.set_target(f32::from(button == Some(own)));
        }
    }

    fn button_at(&self, (x, y): (f64, f64)) -> Option<Button> {
        (self.status.mode == Mode::Filled)
            .then(|| notch::button_at((x as f32, y as f32), self.width as f32))
            .flatten()
    }
}

impl App {
    fn follow_the_shell(
        &mut self,
        events: &LoopHandle<'static, App>,
    ) -> Result<(), Box<dyn Error>> {
        let Ok(remote) = Remote::connect() else {
            return Ok(());
        };
        self.guided = true;
        events.insert_source(
            Generic::new(remote.watch()?, Interest::READ, Trigger::Level),
            |_, remote, app| {
                let news = unsafe { remote.get_mut() }.news()?;
                for news in news {
                    match news {
                        News::Status(status) => app.learn(status),
                        News::Bump(screen) => app.bump(&screen),
                    }
                }
                Ok(PostAction::Continue)
            },
        )?;
        Ok(())
    }

    fn learn(&mut self, status: Status) {
        self.statuses.retain(|other| other.screen != status.screen);
        self.statuses.push(status);
        self.apply_statuses();
    }

    fn bump(&mut self, screen: &str) {
        let index = self.bars.iter().position(|bar| bar.status.screen == screen);
        if let Some(index) = index {
            self.bars[index].swell.push(SWELL_PUSH);
            self.redraw(index);
        }
    }

    fn apply_statuses(&mut self) {
        for index in 0..self.bars.len() {
            let name = self
                .outputs
                .info(&self.bars[index].output)
                .and_then(|info| info.name);
            let status = self
                .statuses
                .iter()
                .find(|status| Some(&status.screen) == name.as_ref());
            if let Some(status) = status.filter(|status| **status != self.bars[index].status) {
                let mut status = status.clone();
                if status.mode != Mode::Filled {
                    status.title = std::mem::take(&mut self.bars[index].status.title);
                }
                self.bars[index].status = status;
                self.bars[index].follow();
                self.update_input_region(index);
                self.redraw(index);
            }
        }
    }

    fn outputs_changed(&mut self) {
        let outputs: Vec<WlOutput> = self.outputs.outputs().collect();
        self.bars.retain(|bar| outputs.contains(&bar.output));
        for output in outputs {
            if self.bars.iter().all(|bar| bar.output != output) {
                let bar = self.raise(output);
                self.bars.push(bar);
            }
        }
        self.apply_statuses();
    }

    fn raise(&self, output: WlOutput) -> Bar {
        let layer = self.layer_shell.create_layer_surface(
            &self.queue,
            self.compositor.create_surface(&self.queue),
            Layer::Top,
            Some("euphony-notch"),
            Some(&output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(if self.guided {
            COLLAPSED.height as i32
        } else {
            -1
        });
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_size(0, SURFACE_HEIGHT);
        layer.commit();
        Bar {
            output,
            layer,
            frames: None,
            width: 0,
            status: Status::default(),
            open: Spring::default(),
            wide: Spring::default(),
            away: Spring::default(),
            hover: Default::default(),
            swell: Spring::default(),
            stars: Spring::default(),
            is_open: false,
            leaving: None,
            frame_pending: false,
            clock: FrameClock::default(),
        }
    }

    fn update_input_region(&self, index: usize) {
        let bar = &self.bars[index];
        let region = match Region::new(&self.compositor) {
            Ok(region) => region,
            Err(error) => {
                eprintln!("failed to update the input region: {error}");
                return;
            }
        };
        let width = bar.width as i32;
        if bar.status.mode != Mode::Covered {
            let shape = notch::shape_at(f32::from(bar.is_open));
            let left = (width - shape.width as i32) / 2;
            region.add(left, 0, shape.width as i32, shape.height as i32);
        }
        if bar.status.mode == Mode::Filled {
            region.add(0, 0, width, COLLAPSED.height as i32);
        }
        let surface = bar.layer.wl_surface();
        surface.set_input_region(Some(region.wl_region()));
    }

    fn redraw_all(&mut self) {
        for index in 0..self.bars.len() {
            self.redraw(index);
        }
    }

    fn redraw(&mut self, index: usize) {
        if !self.bars[index].frame_pending {
            self.draw(index);
        }
    }

    fn draw(&mut self, index: usize) {
        let bar = &mut self.bars[index];
        let Some(frames) = &mut bar.frames else {
            return;
        };
        let surface = bar.layer.wl_surface();
        let look = Look {
            width: bar.width as f32,
            open: bar.open.value,
            wide: bar.wide.value,
            away: bar.away.value,
            hover: [0, 1, 2].map(|button: usize| bar.hover[button].value),
            swell: bar.swell.value,
            stars: bar.stars.value,
            title: &bar.status.title,
        };
        let drawn = frames.present(surface, |canvas| {
            notch::draw(canvas, &mut self.text, &self.now, &look);
        });
        if !drawn {
            return;
        }
        if bar.settled() {
            bar.clock.reset();
        } else {
            surface.frame(&self.queue, FrameCallbackData(surface.clone()));
            bar.frame_pending = true;
        }
        bar.layer.commit();
    }

    fn bar_of(&self, surface: &WlSurface) -> Option<usize> {
        self.bars.iter().position(|bar| bar.owns(surface))
    }

    fn on_frame(&mut self, surface: &WlSurface, time: u32) {
        let Some(index) = self.bar_of(surface) else {
            return;
        };
        let bar = &mut self.bars[index];
        bar.frame_pending = false;
        let elapsed = bar.clock.elapsed(time);
        bar.step(elapsed);
        self.draw(index);
    }

    fn set_open(&mut self, index: usize, open: bool) {
        let bar = &mut self.bars[index];
        if bar.is_open != open {
            bar.is_open = open;
            bar.follow();
            self.update_input_region(index);
            self.redraw(index);
        }
    }

    fn press(&mut self, index: usize, position: (f64, f64)) {
        let bar = &self.bars[index];
        let Some(button) = bar.button_at(position) else {
            let shape = notch::shape_at(f32::from(bar.is_open));
            let away = (position.0 - f64::from(bar.width) / 2.0).abs();
            if away <= f64::from(shape.width) / 2.0 {
                self.set_open(index, !bar.is_open);
            }
            return;
        };
        let request = match button {
            Button::Close => "close",
            Button::Minimize => "minimize",
            Button::Resize => "maximize",
        };
        self.ask(&format!("{request} {}", bar.status.window));
    }

    fn ask(&self, request: &str) {
        let asked = Remote::connect().and_then(|mut remote| remote.ask(request));
        if let Err(error) = asked {
            eprintln!("failed to ask the shell to {request}: {error}");
        }
    }

    fn cancel_leaving(&mut self, index: usize) {
        if let Some(token) = self.bars[index].leaving.take() {
            self.events.remove(token);
        }
    }

    fn close_after_delay(&mut self, index: usize) {
        self.cancel_leaving(index);
        let id = self.bars[index].layer.wl_surface().id();
        let timer = Timer::from_duration(LEAVE_DELAY);
        self.bars[index].leaving = self
            .events
            .insert_source(timer, move |_, _, app: &mut App| {
                app.finish_leaving(&id);
                TimeoutAction::Drop
            })
            .ok();
    }

    fn finish_leaving(&mut self, id: &ObjectId) {
        let index = self
            .bars
            .iter()
            .position(|bar| bar.layer.wl_surface().id() == *id);
        if let Some(index) = index {
            self.bars[index].leaving = None;
            self.set_open(index, false);
        }
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.bars.retain(|bar| !bar.owns(layer.wl_surface()));
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let Some(index) = self.bar_of(layer.wl_surface()) else {
            return;
        };
        let width = configure.new_size.0;
        if self.bars[index].width != width {
            self.bars[index].width = width;
            self.bars[index].frames = Frames::new(&self.shm, width, SURFACE_HEIGHT)
                .inspect_err(|error| eprintln!("failed to allocate frames: {error}"))
                .ok();
            self.update_input_region(index);
        }
        self.redraw(index);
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
            let Some(index) = self.bar_of(&event.surface) else {
                continue;
            };
            match event.kind {
                PointerEventKind::Enter { serial } => {
                    self.cancel_leaving(index);
                    if let Some(cursor) = &self.cursor {
                        let device = cursor.get_shape_device(pointer, queue);
                        device.set_shape(serial, CursorShape::Pointer);
                        device.destroy();
                    }
                    self.point(index, Some(event.position));
                }
                PointerEventKind::Motion { .. } => self.point(index, Some(event.position)),
                PointerEventKind::Leave { .. } => {
                    self.point(index, None);
                    if self.bars[index].is_open {
                        self.close_after_delay(index);
                    }
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => self.press(index, event.position),
                PointerEventKind::Press {
                    button: BTN_RIGHT, ..
                } => self.ask(&format!("restore {}", self.bars[index].status.screen)),
                _ => {}
            }
        }
    }
}

impl App {
    fn point(&mut self, index: usize, position: Option<(f64, f64)>) {
        let bar = &mut self.bars[index];
        let button = position.and_then(|position| bar.button_at(position));
        bar.point_at(button);
        if !bar.settled() {
            self.redraw(index);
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
