use std::{
    error::Error,
    fs::File,
    io::Write,
    os::unix::net::UnixStream,
    process::Command,
    time::{Duration, Instant},
};

use euphony_shell::{
    config::{BACKGROUND, TERMINAL},
    frame::Element,
    input::{LEFT_BUTTON, RIGHT_BUTTON},
    state::Euphony,
};
use smithay::{
    backend::{
        allocator::{Fourcc, gbm::GbmDevice},
        egl::{EGLContext, EGLDisplay},
        input::{ButtonState, InputTime, KeyState},
        renderer::{
            Bind, ExportMem, Offscreen,
            damage::OutputDamageTracker,
            gles::{GlesRenderbuffer, GlesRenderer},
        },
    },
    desktop::Window,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::calloop::EventLoop,
    utils::{Logical, Point, Rectangle, Size},
};

const SIZE: (i32, i32) = (1920, 1080);
const REFRESH: i32 = 60_000;
const PATIENCE: Duration = Duration::from_secs(5);
const WATCH: Duration = Duration::from_secs(10);
const HALFWAY: Duration = Duration::from_millis(75);
const STEP: Duration = Duration::from_millis(16);

const ALT: u32 = 56;
const BACKSPACE: u32 = 14;
const CTRL: u32 = 29;
const ENTER: u32 = 28;
const LOGO: u32 = 125;
const Q: u32 = 16;
const T: u32 = 20;
const M: u32 = 50;
const F11: u32 = 87;
const SHIFT: u32 = 42;
const LEFT: u32 = 105;
const RIGHT: u32 = 106;
const UP: u32 = 103;
const DOWN: u32 = 108;
const TAB: u32 = 15;
const ESCAPE: u32 = 1;
const ONE: u32 = 2;
const TWO: u32 = 3;
const L: u32 = 38;
const S: u32 = 31;

struct Studio {
    event_loop: EventLoop<'static, Euphony>,
    state: Euphony,
    renderer: GlesRenderer,
    target: GlesRenderbuffer,
    tracker: OutputDamageTracker,
    output: Output,
    photos: u32,
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let gpu = arguments
        .next()
        .ok_or("usage: offscreen GPU PICTURE [COMMAND]")?;
    let picture = arguments
        .next()
        .ok_or("usage: offscreen GPU PICTURE [COMMAND]")?;

    let command = arguments.collect::<Vec<_>>().join(" ");

    let mut studio = Studio::open(&gpu)?;
    if !command.is_empty() {
        studio.state.launch(&command);
        studio.wait_for("the application opens a window", |state| {
            state.space.elements().count() == 1
        })?;
        let opened = Instant::now();
        while opened.elapsed() < WATCH {
            studio.step()?;
        }
        return studio.save(&picture);
    }
    studio.state.launch(TERMINAL);
    studio.wait_for("the terminal opens", |state| {
        state.space.elements().count() == 1
    })?;
    studio
        .state
        .move_pointer((600.0, 400.0).into(), InputTime::now());
    studio.run(30)?;
    for key in [L, S, ENTER] {
        studio.tap(&[key]);
    }
    studio.run(60)?;
    studio.save(&picture)?;

    check_windows(&mut studio)?;
    check_snapping(&mut studio)?;
    check_desks(&mut studio, &picture)?;
    check_launcher(&mut studio, &picture)?;
    check_bar(&mut studio, &picture)?;

    let output = studio.output.clone();
    let place = |state: &Euphony| {
        let window = state.space.elements().next().unwrap();
        state.space.element_location(window).unwrap()
    };
    let before = place(&studio.state);
    for corner in [(SIZE.0, 0), (0, 0)] {
        studio
            .state
            .apply_layout(&[(output.clone(), corner.into())]);
        assert_eq!(place(&studio.state), before + Point::from(corner));
        assert_eq!(
            studio.state.pointer_location(),
            (600.0 + f64::from(corner.0), 400.0).into()
        );
    }
    println!("ok: the window and the pointer follow their screen");

