use std::{
    collections::VecDeque,
    error::Error,
    sync::mpsc,
    time::{Duration, Instant},
};

use euphony_ui::{
    agent::{self, Answer, Ask, Secret},
    caret::Caret,
    clock::{LocalTime, until_next_minute},
    config::{
        CARET_TURN, COLLAPSED, DESKS_VISIBLE, DIMMEST, DOTS_VISIBLE, HOVER_DELAY, HOVER_GRACE,
        LEAVE_DELAY, LEVEL_SECONDS, NOTE_LINGER, NOTE_SECONDS, NOTES_KEPT, PASSWORD_TRIES,
        PROMPT_DOTS, SAVED_NOTE, SURE_SECONDS, SURFACE_HEIGHT, SWELL_PUSH,
    },
    controls::{self, BUTTONS, Button},
    knobs::{self, Dial, KNOBS, Knob},
    level::Level,
    notch::{self, Card, Look},
    notes::{self, Note, Reason, Reply},
    power::{self, Power},
    prompt::Prompt,
    remote::{Mode, News, Remote, Status},
    spring::{FrameClock, Spring},
    text::Text,
    theme::{self, Theme},
    vitals::{self, Order, Vitals},
};
use smithay_client_toolkit::{
    compositor::{CompositorState, FrameCallbackData, Region},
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
            Connection, Proxy, QueueHandle,
            backend::ObjectId,
            globals::registry_queue_init,
            protocol::{
                wl_keyboard, wl_output::WlOutput, wl_pointer, wl_seat, wl_surface::WlSurface,
            },
        },
        protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as CursorShape,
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
    choosing: Spring,
    controls: Spring,
    desk: Spring,
    desks: Spring,
    known: Spring,
    dials: [Spring; 4],
    dye: Spring,
    noted: Spring,
    asking: Spring,
    letters: Spring,
    caret: Caret,
    asked: bool,
    measuring: Spring,
    share: Spring,
    measured: bool,
    is_open: bool,
    heat: [Spring; 4],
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
    themes: (Theme, Theme),
    summary: String,
    vitals: Vitals,
    orders: mpsc::Sender<Order>,
    dragging: Option<(usize, Knob)>,
    aiming: Option<RegistrationToken>,
    satisfied: bool,
    hovered: Option<Instant>,
    sure: Option<(Power, RegistrationToken)>,
    waiting: VecDeque<Note>,
    shown: Option<Shown>,
    replies: Option<mpsc::Sender<Reply>>,
    asks: VecDeque<Ask>,
    asked: Option<Asked>,
    answers: Option<mpsc::Sender<Answer>>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    listening: bool,
    blinking: Option<RegistrationToken>,
    level: Option<Level>,
    fading: Option<RegistrationToken>,
    super_alone: bool,
    command: bool,
}

struct Asked {
    ask: Ask,
    screen: String,
    prompt: Prompt,
    secret: Secret,
    tries: u32,
    checking: bool,
    leaving: bool,
}

struct Shown {
    id: u32,
    screen: String,
    card: Card,
    lasts: Option<Duration>,
    opens: bool,
    timer: Option<RegistrationToken>,
    leaving: bool,
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let first_theme = theme::load();
    let connection = Connection::connect_to_env()?;
    let (globals, events) = registry_queue_init(&connection)?;
    let queue: QueueHandle<App> = events.handle();
    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    WaylandSource::new(connection, events).insert(event_loop.handle())?;

