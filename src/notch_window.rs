mod live;

use std::{
    collections::VecDeque,
    env,
    error::Error,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

use euphony_ui::{
    agent::{self, Answer, Ask, Secret},
    caret::Caret,
    clock::{LocalTime, elapsed_label, until_next_minute},
    config::{
        BEAT_PACE, CARET_TURN, COLLAPSED, DESKS_VISIBLE, DIMMEST, DOTS_VISIBLE, EXPANDED,
        HOVER_DELAY, HOVER_GRACE, LEAVE_DELAY, LEVEL_SECONDS, NOTCH, NOTCH_IN_FILMS, NOTE_LINGER,
        NOTE_SECONDS, NOTED_LETTERS, NOTES_KEPT, PASSWORD_TRIES, POD_RADIUS, PROMPT_DOTS,
        SAVED_NOTE, SURE_SECONDS, SURFACE_HEIGHT, SWELL_PUSH,
    },
    controls::{self, BUTTONS, Button},
    gate::gate_at,
    knobs::{self, Dial, KNOBS, Knob, NAME_ROOM},
    level::Level,
    live::{Act, Reach, Touch, on_wing},
    notch::{self, Card, Film, Look},
    notes::{self, Note, Reason, Reply},
    paths::shown,
    places::with_horizon,
    portal,
    power::{self, Power},
    prompt::Prompt,
    remote::{Mode, News, Remote, Status},
    settings,
    spring::{FrameClock, Spring},
    style::{self, Style, seat},
    text::{Text, capitalized},
    theme::{self, Theme},
    vitals::{self, Order, Vitals},
};
use smithay_client_toolkit::{
    background_effect::{BackgroundEffectHandler, BackgroundEffectState},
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

use euphony_ui::{
    frames::Frames,
    glass::{self, Panes},
    material::Place,
    wayland_handlers,
};

use live::{Acts, Motion, Wheel};

struct Twin {
    panes: Panes,
    layer: LayerSurface,
    frames: Option<Frames>,
    width: u32,
    ready: bool,
}

struct Bar {
    output: WlOutput,
    twin: Option<Twin>,
    panes: Panes,
    layer: LayerSurface,
    frames: Option<Frames>,
    width: u32,
    status: Status,
    open: Spring,
    wide: Spring,
    side: Spring,
    away: Spring,
    hidden: Spring,
    over: bool,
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
    filmed: Spring,
    stopping: Spring,
    live: Motion,
    is_open: bool,
    going: bool,
    heat: [Spring; 4],
    leaving: Option<RegistrationToken>,
    frame_pending: bool,
    beating: Option<RegistrationToken>,
    clock: FrameClock,
}

struct App {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    shm: Shm,
    compositor: CompositorState,
    layer_shell: LayerShell,
    effects: BackgroundEffectState,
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
    style: Style,
    summary: String,
    vitals: Vitals,
    orders: mpsc::Sender<Order>,
    dragging: Option<(usize, Knob)>,
    aiming: Option<RegistrationToken>,
    aimed: Option<Act>,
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
    film: Option<Rolling>,
    film_time: String,
    acts: Acts,
    wheel: Wheel,
    filming: Option<Reach>,
    super_alone: bool,
    command: bool,
}

struct Rolling {
    screens: String,
    since: Instant,
    timer: Option<RegistrationToken>,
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
    let connection = Connection::connect_to_env()?;
    let (globals, events) = registry_queue_init(&connection)?;
    let queue: QueueHandle<App> = events.handle();
    let effects = glass::look_for(&globals, &queue, Place::Horizon);
    let first_theme = theme::load();
    settings::follow_clock();
    let style = style::wear();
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
        effects,
        cursor: CursorShapeManager::bind(&globals, &queue).ok(),
        pointer: None,
        events: event_loop.handle(),
        queue,
        text: Text::open(style.font.as_ref()).ok_or("no usable font found")?,
        now: LocalTime::now().ok_or("local time is unavailable")?,
        bars: Vec::new(),
        statuses: Vec::new(),
        guided: false,
        themes: (first_theme, first_theme),
        style,
        summary: String::new(),
        vitals: Vitals::default(),
        orders: vitals::serve(move |vitals| {
            let _ = new_vitals.send(vitals);
        }),
        dragging: None,
        aiming: None,
        aimed: None,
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
        film: None,
        film_time: String::new(),
        acts: Acts::new(),
        wheel: Wheel::default(),
        filming: None,
        super_alone: false,
        command: false,
    };
    app.follow_the_shell(&event_loop.handle())?;
    app.order(Order::Read);
    if app.guided {
        app.receive_notes(&event_loop.handle())?;
        app.receive_asks(&event_loop.handle())?;
        app.receive_music(&event_loop.handle())?;
        app.receive_senses(&event_loop.handle())?;
        portal::serve();
        app.show_acts();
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
    fn center(&self, across: f32) -> f32 {
        let lean = match self.status.mode {
            Mode::Filled => 0.0,
            _ => self.side.target(),
        };
        seat(lean, self.width as f32, across)
    }

    fn owns(&self, surface: &WlSurface) -> bool {
        self.layer.wl_surface() == surface
    }

    fn is_gone(&self) -> bool {
        self.going && self.away.rests_at(true)
    }

    fn settled(&self) -> bool {
        [
            &self.open,
            &self.wide,
            &self.side,
            &self.away,
            &self.hidden,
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
            &self.filmed,
            &self.stopping,
        ]
        .into_iter()
        .chain(&self.hover)
        .chain(&self.dials)
        .chain(&self.heat)
        .chain(self.live.springs())
        .all(Spring::settled)
            && self.caret.settled()
    }

    fn beats(&self) -> bool {
        self.live.beats() && self.status.mode != Mode::Covered
    }

    fn step(&mut self, elapsed: f32) {
        self.caret.step(elapsed);
        self.live.play(elapsed);
        for spring in [
            &mut self.open,
            &mut self.wide,
            &mut self.side,
            &mut self.away,
            &mut self.hidden,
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
            &mut self.filmed,
            &mut self.stopping,
        ]
        .into_iter()
        .chain(&mut self.hover)
        .chain(&mut self.dials)
        .chain(&mut self.heat)
        .chain(self.live.springs_mut())
        {
            spring.step(elapsed);
        }
    }

    fn may_tell(&self) -> bool {
        self.twin.as_ref().is_none_or(|twin| twin.ready)
    }

    fn hide(&mut self) {
        let covered = self.status.mode == Mode::Covered && !self.asked && !self.measured;
        self.hidden.set_target(f32::from(self.going || covered));
        self.away
            .set_target(f32::from(self.going || (covered && !self.over)));
    }

    fn follow(&mut self) {
        let mode = self.status.mode;
        if mode == Mode::Covered || self.going {
            self.is_open = false;
            self.live.tile = None;
        }
        self.live.follow();
        self.open.set_target(f32::from(self.is_open));
        self.wide.set_target(f32::from(mode == Mode::Filled));
        self.hide();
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
                        News::Lock(locked) => app.follow_lock(locked),
                        News::Theme => app.change_theme(),
                        News::Style => app.change_style(),
                        News::Saved(name) => app.receive_note(Note {
                            app: String::new(),
                            id: SAVED_NOTE,
                            title: "Screenshot saved".into(),
                            body: format!("{name}\nReady to paste"),
                            icon: None,
                            lasts: Some(NOTE_SECONDS),
                            opens: false,
                        }),
                        News::Key(key) => app.order(key.into()),
                        News::Filming(film) => app.follow_film(film),
                        News::Filmed(path) => {
                            app.report_film("Recording saved", place_label(Path::new(&path)));
                        }
                        News::Unfilmed(reason) => {
                            app.report_film("Recording failed", capitalized(&reason));
                        }
                        News::Noted(_) => {}
                        News::Copying(copy) => app.follow_copy(copy),
                        News::Power => app.follow_power(),
                        News::Settings => {
                            settings::follow_clock();
                            app.seat_bars();
                            app.redraw_all();
                        }
                        News::Shortcuts | News::Learned(_) | News::Turn(_) => {}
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

    fn follow_film(&mut self, film: Option<(String, Duration)>) {
        if let Some(timer) = self.film.take().and_then(|film| film.timer) {
            self.events.remove(timer);
        }
        self.film = film.and_then(|(screens, since)| {
            Some(Rolling {
                screens,
                since: Instant::now().checked_sub(since)?,
                timer: None,
            })
        });
        self.count_film();
        self.show_film();
    }

    fn count_film(&mut self) {
        let Some(film) = &mut self.film else {
            return;
        };
        let passed = film.since.elapsed();
        self.film_time = elapsed_label(passed);
        let next = Duration::from_secs(passed.as_secs() + 1) - passed;
        film.timer = self
            .events
            .insert_source(Timer::from_duration(next), |_, _, app| {
                app.count_film();
                app.redraw_film();
                TimeoutAction::Drop
            })
            .ok();
    }

    fn redraw_film(&mut self) {
        let seen = |bar: &Bar| bar.over || bar.status.mode != Mode::Covered;
        let shows = |bar: &Bar| !bar.filmed.rests_at(false) && seen(bar);
        for index in 0..self.bars.len() {
            if shows(&self.bars[index]) {
                self.redraw(index);
            }
        }
    }

    fn show_film(&mut self) {
        for index in 0..self.bars.len() {
            self.mark_acts(index);
            self.update_input_region(index);
            self.redraw(index);
        }
    }

    fn film_on(&self, bar: &Bar) -> bool {
        let bars: Vec<&Status> = self.bars.iter().map(|bar| &bar.status).collect();
        let film = self.film.as_ref();
        film.is_some_and(|film| tells_film(&film.screens, &bars, &bar.status))
    }

    fn film_covers_all(&self, bar: &Bar) -> bool {
        let covered = |bar: &Bar| bar.status.mode == Mode::Covered;
        self.film.is_some() && covered(bar) && self.bars.iter().all(covered)
    }

    fn seat_twin(&mut self, index: usize) {
        let bar = &self.bars[index];
        let film = self.film.as_ref();
        let wanted = film.is_some_and(|film| films(&film.screens, &bar.status.screen));
        if wanted == bar.twin.is_some() {
            return;
        }
        self.bars[index].twin = wanted.then(|| self.raise_twin(&self.bars[index].output));
    }

    fn raise_twin(&self, output: &WlOutput) -> Twin {
        let layer = self.lay(NOTCH_IN_FILMS, output);
        layer.set_exclusive_zone(-1);
        let panes = Panes::new(&self.effects, layer.wl_surface(), &self.queue);
        match Region::new(&self.compositor) {
            Ok(nowhere) => layer.set_input_region(Some(nowhere.wl_region())),
            Err(error) => eprintln!("a notch for films may be in the way: {error}"),
        }
        layer.commit();
        Twin {
            panes,
            layer,
            frames: None,
            width: 0,
            ready: false,
        }
    }

    fn lay(&self, name: &'static str, output: &WlOutput) -> LayerSurface {
        let layer = self.layer_shell.create_layer_surface(
            &self.queue,
            self.compositor.create_surface(&self.queue),
            Layer::Top,
            Some(name),
            Some(output),
        );
        layer.set_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_size(0, SURFACE_HEIGHT);
        layer
    }

    fn clock_center(&self, bar: &Bar) -> f32 {
        bar.center(COLLAPSED.width + bar.live.spread() * 2.0)
    }

    fn on_film_sign(&self, bar: &Bar, (x, y): (f64, f64)) -> bool {
        !bar.is_open
            && self.film_on(bar)
            && on_wing(
                (x as f32, y as f32),
                self.clock_center(bar),
                bar.live.spread(),
            )
    }

    fn report_film(&mut self, title: &str, body: String) {
        self.receive_note(Note {
            app: String::new(),
            id: SAVED_NOTE,
            title: title.into(),
            body,
            icon: None,
            lasts: Some(NOTE_SECONDS),
            opens: false,
        });
    }

    fn change_theme(&mut self) {
        let share = self.bars.first().map_or(1.0, |bar| bar.dye.value);
        let (from, to) = self.themes;
        self.themes = (theme::blend(from, to, share), theme::load());
        for bar in &mut self.bars {
            bar.dye.nudge(-bar.dye.value);
            bar.dye.set_target(1.0);
        }
        self.redraw_all();
    }

    fn change_style(&mut self) {
        let style = style::wear();
        if style.font != self.style.font
            && let Some(text) = Text::open(style.font.as_ref())
        {
            self.text = text;
            self.wear_tunes();
        }
        self.style = style;
        for index in 0..self.bars.len() {
            self.bars[index].side.set_target(self.style.lean());
            self.update_input_region(index);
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
        let mut changed = false;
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
                self.mark_acts(index);
                self.update_input_region(index);
                self.redraw(index);
                changed = true;
            }
        }
        if changed && self.film.is_some() {
            self.show_film();
        }
    }

    fn outputs_changed(&mut self) {
        let outputs: Vec<WlOutput> = self.outputs.outputs().collect();
        self.bars.retain(|bar| outputs.contains(&bar.output));
        self.seat_bars();
    }

    fn seat_bars(&mut self) {
        let named = |output: WlOutput| {
            let name = self.outputs.info(&output)?.name?;
            Some((output, name))
        };
        let (outputs, names): (Vec<WlOutput>, Vec<String>) =
            self.outputs.outputs().filter_map(named).unzip();
        let choices = settings::load();
        let main = choices.main_screen.as_deref();
        let wanted = with_horizon(&choices.without_horizon, main, &names);
        for (output, wanted) in outputs.into_iter().zip(wanted) {
            let known = self.bars.iter().position(|bar| bar.output == output);
            match known {
                Some(index) if self.bars[index].going == wanted => {
                    self.bars[index].going = !wanted;
                    self.bars[index].layer.set_exclusive_zone(self.zone(wanted));
                    self.bars[index].layer.commit();
                    self.bars[index].follow();
                    self.update_input_region(index);
                    self.redraw(index);
                }
                None if wanted => {
                    let mut bar = self.raise(output);
                    for spring in [&mut bar.away, &mut bar.hidden] {
                        spring.jump(1.0);
                        spring.set_target(0.0);
                    }
                    self.bars.push(bar);
                }
                _ => {}
            }
        }
        self.bars.retain(|bar| !bar.is_gone());
        self.resettle();
    }

    fn resettle(&mut self) {
        self.apply_statuses();
        self.move_ask();
        self.show_next_note();
        self.show_film();
    }

    fn zone(&self, stays: bool) -> i32 {
        if self.guided && stays {
            COLLAPSED.height as i32
        } else {
            -1
        }
    }

    fn raise(&self, output: WlOutput) -> Bar {
        let layer = self.lay(NOTCH, &output);
        layer.set_exclusive_zone(self.zone(true));
        let panes = Panes::new(&self.effects, layer.wl_surface(), &self.queue);
        layer.commit();
        Bar {
            output,
            twin: None,
            panes,
            layer,
            frames: None,
            width: 0,
            status: Status::default(),
            open: Spring::default(),
            wide: Spring::default(),
            side: {
                let mut side = Spring::default();
                side.jump(self.style.lean());
                side
            },
            away: Spring::default(),
            hidden: Spring::default(),
            over: false,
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
            filmed: Spring::default(),
            stopping: Spring::default(),
            live: Motion::default(),
            dye: {
                let mut dye = Spring::default();
                dye.jump(1.0);
                dye
            },
            is_open: false,
            going: false,
            heat: Default::default(),
            leaving: None,
            frame_pending: false,
            beating: None,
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
        let add = |across: f32, down: f32| {
            let left = bar.center(across) - across / 2.0;
            region.add(left as i32, 0, across as i32, down as i32);
        };
        if bar.going {
            bar.layer
                .wl_surface()
                .set_input_region(Some(region.wl_region()));
            return;
        }
        if bar.status.mode != Mode::Covered {
            let shape = notch::shape_at(f32::from(bar.is_open));
            let sign = if bar.is_open {
                0.0
            } else {
                bar.live.spread() * 2.0
            };
            add(shape.width + sign, shape.height);
            if self.has_pod(bar) {
                let left = self.pod_place(bar) - POD_RADIUS;
                let across = (POD_RADIUS * 2.0) as i32;
                region.add(left as i32, 0, across, COLLAPSED.height as i32);
            }
            if let Some(act) = bar.live.tile {
                let (across, down) = act.size();
                add(across, down);
            }
            if bar.live.rolled.is_some() {
                add(EXPANDED.width, EXPANDED.height);
            }
        }
        if let Some(shown) = self.note_on(bar) {
            let (across, down) = shown.card.size();
            add(across, down);
        }
        if let Some(asked) = self.ask_on(bar) {
            let (across, down) = asked.prompt.size();
            add(across, down);
        }
        if bar.status.mode == Mode::Filled {
            region.add(0, 0, bar.width as i32, COLLAPSED.height as i32);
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
        let bar = &mut self.bars[index];
        if bar.frame_pending {
            return;
        }
        if let Some(timer) = bar.beating.take() {
            self.events.remove(timer);
            bar.clock.reset();
        }
        self.draw(index);
    }

    fn draw(&mut self, index: usize) {
        self.tend_caret(index);
        let screens = self.bars.len();
        let bar = &mut self.bars[index];
        let Some(frames) = &mut bar.frames else {
            return;
        };
        let surface = bar.layer.wl_surface();
        let look = |plain: bool| Look {
            width: bar.width as f32,
            open: bar.open.value,
            wide: bar.wide.value,
            side: bar.side.value,
            away: if plain { &bar.hidden } else { &bar.away }.value,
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
            film: Film {
                shown: if plain { 0.0 } else { bar.filmed.value },
                time: &self.film_time,
                hover: bar.stopping.value,
            },
            live: self.acts.look(
                &bar.live,
                (
                    &self.film_time,
                    if plain { 0.0 } else { bar.filmed.value },
                    screens,
                ),
                plain,
            ),
            lock: [&bar.live.pad, &bar.live.greet, &bar.live.shackle].map(|spring| spring.value),
            vitals: (&self.summary, bar.known.value),
            dials: dials(&self.vitals, &bar.dials),
            title: &bar.status.title,
        };
        let (from, to) = self.themes;
        theme::set(theme::blend(from, to, bar.dye.value));
        let mut panes = Vec::new();
        let mut met = false;
        if let Some(twin) = &mut bar.twin
            && let Some(frames) = &mut twin.frames
            && frames.present(twin.layer.wl_surface(), |canvas| {
                panes = notch::draw(canvas, &mut self.text, &self.now, &look(true));
            })
        {
            twin.panes
                .show(&self.compositor, std::mem::take(&mut panes));
            twin.layer.commit();
            met = !std::mem::replace(&mut twin.ready, true);
        }
        let drawn = frames.present(surface, |canvas| {
            panes = notch::draw(canvas, &mut self.text, &self.now, &look(false));
        });
        if !drawn {
            return;
        }
        bar.panes.show(&self.compositor, panes);
        if bar.settled() && !bar.beats() {
            bar.clock.reset();
        } else {
            surface.frame(&self.queue, FrameCallbackData(surface.clone()));
            bar.frame_pending = true;
        }
        bar.layer.commit();
        if met {
            self.mark_acts(index);
            self.update_input_region(index);
            self.redraw(index);
        }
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
        if bar.is_gone() {
            self.bars.remove(index);
            self.resettle();
            return;
        }
        if bar.noted.rests_at(false) {
            self.forget_note(index);
        }
        if self.bars[index].asking.rests_at(false) {
            self.forget_ask(index);
        }
        self.begin_filming(index);
        let bar = &self.bars[index];
        if bar.settled() && bar.beats() {
            self.await_beat(index);
        } else {
            self.draw(index);
        }
    }

    fn await_beat(&mut self, index: usize) {
        let id = self.bars[index].layer.wl_surface().id();
        self.bars[index].beating = self
            .events
            .insert_source(Timer::from_duration(BEAT_PACE), move |_, _, app| {
                let place = |bar: &Bar| bar.layer.wl_surface().id() == id;
                if let Some(index) = app.bars.iter().position(place) {
                    app.bars[index].beating = None;
                    app.draw(index);
                }
                TimeoutAction::Drop
            })
            .ok();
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
                self.set_tile(index, None);
            }
            self.mark_pages(index);
            self.forget_sure();
            self.stop_aiming();
            self.hovered = None;
            self.update_input_region(index);
            self.redraw(index);
        }
    }

    fn on_clock(&self, index: usize, (x, y): (f64, f64)) -> bool {
        let bar = &self.bars[index];
        let away = (x - f64::from(self.clock_center(bar))).abs();
        away <= f64::from(COLLAPSED.width) / 2.0 && y < f64::from(COLLAPSED.height)
    }

    fn aim(&mut self, index: usize, position: (f64, f64)) {
        let bar = &self.bars[index];
        let free = !bar.is_open
            && bar.live.tile.is_none()
            && !self.satisfied
            && self.note_on(bar).is_none()
            && self.ask_on(bar).is_none();
        let act = self.act_at(index, position);
        if !free || (act.is_none() && !self.on_clock(index, position)) {
            self.stop_aiming();
            return;
        }
        if self.aimed != act {
            self.stop_aiming();
        }
        if self.aiming.is_none() {
            self.aimed = act;
            let id = self.bars[index].layer.wl_surface().id();
            let timer = Timer::from_duration(HOVER_DELAY);
            self.aiming = self
                .events
                .insert_source(timer, move |_, _, app| {
                    app.aiming = None;
                    app.open_by_hover(&id, act);
                    TimeoutAction::Drop
                })
                .ok();
        }
    }

    fn open_by_hover(&mut self, id: &ObjectId, act: Option<Act>) {
        let index = self
            .bars
            .iter()
            .position(|bar| bar.layer.wl_surface().id() == *id);
        if let Some(index) = index
            && self.note_on(&self.bars[index]).is_none()
            && self.ask_on(&self.bars[index]).is_none()
        {
            match act {
                Some(act) => self.set_tile(index, Some(act)),
                None => self.set_open(index, true),
            }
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
            let away = (spot.0 - bar.center(across)).abs();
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
        if let Some(act) = bar.live.tile {
            let (across, down) = act.size();
            let away = (spot.0 - bar.center(across)).abs();
            if away <= across / 2.0 && spot.1 < down {
                match self.touch_at(index, position) {
                    Some(Touch::Line) => self.hold_line(index, position.0),
                    Some(touch) => self.use_touch(index, touch),
                    None => {}
                }
                return;
            }
            if bar.live.rolled.is_some() {
                self.satisfied = true;
                return self.set_tile(index, None);
            }
        }
        if let Some(act) = self.act_at(index, position) {
            self.set_tile(index, Some(act));
            return;
        }
        let knob = bar
            .is_open
            .then(|| knobs::knob_at(spot, bar.center(EXPANDED.width)))
            .flatten();
        if let Some(knob) = knob {
            self.turn(index, knob, spot.0);
            return;
        }
        let power = bar
            .is_open
            .then(|| power::power_at(spot, bar.center(EXPANDED.width)))
            .flatten();
        if let Some(power) = power {
            self.choose_power(index, power);
            return;
        }
        let gate = bar
            .is_open
            .then(|| gate_at(spot, bar.center(EXPANDED.width)))
            .flatten();
        if let Some(gate) = gate {
            self.order(Order::Open(gate.command()));
            self.satisfied = true;
            self.set_open(index, false);
            return;
        }
        if self.on_film_sign(bar, position) {
            self.ask("cut");
            return;
        }
        let Some(button) = bar.button_at(position) else {
            let shape = notch::shape_at(f32::from(bar.is_open));
            let center = if bar.is_open {
                bar.center(shape.width)
            } else {
                self.clock_center(bar)
            };
            if (spot.0 - center).abs() <= shape.width / 2.0 {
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
        let app: String = note.app.chars().filter(|it| !it.is_control()).collect();
        let app: String = app.trim().chars().take(NOTED_LETTERS).collect();
        if !app.is_empty() {
            self.ask(&format!("noted {app}"));
        }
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
                && !bar.going
                && !bar.asked
                && !bar.is_open
                && bar.live.tile.is_none()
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
        let known = |bar: &Bar| !bar.status.screen.is_empty() && !bar.going;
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
        self.set_tile(index, None);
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
            _ => {}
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
        let look = knobs::style(theme::theme().text);
        let names = [&mut self.vitals.joined, &mut self.vitals.paired];
        for name in names.into_iter().flatten() {
            *name = self.text.wrap(name, look, NAME_ROOM, 1).concat();
        }
        self.tell_summary();
        self.redraw_all();
    }

    fn turn(&mut self, index: usize, knob: Knob, x: f32) {
        let share = knob.share(x, self.bars[index].center(EXPANDED.width));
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
                let (state, name) = match knob {
                    Knob::Wifi => (&mut self.vitals.wifi, &mut self.vitals.joined),
                    _ => (&mut self.vitals.bluetooth, &mut self.vitals.paired),
                };
                let Some(on) = state else {
                    return;
                };
                if let Some(page) = knob.door(x, self.bars[index].center(EXPANDED.width)) {
                    self.order(Order::Open(page));
                    self.satisfied = true;
                    self.set_open(index, false);
                    return;
                }
                *on = !*on;
                *name = None;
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
            self.set_tile(index, None);
        }
    }
}

fn films(screens: &str, screen: &str) -> bool {
    screens.split(',').any(|name| name == screen)
}

fn tells_film(screens: &str, bars: &[&Status], own: &Status) -> bool {
    let filmed = |bar: &Status| films(screens, &bar.screen);
    let mut known = bars.iter().filter(|bar| filmed(bar)).peekable();
    let nowhere = known.peek().is_none();
    let hidden = known.all(|bar| bar.mode == Mode::Covered);
    filmed(own) || nowhere || (hidden && own.mode != Mode::Covered)
}

fn place_label(path: &Path) -> String {
    let folder = path.parent().unwrap_or(path);
    let home = env::home_dir().unwrap_or_default();
    let folder = folder.strip_prefix(home).unwrap_or(folder);
    let name = shown(path.file_name().unwrap_or_default());
    format!("{name}\nIn {}", folder.display())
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

fn dials<'a>(vitals: &'a Vitals, springs: &[Spring; 4]) -> [Dial<'a>; 4] {
    let sound = vitals
        .volume
        .map(|(percent, muted)| if muted { 0 } else { percent });
    let states = [
        sound,
        vitals.brightness,
        vitals.wifi.map(u32::from),
        vitals.bluetooth.map(u32::from),
    ];
    let names = [
        None,
        None,
        vitals.joined.as_deref(),
        vitals.paired.as_deref(),
    ];
    std::array::from_fn(|index| Dial {
        name: names[index],
        value: springs[index].value,
        usable: states[index].is_some(),
        percent: states[index].unwrap_or(0),
    })
}

impl BackgroundEffectHandler for App {
    fn background_effect_state(&mut self) -> &mut BackgroundEffectState {
        &mut self.effects
    }

    fn update_capabilities(&mut self) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.bars.retain(|bar| !bar.owns(layer.wl_surface()));
        for bar in &mut self.bars {
            bar.twin.take_if(|twin| twin.layer == *layer);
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
        let width = configure.new_size.0;
        let twin = |bar: &Bar| bar.twin.as_ref().is_some_and(|twin| twin.layer == *layer);
        if let Some(index) = self.bars.iter().position(twin) {
            if let Some(twin) = &mut self.bars[index].twin
                && twin.width != width
            {
                twin.width = width;
                twin.frames = Frames::new(&self.shm, width, SURFACE_HEIGHT)
                    .inspect_err(|error| eprintln!("the sign will be in the film: {error}"))
                    .ok();
                twin.ready = twin.frames.is_none();
                self.mark_acts(index);
                self.redraw(index);
            }
            return;
        }
        let Some(index) = self.bar_of(layer.wl_surface()) else {
            return;
        };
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
                    None if self.bars[index].live.slider.is_held() => {
                        self.hold_line(index, event.position.0);
                    }
                    None => {
                        self.drift(index, event.position);
                        self.point(index, Some(event.position));
                        self.aim(index, event.position);
                    }
                },
                PointerEventKind::Axis {
                    ref vertical,
                    ref horizontal,
                    time,
                    ..
                } => self.roll(index, event.position, [vertical, horizontal], time),
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } => {
                    self.dragging = None;
                    if self.bars[index].live.slider.is_held() {
                        self.release_line();
                        self.point(index, Some(event.position));
                    }
                }
                PointerEventKind::Leave { .. } => {
                    self.release_line();
                    self.point(index, None);
                    self.stop_aiming();
                    self.satisfied = false;
                    self.forget_roll(index);
                    self.release_note(index);
                    if self.bars[index].is_open || self.bars[index].live.tile.is_some() {
                        self.close_after_delay(index);
                    }
                }
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => {
                    self.press(index, event.position);
                    if !self.bars[index].is_open && self.bars[index].live.tile.is_none() {
                        self.forget_roll(index);
                    }
                }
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
        let bar = &self.bars[index];
        let stopping = position.is_some_and(|position| self.on_film_sign(bar, position));
        let button = position.and_then(|position| bar.button_at(position));
        let touch = position.and_then(|position| self.touch_at(index, position));
        let bar = &mut self.bars[index];
        bar.point_at(button);
        bar.live.point(touch);
        bar.stopping.set_target(f32::from(stopping));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_is_told_where_it_can_be_seen() {
        let bar = |screen: &str, mode| Status {
            screen: screen.into(),
            mode,
            ..Status::default()
        };
        let (left, right) = (bar("left", Mode::Filled), bar("right", Mode::Filled));
        assert!(tells_film("left", &[&left, &right], &left));
        assert!(!tells_film("left", &[&left, &right], &right));
        let left = bar("left", Mode::Covered);
        assert!(tells_film("left", &[&left, &right], &left));
        assert!(tells_film("left", &[&left, &right], &right));
        assert!(tells_film("elsewhere", &[&left, &right], &right));
        let right = bar("right", Mode::Covered);
        assert!(tells_film("left", &[&left, &right], &left));
        assert!(!tells_film("left", &[&left, &right], &right));
        assert!(tells_film("elsewhere", &[&left, &right], &right));
    }
}