    let other = screen("other");
    let right = Point::from((SIZE.0, 0));
    studio.state.space.map_output(&other, right);
    for _ in 0..3 {
        studio.state.remove_output(&output);
        studio.state.apply_layout(&[(other.clone(), (0, 0).into())]);
        studio.state.bring_windows_home();
        studio.state.rescue_lost_windows();
        let window = studio.state.space.elements().next().unwrap();
        assert_eq!(
            studio.state.space.outputs_for_element(window),
            std::slice::from_ref(&other)
        );
        studio
            .state
            .apply_layout(&[(output.clone(), (0, 0).into()), (other.clone(), right)]);
        studio.state.bring_windows_home();
        let window = studio.state.space.elements().next().unwrap();
        assert_eq!(place(&studio.state), before);
        assert_eq!(
            studio.state.space.outputs_for_element(window),
            std::slice::from_ref(&output)
        );
        assert!(studio.state.homes.is_empty());
    }
    studio.state.remove_output(&other);
    println!("ok: the window returns when its screen comes back");

    studio.tap(&[LOGO, T]);
    studio.wait_for("Super+T opens a second terminal", |state| {
        state.space.elements().count() == 2
    })?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("Super+Q closes it", |state| {
        state.space.elements().count() == 1
    })?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("Super+Q closes the last one", |state| {
        state.space.elements().count() == 0
    })?;

    studio.state.handle.insert_idle(|state| {
        for key in [CTRL, ALT, BACKSPACE] {
            state.press_key((key + 8).into(), KeyState::Pressed, InputTime::now());
        }
    });
    let mut rounds = 0;
    studio.event_loop.run(STEP, &mut studio.state, |_| {
        rounds += 1;
        assert!(rounds < 10, "Ctrl+Alt+Backspace did not stop the loop");
    })?;
    println!("ok: Ctrl+Alt+Backspace leaves");
    Ok(())
}

fn check_windows(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let window = studio.state.space.elements().next().unwrap().clone();
    let start = studio.rect(&window);

    studio.tap(&[LOGO, M]);
    let (steps, _) = studio.follow(&window)?;
    assert_eq!(studio.rect(&window), Rectangle::from_size(SIZE.into()));
    assert!(steps > 5, "maximizing jumped in {steps} steps");
    println!("ok: Super+M fills the screen in {steps} steps");

    studio.tap(&[LOGO, M]);
    studio.run(4)?;
    let middle = studio.shown(&window);
    studio.tap(&[LOGO, M]);
    studio.step()?;
    let gap = (studio.shown(&window).size.w - middle.size.w).abs();
    assert!(gap < 400.0, "turning around jumped by {gap}");
    studio.follow(&window)?;
    studio.tap(&[LOGO, F11]);
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window), Rectangle::from_size(SIZE.into()));
    studio.tap(&[LOGO, F11]);
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window), Rectangle::from_size(SIZE.into()));
    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    let back = studio.rect(&window);
    assert_eq!(back.loc, start.loc);
    println!("ok: reversing midway, F11, and restoring to {back:?}");

    let grip = back.loc.to_f64() + Point::from((200.0, 100.0));
    studio.drag(LEFT_BUTTON, grip, (150.0, -80.0).into())?;
    let moved = studio.rect(&window);
    assert_eq!(moved.loc, back.loc + Point::from((150, -80)));
    assert_eq!(moved.size, back.size);
    println!("ok: Super+left drag moves the window");

    let grip = moved.loc.to_f64() + Point::from((20.0, 20.0));
    studio.drag(RIGHT_BUTTON, grip, (-90.0, -60.0).into())?;
    let grown = studio.rect(&window);
    let far = |rect: Rectangle<i32, Logical>| rect.loc + rect.size;
    assert!(grown.size.w > moved.size.w && grown.size.h > moved.size.h);
    assert_eq!(far(grown), far(moved));
    println!("ok: Super+right drag resizes and keeps the opposite corner");

    let other = screen("beside");
    studio.state.space.map_output(&other, (SIZE.0, 0));
    studio.tap(&[LOGO, SHIFT, ALT, RIGHT]);
    studio.follow(&window)?;
    assert_eq!(studio.state.screen_of(&window), Some(other.clone()));
    studio.tap(&[LOGO, ALT, LEFT]);
    assert!(studio.state.pointer_location().x < f64::from(SIZE.0));
    assert_eq!(studio.state.active_window(), None);
    studio.tap(&[LOGO, ALT, RIGHT]);
    assert_eq!(studio.state.active_window(), Some(window.clone()));
    studio.tap(&[LOGO, SHIFT, ALT, LEFT]);
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window), grown);
    studio.state.remove_output(&other);
    println!("ok: throwing a window to the next screen and back, and visiting it");

    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    let grip = Point::from((960.0, 10.0));
    studio.drag(LEFT_BUTTON, grip, (0.0, 200.0).into())?;
    studio.follow(&window)?;
    let torn = studio.rect(&window);
    assert_eq!(torn.size, grown.size);
    assert!(torn.to_f64().contains(grip + Point::from((0.0, 200.0))));
    println!("ok: dragging a filled window tears it off under the pointer");

    studio
        .state
        .move_pointer((600.0, 400.0).into(), InputTime::now());
    Ok(())
}