    let (new_vitals, vitals) = channel::channel::<vitals::Event>();
    event_loop
        .handle()
        .insert_source(vitals, |event, _, app: &mut App| match event {
            channel::Event::Msg(vitals::Event::Everything(vitals)) => app.learn_vitals(vitals),
            channel::Event::Msg(vitals::Event::Level(level)) => app.show_level(level),
            channel::Event::Closed => {}
        })
        .map_err(|error| error.to_string())?;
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
        themes: (first_theme, first_theme),
        summary: String::new(),
        vitals: Vitals::default(),
        orders: vitals::serve(move |vitals| {
            let _ = new_vitals.send(vitals);
        }),
        dragging: None,
        aiming: None,
        satisfied: false,
        hovered: None,
        sure: None,
        waiting: VecDeque::new(),
        shown: None,
        replies: None,
        asks: VecDeque::new(),
        asked: None,
        answers: None,
        keyboard: None,
        listening: false,
        blinking: None,
        level: None,
        fading: None,
        super_alone: false,
        command: false,
    };
    app.follow_the_shell(&event_loop.handle())?;
    app.order(Order::Read);
    if app.guided {
        app.receive_notes(&event_loop.handle())?;
        app.receive_asks(&event_loop.handle())?;
    }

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
        [
            &self.open,
            &self.wide,
            &self.away,
            &self.swell,
            &self.stars,
            &self.choosing,
            &self.controls,
            &self.desk,
            &self.desks,
            &self.known,
            &self.dye,
            &self.noted,
            &self.asking,
            &self.letters,
            &self.measuring,
            &self.share,
        ]
        .into_iter()
        .chain(&self.hover)
        .chain(&self.dials)
        .chain(&self.heat)
        .all(Spring::settled)
            && self.caret.settled()
    }

    fn step(&mut self, elapsed: f32) {
        self.caret.step(elapsed);
        for spring in [
            &mut self.open,
            &mut self.wide,
            &mut self.away,
            &mut self.swell,
            &mut self.stars,
            &mut self.choosing,
            &mut self.controls,
            &mut self.desk,
            &mut self.desks,
            &mut self.known,
            &mut self.dye,
            &mut self.noted,
            &mut self.asking,
            &mut self.letters,
            &mut self.measuring,
            &mut self.share,
        ]
        .into_iter()
        .chain(&mut self.hover)
        .chain(&mut self.dials)
        .chain(&mut self.heat)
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
        self.away.set_target(f32::from(
            mode == Mode::Covered && !self.asked && !self.measured,
        ));
        self.asking.set_target(f32::from(self.asked));
        self.measuring.set_target(f32::from(self.measured));
        self.choosing.set_target(f32::from(mode == Mode::Choosing));
        if mode == Mode::Filled {
            self.controls.set_target(f32::from(self.status.controls));
        }
        let last = DESKS_VISIBLE - 1;
        self.desk.set_target(self.status.desk.min(last) as f32);
        self.desks
            .set_target(self.status.desks.min(DESKS_VISIBLE) as f32);
        let stars = self.status.stars.min(DOTS_VISIBLE);
        self.stars.set_target(stars as f32);
    }

    fn point_at(&mut self, button: Option<Button>) {
        for (spring, own) in self.hover.iter_mut().zip(BUTTONS) {
            spring.set_target(f32::from(button == Some(own)));
        }
    }

    fn button_at(&self, (x, y): (f64, f64)) -> Option<Button> {
        (self.status.mode == Mode::Filled && self.status.controls)
            .then(|| {
                controls::button_at((x as f32, y as f32), (self.width as f32, COLLAPSED.height))
            })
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
                        News::Theme => app.change_theme(),
                        News::Saved(name) => app.receive_note(Note {
                            id: SAVED_NOTE,
                            title: "Screenshot saved".into(),
                            body: format!("{name}\nReady to paste"),
                            icon: None,
                            lasts: Some(NOTE_SECONDS),
                            opens: false,
                        }),
                        News::Key(key) => app.order(key.into()),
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
        self.move_ask();
        self.show_next_ask();
        self.show_next_note();
    }

    fn change_theme(&mut self) {
        let share = self.bars.first().map_or(1.0, |bar| bar.dye.value);
        let (from, to) = self.themes;
        self.themes = (theme::blend(from, to, share), theme::load());
        for bar in &mut self.bars {
            bar.dye.jump(0.0);
            bar.dye.set_target(1.0);
        }
        self.redraw_all();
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
                if !matches!(status.mode, Mode::Filled | Mode::Choosing) {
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
        self.move_ask();
        self.show_next_note();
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
            choosing: Spring::default(),
            controls: Spring::default(),
            desk: Spring::default(),
            desks: Spring::default(),
            known: Spring::default(),
            dials: Default::default(),
            noted: Spring::default(),
            asking: Spring::default(),
            letters: Spring::default(),
            caret: Caret::default(),
            asked: false,
            measuring: Spring::default(),
            share: Spring::default(),
            measured: false,
            dye: {
                let mut dye = Spring::default();
                dye.jump(1.0);
                dye
            },
            is_open: false,
            heat: Default::default(),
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
        if let Some(shown) = self.note_on(bar) {
            let (across, down) = shown.card.size();
            let left = (width - across as i32) / 2;
            region.add(left, 0, across as i32, down as i32);
        }
        if let Some(asked) = self.ask_on(bar) {
            let (across, down) = asked.prompt.size();
            let left = (width - across as i32) / 2;
            region.add(left, 0, across as i32, down as i32);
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
        self.tend_caret(index);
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
            choosing: bar.choosing.value,
            controls: bar.controls.value,
            desk: bar.desk.value,
            desks: bar.desks.value,
            card: self
                .shown
                .as_ref()
                .filter(|shown| shown.screen == bar.status.screen)
                .map(|shown| &shown.card),
            noted: bar.noted.value,
            prompt: self
                .asked
                .as_ref()
                .filter(|asked| asked.screen == bar.status.screen)
                .map(|asked| &asked.prompt),
            asking: bar.asking.value,
            letters: bar.letters.value,
            caret: bar.caret.glow(),
            heat: [0, 1, 2, 3].map(|button: usize| bar.heat[button].value),
            level: self.level,
            measuring: bar.measuring.value,
            share: bar.share.value,
            vitals: (&self.summary, bar.known.value),
            dials: dials(&self.vitals, &bar.dials),
            title: &bar.status.title,
        };
        let (from, to) = self.themes;
        theme::set(theme::blend(from, to, bar.dye.value));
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

    fn tend_caret(&mut self, index: usize) {
        let ready = self.listening
            && self
                .ask_on(&self.bars[index])
                .is_some_and(|asked| !asked.checking);
        let caret = &mut self.bars[index].caret;
        caret.follow(ready);
        if caret.blinks() && self.blinking.is_none() {
            self.blink();
        }
    }

    fn blink(&mut self) {
        if let Some(timer) = self.blinking.take() {
            self.events.remove(timer);
        }
        let timer = Timer::from_duration(CARET_TURN);
        self.blinking = self
            .events
            .insert_source(timer, |_, _, app| {
                let Some(index) = app.bars.iter().position(|bar| bar.caret.blinks()) else {
                    app.blinking = None;
                    return TimeoutAction::Drop;
                };
                app.bars[index].caret.turn();
                app.redraw(index);
                TimeoutAction::ToDuration(CARET_TURN)
            })
            .ok();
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
        if bar.noted.rests_at(false) {
            self.forget_note(index);
        }
        if self.bars[index].asking.rests_at(false) {
            self.forget_ask(index);
        }
        self.draw(index);
    }

    fn set_open(&mut self, index: usize, open: bool) {
        let bar = &mut self.bars[index];
        if bar.is_open != open {
            bar.is_open = open;
            bar.follow();
            if open && self.note_on(&self.bars[index]).is_some() {
                self.close_note(Reason::Dismissed);
            }
            if open {
                self.order(Order::Read);
            }
            self.forget_sure();
            self.stop_aiming();
            self.hovered = None;
            self.update_input_region(index);
            self.redraw(index);
        }
    }

    fn on_clock(&self, index: usize, (x, y): (f64, f64)) -> bool {
        let bar = &self.bars[index];
        let away = (x - f64::from(bar.width) / 2.0).abs();
        away <= f64::from(COLLAPSED.width) / 2.0 && y < f64::from(COLLAPSED.height)
    }

    fn aim(&mut self, index: usize, position: (f64, f64)) {
        let bar = &self.bars[index];
        let free = !bar.is_open
            && !self.satisfied
            && self.note_on(bar).is_none()
            && self.ask_on(bar).is_none();
        if !free || !self.on_clock(index, position) {
            self.stop_aiming();
        } else if self.aiming.is_none() {
            let id = self.bars[index].layer.wl_surface().id();
            let timer = Timer::from_duration(HOVER_DELAY);
            self.aiming = self
                .events
                .insert_source(timer, move |_, _, app| {
                    app.aiming = None;
                    app.open_by_hover(&id);
                    TimeoutAction::Drop
                })
                .ok();
        }
    }

    fn open_by_hover(&mut self, id: &ObjectId) {
        let index = self
            .bars
            .iter()
            .position(|bar| bar.layer.wl_surface().id() == *id);
        if let Some(index) = index
            && self.note_on(&self.bars[index]).is_none()
            && self.ask_on(&self.bars[index]).is_none()
        {
            self.set_open(index, true);
            self.hovered = Some(Instant::now());
        }
    }

    fn stop_aiming(&mut self) {
        if let Some(timer) = self.aiming.take() {
            self.events.remove(timer);
        }
    }

    fn choose_power(&mut self, index: usize, power: Power) {
        let sure = self.sure.as_ref().is_some_and(|(asked, _)| *asked == power);
        if power.ends_everything() && !sure {
            self.ask_if_sure(index, power);
            return;
        }
        match power {
            Power::Lock => self.ask("lock"),
            Power::Suspend => self.order(Order::Suspend),
            Power::Restart => self.order(Order::Restart),
            Power::ShutDown => self.order(Order::ShutDown),
        }
        self.satisfied = true;
        self.set_open(index, false);
    }

    fn ask_if_sure(&mut self, index: usize, power: Power) {
        self.forget_sure();
        let timer = Timer::from_duration(SURE_SECONDS);
        self.sure = self
            .events
            .insert_source(timer, |_, _, app| {
                app.sure = None;
                app.cool_down();
                TimeoutAction::Drop
            })
            .ok()
            .map(|timer| (power, timer));
        self.bars[index].heat[power as usize].set_target(1.0);
        self.redraw(index);
    }

    fn forget_sure(&mut self) {
        if let Some((_, timer)) = self.sure.take() {
            self.events.remove(timer);
            self.cool_down();
        }
    }

    fn cool_down(&mut self) {
        for bar in &mut self.bars {
            for heat in &mut bar.heat {
                heat.set_target(0.0);
            }
        }
        self.redraw_all();
    }

    fn press(&mut self, index: usize, position: (f64, f64)) {
        let bar = &self.bars[index];
        let spot = (position.0 as f32, position.1 as f32);
        if self.ask_on(bar).is_some() {
            return;
        }
        if let Some(shown) = self.note_on(bar) {
            let (across, down) = shown.card.size();
            let away = (spot.0 - bar.width as f32 / 2.0).abs();
            if away <= across / 2.0 && spot.1 < down {
                let (id, opens) = (shown.id, shown.opens);
                if opens {
                    self.reply(Reply::Chosen(id));
                }
                self.satisfied = true;
                self.close_note(Reason::Dismissed);
                return;
            }
        }
        let knob = bar
            .is_open
            .then(|| knobs::knob_at(spot, bar.width as f32))
            .flatten();
        if let Some(knob) = knob {
            self.turn(index, knob, spot.0);
            return;
        }
        let power = bar
            .is_open
            .then(|| power::power_at(spot, bar.width as f32))
            .flatten();
        if let Some(power) = power {
            self.choose_power(index, power);
            return;
        }
        let Some(button) = bar.button_at(position) else {
            let shape = notch::shape_at(f32::from(bar.is_open));
            let away = (position.0 - f64::from(bar.width) / 2.0).abs();
            if away <= f64::from(shape.width) / 2.0 {
                let early = |since: Instant| since.elapsed() < HOVER_GRACE;
                if !self.hovered.is_some_and(early) {
                    self.satisfied = bar.is_open;
                    self.set_open(index, !self.bars[index].is_open);
                }
            } else if bar.status.mode == Mode::Filled {
                self.ask(&format!("drag {}", bar.status.window));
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

    fn receive_notes(&mut self, events: &LoopHandle<'static, App>) -> Result<(), Box<dyn Error>> {
        let (inbox, notes) = channel::channel();
        events
            .insert_source(notes, |event, _, app| match event {
                channel::Event::Msg(notes::Event::Show(note)) => app.receive_note(note),
                channel::Event::Msg(notes::Event::Close(id)) => app.withdraw_note(id),
                channel::Event::Closed => {}
            })
            .map_err(|error| error.to_string())?;
        self.replies = Some(notes::serve(move |event| {
            let _ = inbox.send(event);
        }));
        Ok(())
    }

    fn reply(&self, reply: Reply) {
        if let Some(replies) = &self.replies {
            let _ = replies.send(reply);
        }
    }

    fn receive_note(&mut self, note: Note) {
        if let Some(shown) = self
            .shown
            .as_mut()
            .filter(|shown| shown.id == note.id && !shown.leaving)
        {
            (shown.lasts, shown.opens) = (note.lasts, note.opens);
            shown.card = Card::new(&mut self.text, note);
            self.time_note(None);
            self.refresh_note();
            return;
        }
        self.waiting.retain(|other| other.id != note.id);
        self.waiting.push_back(note);
        while self.waiting.len() > NOTES_KEPT {
            if let Some(old) = self.waiting.pop_front() {
                self.reply(Reply::Closed(old.id, Reason::Expired));
            }
        }
        self.show_next_note();
    }

    fn withdraw_note(&mut self, id: u32) {
        if self.shown.as_ref().is_some_and(|shown| shown.id == id) {
            self.close_note(Reason::Closed);
        } else if let Some(index) = self.waiting.iter().position(|note| note.id == id) {
            self.waiting.remove(index);
            self.reply(Reply::Closed(id, Reason::Closed));
        }
    }

    fn note_on(&self, bar: &Bar) -> Option<&Shown> {
        self.shown
            .as_ref()
            .filter(|shown| !shown.leaving && shown.screen == bar.status.screen)
    }

    fn note_bar(&self) -> Option<usize> {
        let screen = &self.shown.as_ref()?.screen;
        self.bars
            .iter()
            .position(|bar| bar.status.screen == *screen)
    }

    fn show_next_note(&mut self) {
        if self.shown.is_some() && self.note_bar().is_none() {
            self.shown = None;
        }
        if self.shown.is_some() || self.waiting.is_empty() {
            return;
        }
        let ready = |bar: &&Bar| {
            bar.status.active
                && !bar.asked
                && !bar.is_open
                && !matches!(bar.status.mode, Mode::Covered | Mode::Choosing)
        };
        let Some(bar) = self.bars.iter().find(ready) else {
            return;
        };
        let screen = bar.status.screen.clone();
        let Some(note) = self.waiting.pop_front() else {
            return;
        };
        self.shown = Some(Shown {
            id: note.id,
            screen,
            lasts: note.lasts,
            opens: note.opens,
            card: Card::new(&mut self.text, note),
            timer: None,
            leaving: false,
        });
        self.time_note(None);
        self.refresh_note();
    }

    fn refresh_note(&mut self) {
        let Some(index) = self.note_bar() else {
            return;
        };
        let staying = self.shown.as_ref().is_some_and(|shown| !shown.leaving);
        self.bars[index].noted.set_target(f32::from(staying));
        self.update_input_region(index);
        self.redraw(index);
    }

    fn time_note(&mut self, at_most: Option<Duration>) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        if let Some(timer) = shown.timer.take() {
            self.events.remove(timer);
        }
        if let Some(lasts) = shown.lasts {
            let timer = Timer::from_duration(at_most.unwrap_or(lasts));
            shown.timer = self
                .events
                .insert_source(timer, |_, _, app| {
                    if let Some(shown) = &mut app.shown {
                        shown.timer = None;
                    }
                    app.close_note(Reason::Expired);
                    TimeoutAction::Drop
                })
                .ok();
        }
    }

    fn hold_note(&mut self, index: usize) {
        if self.note_bar() == Some(index)
            && let Some(timer) = self.shown.as_mut().and_then(|shown| shown.timer.take())
        {
            self.events.remove(timer);
        }
    }

    fn release_note(&mut self, index: usize) {
        if self.note_bar() == Some(index) {
            self.time_note(Some(NOTE_LINGER));
        }
    }

    fn close_note(&mut self, reason: Reason) {
        let Some(shown) = self.shown.as_mut().filter(|shown| !shown.leaving) else {
            return;
        };
        shown.leaving = true;
        shown.lasts = None;
        let id = shown.id;
        if let Some(timer) = shown.timer.take() {
            self.events.remove(timer);
        }
        self.reply(Reply::Closed(id, reason));
        self.refresh_note();
    }

    fn forget_note(&mut self, index: usize) {
        let gone = self.shown.as_ref().is_some_and(|shown| shown.leaving);
        if gone && self.note_bar() == Some(index) {
            self.shown = None;
            self.show_next_note();
        }
    }

    fn receive_asks(&mut self, events: &LoopHandle<'static, App>) -> Result<(), Box<dyn Error>> {
        let (inbox, asks) = channel::channel();
        events
            .insert_source(asks, |event, _, app| {
                if let channel::Event::Msg(event) = event {
                    app.hear_agent(event);
                }
            })
            .map_err(|error| error.to_string())?;
        self.answers = Some(agent::serve(move |event| {
            let _ = inbox.send(event);
        }));
        Ok(())
    }

    fn hear_agent(&mut self, event: agent::Event) {
        match event {
            agent::Event::Ask(ask) => {
                self.asks.push_back(ask);
                self.show_next_ask();
            }
            agent::Event::Withdraw(cookie) | agent::Event::Allowed(cookie) => {
                self.asks.retain(|ask| ask.cookie != cookie);
                if self.is_asking(&cookie) {
                    self.close_ask();
                }
            }
            agent::Event::Refused(cookie, word) => {
                if self.is_asking(&cookie) {
                    self.refuse(word);
                }
            }
        }
    }

    fn is_asking(&self, cookie: &str) -> bool {
        self.asked
            .as_ref()
            .is_some_and(|asked| !asked.leaving && asked.ask.cookie == cookie)
    }

    fn answer(&self, answer: Answer) {
        if let Some(answers) = &self.answers {
            let _ = answers.send(answer);
        }
    }

    fn ask_on(&self, bar: &Bar) -> Option<&Asked> {
        self.asked
            .as_ref()
            .filter(|asked| !asked.leaving && asked.screen == bar.status.screen)
    }

    fn ask_bar(&self) -> Option<usize> {
        let screen = &self.asked.as_ref()?.screen;
        self.bars
            .iter()
            .position(|bar| bar.status.screen == *screen)
    }

    fn active_bar(&self) -> Option<usize> {
        let known = |bar: &Bar| !bar.status.screen.is_empty();
        self.bars
            .iter()
            .position(|bar| known(bar) && bar.status.active)
            .or_else(|| self.bars.iter().position(known))
    }

    fn show_next_ask(&mut self) {
        if self.asked.is_some() {
            return;
        }
        let Some(index) = self.active_bar() else {
            return;
        };
        let Some(ask) = self.asks.pop_front() else {
            return;
        };
        self.asked = Some(Asked {
            prompt: Prompt::new(&mut self.text, &ask),
            ask,
            screen: self.bars[index].status.screen.clone(),
            secret: Secret::default(),
            tries: 0,
            checking: false,
            leaving: false,
        });
        self.set_open(index, false);
        if self.note_on(&self.bars[index]).is_some() {
            self.close_note(Reason::Expired);
        }
        self.bars[index].letters.jump(0.0);
        self.listen(index, true);
    }

    fn move_ask(&mut self) {
        if self.asked.is_none() || self.ask_bar().is_some() {
            return;
        }
        if self.asked.as_ref().is_some_and(|asked| asked.leaving) {
            self.asked = None;
        } else if let Some(index) = self.active_bar() {
            let screen = self.bars[index].status.screen.clone();
            if let Some(asked) = &mut self.asked {
                asked.screen = screen;
            }
            self.listen(index, true);
            self.count_letters();
        }
    }

    fn listen(&mut self, index: usize, on: bool) {
        if let Some(keyboard) = self.keyboard.take() {
            keyboard.release();
        }
        self.listening = false;
        self.super_alone = false;
        self.command = false;
        if on {
            let seat = self.seats.seats().next();
            let repeat = Box::new(|app: &mut App, _: &wl_keyboard::WlKeyboard, event| {
                app.type_key(&event);
            });
            self.keyboard = seat.and_then(|seat| {
                self.seats
                    .get_keyboard_with_repeat(&self.queue, &seat, None, self.events.clone(), repeat)
                    .inspect_err(|error| eprintln!("cannot read the keyboard: {error}"))
                    .ok()
            });
        }
        let bar = &mut self.bars[index];
        bar.asked = on;
        bar.follow();
        bar.layer.set_keyboard_interactivity(if on {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::None
        });
        self.update_input_region(index);
        self.bars[index].layer.commit();
        self.redraw(index);
    }

    fn type_key(&mut self, event: &KeyEvent) {
        self.super_alone = matches!(event.keysym, Keysym::Super_L | Keysym::Super_R);
        let Some(asked) = self.asked.as_mut().filter(|asked| !asked.leaving) else {
            return;
        };
        match event.keysym {
            Keysym::Escape => {
                self.cancel_ask();
                return;
            }
            _ if asked.checking || self.command => return,
            Keysym::Return | Keysym::KP_Enter => {
                if asked.secret.is_empty() {
                    return;
                }
                asked.checking = true;
                asked.prompt.check();
                let answer = Answer::Password {
                    cookie: asked.ask.cookie.clone(),
                    user: asked.ask.user.clone(),
                    secret: std::mem::take(&mut asked.secret),
                };
                self.answer(answer);
                if let Some(index) = self.ask_bar() {
                    self.redraw(index);
                }
                return;
            }
            Keysym::BackSpace => asked.secret.erase(),
            _ => {
                if let Some(text) = &event.utf8 {
                    asked.secret.push(text);
                }
            }
        }
        self.count_letters();
    }

    fn count_letters(&mut self) {
        let letters = self
            .asked
            .as_ref()
            .map_or(0, |asked| asked.secret.letters().min(PROMPT_DOTS));
        if let Some(index) = self.ask_bar() {
            self.bars[index].letters.set_target(letters as f32);
            self.bars[index].caret.wake();
            self.blink();
            self.redraw(index);
        }
    }

    fn refuse(&mut self, word: Option<String>) {
        let Some(asked) = &mut self.asked else {
            return;
        };
        asked.tries += 1;
        if asked.tries >= PASSWORD_TRIES {
            self.cancel_ask();
            return;
        }
        asked.checking = false;
        asked.prompt.refuse(&mut self.text, word);
        if let Some(index) = self.ask_bar() {
            self.bars[index].swell.push(SWELL_PUSH);
        }
        self.count_letters();
    }

    fn cancel_ask(&mut self) {
        if let Some(asked) = &self.asked {
            self.answer(Answer::Cancel(asked.ask.cookie.clone()));
        }
        self.close_ask();
    }

    fn close_ask(&mut self) {
        let Some(asked) = &mut self.asked else {
            return;
        };
        asked.leaving = true;
        asked.secret = Secret::default();
        match self.ask_bar() {
            Some(index) => self.listen(index, false),
            None => self.asked = None,
        }
    }

    fn forget_ask(&mut self, index: usize) {
        let gone = self.asked.as_ref().is_some_and(|asked| asked.leaving);
        if gone && self.ask_bar() == Some(index) {
            self.asked = None;
            self.show_next_ask();
            self.show_next_note();
        }
    }

    fn order(&self, order: Order) {
        if self.orders.send(order).is_err() {
            eprintln!("settings can no longer be changed");
        }
    }

    fn show_level(&mut self, level: Level) {
        match level {
            Level::Sound(percent, muted) => self.vitals.volume = Some((percent, muted)),
            Level::Brightness(percent) => self.vitals.brightness = Some(percent),
            Level::Microphone(_) => {}
        }
        let shares = shares(&self.vitals);
        for bar in &mut self.bars {
            for (dial, share) in bar.dials.iter_mut().zip(shares) {
                dial.set_target(share);
            }
        }
        self.level = Some(level);
        if let Some(index) = self.active_bar() {
            for (place, bar) in self.bars.iter_mut().enumerate() {
                bar.measured = place == index;
                if bar.measuring.rests_at(false) {
                    bar.share.jump(level.share());
                }
                bar.share.set_target(level.share());
                bar.follow();
            }
        }
        if let Some(timer) = self.fading.take() {
            self.events.remove(timer);
        }
        let timer = Timer::from_duration(LEVEL_SECONDS);
        self.fading = self
            .events
            .insert_source(timer, |_, _, app| {
                app.fading = None;
                for bar in &mut app.bars {
                    bar.measured = false;
                    bar.follow();
                }
                app.redraw_all();
                TimeoutAction::Drop
            })
            .ok();
        self.redraw_all();
    }

    fn learn_vitals(&mut self, vitals: Vitals) {
        self.summary = vitals.summary();
        let held = self.dragging.map(|(_, knob)| knob);
        let shares = shares(&vitals);
        for bar in &mut self.bars {
            bar.known.set_target(1.0);
            for (dial, (knob, share)) in bar.dials.iter_mut().zip(KNOBS.into_iter().zip(shares)) {
                if held != Some(knob) {
                    dial.set_target(share);
                }
            }
        }
        self.vitals = vitals;
        self.redraw_all();
    }

    fn turn(&mut self, index: usize, knob: Knob, x: f32) {
        let share = knob.share(x, self.bars[index].width as f32);
        let percent = (share * 100.0).round() as u32;
        let order = match knob {
            Knob::Sound if self.vitals.volume.is_some() => {
                self.vitals.volume = Some((percent, false));
                Order::Volume(percent)
            }
            Knob::Brightness if self.vitals.brightness.is_some() => {
                let percent = percent.max(DIMMEST);
                self.vitals.brightness = Some(percent);
                Order::Brightness(percent)
            }
            Knob::Wifi | Knob::Bluetooth => {
                let state = match knob {
                    Knob::Wifi => &mut self.vitals.wifi,
                    _ => &mut self.vitals.bluetooth,
                };
                let Some(on) = state else {
                    return;
                };
                *on = !*on;
                if knob == Knob::Wifi {
                    Order::Wifi(*on)
                } else {
                    Order::Bluetooth(*on)
                }
            }
            _ => return,
        };
        let share = shares(&self.vitals)[knob as usize];
        for bar in &mut self.bars {
            bar.dials[knob as usize].set_target(share);
        }
        if knob.slides() {
            self.dragging = Some((index, knob));
        }
        self.order(order);
        self.redraw_all();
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

fn shares(vitals: &Vitals) -> [f32; 4] {
    let percent = |percent: u32| (percent as f32 / 100.0).min(1.0);
    let sound = vitals.volume.filter(|(_, muted)| !muted);
    let switch = |on: Option<bool>| f32::from(on == Some(true));
    [
        sound.map_or(0.0, |(volume, _)| percent(volume)),
        vitals.brightness.map_or(0.0, percent),
        switch(vitals.wifi),
        switch(vitals.bluetooth),
    ]
}

fn dials(vitals: &Vitals, springs: &[Spring; 4]) -> [Dial; 4] {
    let sound = vitals
        .volume
        .map(|(percent, muted)| if muted { 0 } else { percent });
    let states = [
        sound,
        vitals.brightness,
        vitals.wifi.map(u32::from),
        vitals.bluetooth.map(u32::from),
    ];
    std::array::from_fn(|index| Dial {
        value: springs[index].value,
        usable: states[index].is_some(),
        percent: states[index].unwrap_or(0),
    })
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
                    self.hold_note(index);
                    if let Some(cursor) = &self.cursor {
                        let device = cursor.get_shape_device(pointer, queue);
                        device.set_shape(serial, CursorShape::Pointer);
                        device.destroy();
                    }
                    self.point(index, Some(event.position));
                    self.aim(index, event.position);
                }
                PointerEventKind::Motion { .. } => match self.dragging {
                    Some((held, knob)) => self.turn(held, knob, event.position.0 as f32),
                    None => {
                        self.point(index, Some(event.position));
                        self.aim(index, event.position);
                    }
                },
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } => self.dragging = None,
                PointerEventKind::Leave { .. } => {
                    self.point(index, None);
                    self.stop_aiming();
                    self.satisfied = false;
                    self.release_note(index);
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

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        self.listening = true;
        self.redraw_all();
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &WlSurface,
        _: u32,
    ) {
        self.listening = false;
        self.redraw_all();
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.type_key(&event);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.type_key(&event);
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
            self.cancel_ask();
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
        self.command = modifiers.logo || modifiers.ctrl || modifiers.alt;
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