fn check_snapping(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let window = studio.state.space.elements().next().unwrap().clone();
    let free = studio.rect(&window);
    let half = SIZE.0 / 2;
    let push = [LOGO, SHIFT];

    studio.tap(&[&push[..], &[LEFT]].concat());
    studio.follow(&window)?;
    let left = studio.rect(&window);
    assert!(left.loc.x < 20 && left.loc.x + left.size.w <= half);
    studio.tap(&[&push[..], &[UP]].concat());
    studio.follow(&window)?;
    let corner = studio.rect(&window);
    assert!(corner.loc == left.loc && corner.size.h < SIZE.1 / 2);
    studio.tap(&[&push[..], &[DOWN]].concat());
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window), left);
    studio.tap(&[&push[..], &[RIGHT]].concat());
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window), Rectangle::from_size(SIZE.into()));
    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window), free);
    println!("ok: pushing to halves, corners, the whole screen, and back");

    let grip = free.loc.to_f64() + Point::from((60.0, 40.0));
    let edge = Point::from((f64::from(SIZE.0) - 2.0, 540.0));
    studio.drag(LEFT_BUTTON, grip, edge - grip)?;
    studio.follow(&window)?;
    let right = studio.rect(&window);
    assert!(right.loc.x >= half && right.size.h > 1000);
    assert!(studio.state.preview.is_none());
    let grip = right.loc.to_f64() + Point::from((60.0, 40.0));
    studio.drag(LEFT_BUTTON, grip, (-500.0, 200.0).into())?;
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window).size, free.size);
    println!("ok: dragging to an edge snaps, dragging away restores the size");
    Ok(())
}

fn check_desks(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let output = studio.output.clone();
    let first = studio.state.space.elements().next().unwrap().clone();
    let place = studio.rect(&first);
    let visible = |studio: &Studio| studio.state.space.elements().cloned().collect::<Vec<_>>();
    let desk = |studio: &Studio| studio.state.desks.position(&studio.output);

    studio.tap(&[LOGO, CTRL, DOWN]);
    let steps = studio.slide()?;
    assert!(steps > 5, "the desk jumped in {steps} steps");
    assert_eq!((visible(studio), desk(studio)), (vec![], (1, 2)));
    assert_eq!(studio.state.active_window(), None);
    studio.tap(&[LOGO, T]);
    studio.wait_for("a terminal opens on the second desk", |state| {
        state.space.elements().count() == 1
    })?;
    let second = studio.state.space.elements().next().unwrap().clone();
    assert_ne!(first, second);

    studio.tap(&[LOGO, ONE]);
    let begun = Instant::now();
    while begun.elapsed() < HALFWAY {
        studio.step()?;
    }
    studio.save(&format!("{picture}.sliding.ppm"))?;
    studio.slide()?;
    assert_eq!(
        (visible(studio), desk(studio)),
        (vec![first.clone()], (0, 3))
    );
    assert_eq!(studio.rect(&first), place);
    assert_eq!(studio.state.active_window(), Some(first.clone()));
    println!("ok: Super+1 returns to the first desk with its window in place");

    studio.tap(&[LOGO, TAB]);
    studio.slide()?;
    assert_eq!(studio.state.active_window(), Some(second.clone()));
    studio.tap(&[LOGO, TAB]);
    studio.slide()?;
    assert_eq!(studio.state.active_window(), Some(first.clone()));
    println!("ok: Super+Tab finds the window on the other desk and comes back");

    studio.tap(&[LOGO, SHIFT, TWO]);
    studio.slide()?;
    assert_eq!(visible(studio).len(), 2);
    assert_eq!(studio.rect(&first), place);
    studio.tap(&[LOGO, CTRL, UP]);
    studio.slide()?;
    assert_eq!(desk(studio), (1, 2), "the empty first desk goes away");
    studio.tap(&[LOGO, CTRL, DOWN]);
    studio.slide()?;
    assert_eq!((visible(studio).len(), desk(studio).0), (2, 0));
    println!("ok: carrying a window along, removing the empty desk, and wrapping around");

    let other = screen("spare");
    studio.state.space.map_output(&other, (SIZE.0, 0));
    studio.state.settle_desks();
    studio.tap(&[LOGO, SHIFT, CTRL, DOWN]);
    studio.slide()?;
    assert_eq!(visible(studio).len(), 1);
    let carried = visible(studio).remove(0);
    for _ in 0..2 {
        studio.state.remove_output(&output);
        studio.state.apply_layout(&[(other.clone(), (0, 0).into())]);
        studio.state.settle_desks();
        studio.state.bring_windows_home();
        studio.state.rescue_lost_windows();
        assert_eq!(studio.state.screen_of(&carried), Some(other.clone()));
        let hidden = studio.state.desks.parked().next().unwrap().clone();
        studio.state.reveal(&hidden);
        assert_eq!(studio.state.screen_of(&hidden), Some(other.clone()));

        studio.state.apply_layout(&[
            (output.clone(), (0, 0).into()),
            (other.clone(), (SIZE.0, 0).into()),
        ]);
        studio.state.settle_desks();
        studio.state.bring_windows_home();
        studio.run(60)?;
        assert_eq!(visible(studio), std::slice::from_ref(&carried));
        assert_eq!(studio.state.screen_of(&carried), Some(output.clone()));
        assert_eq!(studio.state.desks.parked().count(), 1);
    }
    println!("ok: desks survive unplugging their monitor and return with it");

    studio.state.remove_output(&other);
    studio.state.settle_desks();
    studio.state.focus(Some(carried.clone()));
    studio.tap(&[LOGO, SHIFT, CTRL, UP]);
    studio.slide()?;
    let extra = visible(studio)
        .into_iter()
        .find(|window| *window != carried);
    studio.state.focus(extra);
    studio.tap(&[LOGO, Q]);
    studio.wait_for("one window is left", |state| {
        state.space.elements().count() == 1
    })?;
    studio
        .state
        .move_pointer((600.0, 400.0).into(), InputTime::now());
    Ok(())
}

fn check_launcher(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let window = studio.state.space.elements().next().unwrap().clone();
    let open = |state: &Euphony| state.commanding_panel().is_some();

    studio.tap(&[LOGO]);
    studio.wait_for("tapping Super opens the launcher", open)?;
    studio.pause(Duration::from_millis(1200))?;
    studio.save(&format!("{picture}.orbit.ppm"))?;
    assert_eq!(studio.state.active_window(), Some(window.clone()));
    studio.tap(&[LOGO, Q]);
    studio.pause(Duration::from_millis(300))?;
    assert_eq!(studio.state.space.elements().count(), 1);
    println!("ok: shortcuts leave the windows behind the launcher alone");
    for _ in 0..30 {
        studio.tap(&[TAB]);
        studio.pause(Duration::from_millis(60))?;
        if studio.photos > 0 {
            break;
        }
    }
    assert!(studio.photos > 0, "the launcher never asked for a preview");
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.preview.ppm"))?;
    println!("ok: the launcher shows a preview of an open window");

    studio.tap(&[S]);
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.search.ppm"))?;
    studio.tap(&[ESCAPE]);
    studio.pause(Duration::from_millis(500))?;
    assert!(open(&studio.state), "Escape closed more than the search");
    println!("ok: typing searches and Escape only closes the search");

    studio.tap(&[LOGO]);
    studio.wait_for("tapping Super again closes it", |state| !open(state))?;
    let keyboard = studio.state.seat.get_keyboard().unwrap();
    assert_eq!(
        keyboard.current_focus().as_ref(),
        Some(window.toplevel().unwrap().wl_surface())
    );

    studio.tap(&[LOGO, CTRL, DOWN]);
    studio.slide()?;
    assert_eq!(studio.state.active_window(), None);
    let folder = std::env::var("XDG_RUNTIME_DIR")?;
    let address = format!("{folder}/euphony-{}", studio.state.socket.display());
    let name = studio.state.name_of(&window).unwrap();
    UnixStream::connect(address)?.write_all(format!("focus {name}\n").as_bytes())?;
    studio.pause(Duration::from_millis(100))?;
    studio.slide()?;
    assert_eq!(studio.state.active_window(), Some(window));
    println!("ok: choosing a window on another desk goes there");
    Ok(())
}

fn check_bar(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let window = studio.state.space.elements().next().unwrap().clone();
    let free = studio.rect(&window);
    let screen = Rectangle::from_size(SIZE.into());
    let output = studio.output.clone();
    let room = move |state: &Euphony| state.work_area(&output).unwrap();

    let mut components = Command::new("euphony-ui")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.wait_for("the bar reserves its space", {
        let room = room.clone();
        move |state| room(state).size.h < SIZE.1
    })?;
    let room = room(&studio.state);
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.notch.ppm"))?;

    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window), room);
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.bar.ppm"))?;
    println!("ok: a maximized window stops below the bar");

    studio.tap(&[LOGO, F11]);
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window), screen);
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.covered.ppm"))?;
    studio.tap(&[LOGO, F11]);
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window), room);
    println!("ok: fullscreen covers the bar and gives it back");

    let click = |studio: &mut Studio, x: f64| {
        let time = InputTime::now();
        studio.state.move_pointer((x, 16.0).into(), time);
        studio
            .state
            .press_button(LEFT_BUTTON, ButtonState::Pressed, time);
        studio
            .state
            .press_button(LEFT_BUTTON, ButtonState::Released, time);
    };
    studio.pause(Duration::from_millis(400))?;
    click(studio, 960.0);
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.calendar.ppm"))?;
    click(studio, 1864.0);
    studio.pause(Duration::from_millis(200))?;
    studio.follow(&window)?;
    assert_eq!(studio.rect(&window), free);
    println!("ok: the button in the bar restores the window");

    check_stars(studio, picture, &window)?;

    studio.tap(&[LOGO, SHIFT, LEFT]);
    studio.follow(&window)?;
    assert!(studio.rect(&window).loc.y >= room.loc.y);
    studio.tap(&[LOGO, T]);
    studio.wait_for("a second window opens", |state| {
        state.space.elements().count() == 2
    })?;
    studio.state.focus(Some(window.clone()));
    studio.pause(Duration::from_millis(500))?;
    click(studio, 1896.0);
    studio.wait_for("the button in the bar closes its window", |state| {
        state.space.elements().count() == 1
    })?;
    assert!(!studio.state.space.elements().any(|other| other == &window));
    components.kill()?;
    components.wait()?;
    studio.pause(Duration::from_millis(200))?;
    studio
        .state
        .move_pointer((600.0, 400.0).into(), InputTime::now());
    Ok(())
}

fn check_stars(studio: &mut Studio, picture: &str, window: &Window) -> Result<(), Box<dyn Error>> {
    let place = studio.rect(window);
    let progress = |studio: &Studio| {
        let flight = studio.state.stars.flights.first();
        flight.map(|flight| flight.progress())
    };
    studio.state.minimize(window);
    assert_eq!(studio.state.space.elements().count(), 0);
    let mut worst = Duration::ZERO;
    for (name, share) in [("shrink", 0.27), ("fly", 0.62), ("near", 0.8)] {
        while progress(studio).is_some_and(|progress| progress < share) {
            let begun = Instant::now();
            studio.step()?;
            worst = worst.max(begun.elapsed());
        }
        studio.save(&format!("{picture}.star-{name}.ppm"))?;
    }
    studio.wait_for("the star reaches the notch", |state| {
        !state.stars.waves.is_empty()
    })?;
    studio.pause(Duration::from_millis(170))?;
    studio.save(&format!("{picture}.star-wave.ppm"))?;
    studio.pause(Duration::from_millis(1200))?;
    assert!(!studio.state.animating());
    studio.save(&format!("{picture}.star-gone.ppm"))?;
    println!("ok: the wave fades and nothing keeps drawing, slowest step {worst:?}");

    let time = InputTime::now();
    studio.state.move_pointer((960.0, 16.0).into(), time);
    studio
        .state
        .press_button(RIGHT_BUTTON, ButtonState::Pressed, time);
    studio
        .state
        .press_button(RIGHT_BUTTON, ButtonState::Released, time);
    studio.wait_for("right-clicking the notch calls the window back", |state| {
        state
            .stars
            .flights
            .first()
            .is_some_and(|flight| flight.progress() < 0.4)
    })?;
    let before = progress(studio).unwrap();
    studio.state.minimize(window);
    studio.step()?;
    let turned = progress(studio).unwrap();
    assert!(
        (turned - before).abs() < 0.1,
        "jumped from {before} to {turned}"
    );
    studio.pause(Duration::from_millis(100))?;
    assert!(progress(studio).unwrap() > turned);
    println!("ok: a star can turn around on its way");

    studio.pause(Duration::from_millis(1500))?;
    studio.tap(&[LOGO, TAB]);
    studio.pause(Duration::from_millis(1500))?;
    assert_eq!(studio.rect(window), place);
    assert_eq!(studio.state.active_window().as_ref(), Some(window));
    println!("ok: Super+Tab restores a minimized window in place");
    Ok(())
}

fn screen(name: &str) -> Output {
    let output = Output::new(
        name.into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Euphony".into(),
            model: "Offscreen".into(),
            serial_number: "0".into(),
        },
    );
    let mode = Mode {
        size: SIZE.into(),
        refresh: REFRESH,
    };
    output.change_current_state(Some(mode), None, None, Some((0, 0).into()));
    output
}

impl Studio {
    fn open(gpu: &str) -> Result<Self, Box<dyn Error>> {
        let event_loop = EventLoop::try_new()?;
        let mut state = Euphony::new(&event_loop, "offscreen")?;
        let device = File::options().read(true).write(true).open(gpu)?;
        let display = unsafe { EGLDisplay::new(GbmDevice::new(device)?)? };
        let mut renderer = unsafe { GlesRenderer::new(EGLContext::new(&display)?)? };
        let target = renderer.create_buffer(Fourcc::Abgr8888, Size::from(SIZE))?;
        let output = screen("offscreen");
        output.create_global::<Euphony>(&state.display);
        state.space.map_output(&output, (0, 0));
        Ok(Self {
            event_loop,
            state,
            renderer,
            target,
            tracker: OutputDamageTracker::from_output(&output),
            output,
            photos: 0,
        })
    }

    fn step(&mut self) -> Result<(), Box<dyn Error>> {
        self.event_loop.dispatch(STEP, &mut self.state)?;
        self.state.advance_motions();
        for photo in std::mem::take(&mut self.state.photos) {
            photo.develop(&mut self.renderer);
            self.photos += 1;
        }
        let elements: Vec<Element<GlesRenderer>> = self
            .state
            .scene()
            .elements(&mut self.renderer, &self.output);
        let mut frame = self.renderer.bind(&mut self.target)?;
        self.tracker
            .render_output(&mut self.renderer, &mut frame, 0, &elements, BACKGROUND)?;
        self.state.send_frames(&self.output);
        self.state.after_events();
        Ok(())
    }

    fn rect(&self, window: &Window) -> Rectangle<i32, Logical> {
        self.state.space.element_geometry(window).unwrap()
    }

    fn shown(&self, window: &Window) -> Rectangle<f64, Logical> {
        self.state
            .motions
            .rect(window)
            .unwrap_or_else(|| self.rect(window).to_f64())
    }

    fn follow(&mut self, window: &Window) -> Result<(u32, f64), Box<dyn Error>> {
        let mut last = self.shown(window);
        let mut largest = 0.0_f64;
        let begun = Instant::now();
        let mut steps = 0;
        while begun.elapsed() < PATIENCE {
            steps += 1;
            self.step()?;
            let now = self.shown(window);
            largest = largest.max((now.loc.x - last.loc.x).abs());
            last = now;
            if self.state.motions.is_empty() {
                self.run(5)?;
                return Ok((steps, largest));
            }
        }
        Err("the window never came to rest".into())
    }

    fn slide(&mut self) -> Result<u32, Box<dyn Error>> {
        let begun = Instant::now();
        let mut steps = 0;
        while begun.elapsed() < PATIENCE {
            steps += 1;
            self.step()?;
            if !self.state.desks.sliding() {
                self.run(5)?;
                return Ok(steps);
            }
        }
        Err("the desk never came to rest".into())
    }

    fn drag(
        &mut self,
        button: u32,
        from: Point<f64, Logical>,
        by: Point<f64, Logical>,
    ) -> Result<(), Box<dyn Error>> {
        self.state.move_pointer(from, InputTime::now());
        self.key(LOGO, KeyState::Pressed);
        self.state
            .press_button(button, ButtonState::Pressed, InputTime::now());
        for step in 1..=20 {
            let share = f64::from(step) / 20.0;
            self.state.move_pointer(
                from + Point::from((by.x * share, by.y * share)),
                InputTime::now(),
            );
            self.step()?;
        }
        self.state
            .press_button(button, ButtonState::Released, InputTime::now());
        self.key(LOGO, KeyState::Released);
        self.run(20)
    }

    fn key(&mut self, key: u32, state: KeyState) {
        self.state
            .press_key((key + 8).into(), state, InputTime::now());
    }

    fn pause(&mut self, time: Duration) -> Result<(), Box<dyn Error>> {
        let begun = Instant::now();
        while begun.elapsed() < time {
            self.step()?;
        }
        Ok(())
    }

    fn run(&mut self, steps: u32) -> Result<(), Box<dyn Error>> {
        for _ in 0..steps {
            self.step()?;
        }
        Ok(())
    }

    fn wait_for(
        &mut self,
        what: &str,
        reached: impl Fn(&Euphony) -> bool,
    ) -> Result<(), Box<dyn Error>> {
        let begun = Instant::now();
        while begun.elapsed() < PATIENCE {
            self.step()?;
            if reached(&self.state) {
                println!("ok: {what}");
                return Ok(());
            }
        }
        Err(format!("never happened: {what}").into())
    }

    fn tap(&mut self, keys: &[u32]) {
        for key in keys {
            self.state
                .press_key((key + 8).into(), KeyState::Pressed, InputTime::now());
        }
        for key in keys.iter().rev() {
            self.state
                .press_key((key + 8).into(), KeyState::Released, InputTime::now());
        }
    }

    fn save(&mut self, path: &str) -> Result<(), Box<dyn Error>> {
        let frame = self.renderer.bind(&mut self.target)?;
        let mapping = self.renderer.copy_framebuffer(
            &frame,
            Rectangle::from_size(Size::from(SIZE)),
            Fourcc::Abgr8888,
        )?;
        let pixels = self.renderer.map_texture(&mapping)?;
        let mut file = File::create(path)?;
        writeln!(file, "P6 {} {} 255", SIZE.0, SIZE.1)?;
        let colors: Vec<u8> = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect();
        file.write_all(&colors)?;
        println!("ok: picture saved to {path}");
        Ok(())
    }
}
