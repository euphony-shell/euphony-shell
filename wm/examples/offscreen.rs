use std::{
    error::Error,
    ffi::OsString,
    fs::{File, Permissions},
    io::Write,
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

use euphony_shell::{
    config::TERMINAL,
    frame::{Element, backdrop},
    input::{LEFT_BUTTON, RIGHT_BUTTON},
    state::Euphony,
    titles::is_titled,
};
use euphony_ui::{
    config::{OWN_BUTTONS_FILE, THEME_FILE},
    lists,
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
    reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as Decoration,
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State,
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

    if command.is_empty() && std::env::var_os("OFFSCREEN_CONFIG").is_none() {
        let folder = std::env::temp_dir().join(format!("offscreen-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("euphony"))?;
        let tools = pretend_tools(&folder)?;
        let status = Command::new(std::env::current_exe()?)
            .args([&gpu, &picture])
            .env("XDG_CONFIG_HOME", &folder)
            .env("PATH", tools)
            .env("OFFSCREEN_CONFIG", "1")
            .status()?;
        std::fs::remove_dir_all(folder)?;
        std::process::exit(status.code().unwrap_or(1));
    }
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
    check_titles(&mut studio, &picture)?;
    check_own_buttons(&mut studio)?;
    check_doors(&mut studio, &picture)?;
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
    studio.expect(&window, Rectangle::from_size(SIZE.into()))?;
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
    studio.expect(&window, Rectangle::from_size(SIZE.into()))?;
    studio.tap(&[LOGO, F11]);
    studio.follow(&window)?;
    studio.expect(&window, Rectangle::from_size(SIZE.into()))?;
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
    let grown = studio.changed(&window, moved.size)?;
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
    studio.expect(&window, grown)?;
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
    studio.expect(&window, left)?;
    studio.tap(&[&push[..], &[RIGHT]].concat());
    studio.follow(&window)?;
    studio.expect(&window, Rectangle::from_size(SIZE.into()))?;
    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    studio.expect(&window, free)?;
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
    studio.expect(&first, place)?;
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
    studio.expect(&first, place)?;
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
    let grip = free.loc.to_f64() + Point::from((60.0, 60.0));
    studio.drag(LEFT_BUTTON, grip, (150.0, 60.0).into())?;
    let free = studio.rect(&window);
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.notch.ppm"))?;

    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    studio.expect(&window, room)?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.bar.ppm"))?;
    println!("ok: a maximized window stops below the bar");

    studio.tap(&[LOGO, F11]);
    studio.follow(&window)?;
    studio.expect(&window, screen)?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.covered.ppm"))?;
    studio.tap(&[LOGO, F11]);
    studio.follow(&window)?;
    studio.expect(&window, room)?;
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
    check_knobs(studio, picture)?;
    check_theme(studio, picture)?;
    click(studio, 1876.0);
    studio.pause(Duration::from_millis(200))?;
    studio.follow(&window)?;
    studio.expect(&window, free)?;
    println!("ok: the button in the bar restores the window");

    check_bar_drag(studio, &window)?;
    check_stars(studio, picture, &window)?;
    check_parallax(studio, picture, &window)?;

    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    studio.expect(&window, room)?;
    studio.tap(&[LOGO, T]);
    studio.wait_for("a second window opens", |state| {
        state.space.elements().count() == 2
    })?;
    studio.state.focus(Some(window.clone()));
    studio.pause(Duration::from_millis(500))?;
    click(studio, 1900.0);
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

    let before = studio.photos;
    studio.tap(&[LOGO]);
    studio.wait_for("the launcher opens beside a minimized window", |state| {
        state.commanding_panel().is_some()
    })?;
    studio.pause(Duration::from_millis(1500))?;
    for _ in 0..30 {
        if studio.photos > before {
            break;
        }
        studio.tap(&[TAB]);
        studio.pause(Duration::from_millis(60))?;
    }
    assert!(studio.photos > before, "a minimized window has no preview");
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.hidden-preview.ppm"))?;
    studio.tap(&[LOGO]);
    studio.wait_for("a minimized window has a preview too", |state| {
        state.commanding_panel().is_none()
    })?;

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
    let since = Instant::now();
    studio.state.minimize(window);
    studio.step()?;
    let turned = progress(studio).unwrap();
    let allowed = 0.1 + since.elapsed().as_secs_f64() / 0.5;
    assert!(
        (turned - before).abs() < allowed,
        "jumped from {before} to {turned}"
    );
    studio.pause(Duration::from_millis(100))?;
    assert!(progress(studio).unwrap() > turned);
    println!("ok: a star can turn around on its way");

    studio.pause(Duration::from_millis(1500))?;
    studio.tap(&[LOGO, TAB]);
    studio.pause(Duration::from_millis(1500))?;
    studio.expect(window, place)?;
    assert_eq!(studio.state.active_window().as_ref(), Some(window));
    println!("ok: Super+Tab restores a minimized window in place");
    Ok(())
}

fn check_titles(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let window = studio.state.space.elements().next().unwrap().clone();
    let free = studio.rect(&window);
    let press = |studio: &mut Studio, at: Point<f64, Logical>, state: ButtonState| {
        studio.state.move_pointer(at, InputTime::now());
        studio
            .state
            .press_button(LEFT_BUTTON, state, InputTime::now());
    };
    let click = |studio: &mut Studio, at: Point<f64, Logical>| {
        press(studio, at, ButtonState::Pressed);
        press(studio, at, ButtonState::Released);
    };
    let on_title = |rect: Rectangle<i32, Logical>, from_right: i32| {
        Point::<f64, Logical>::from((
            f64::from(rect.loc.x + rect.size.w - from_right),
            f64::from(rect.loc.y - 16),
        ))
    };

    studio.pause(Duration::from_millis(500))?;
    studio
        .state
        .move_pointer(on_title(free, 20), InputTime::now());
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.title.ppm"))?;

    let grip = on_title(free, free.size.w - 60);
    press(studio, grip, ButtonState::Pressed);
    for step in 1..=10 {
        let by = f64::from(step) * 12.0;
        studio
            .state
            .move_pointer(grip + Point::from((by, by)), InputTime::now());
        studio.step()?;
    }
    press(
        studio,
        grip + Point::from((120.0, 120.0)),
        ButtonState::Released,
    );
    assert_eq!(studio.rect(&window).loc, free.loc + Point::from((120, 120)));
    println!("ok: dragging the title moves the window");
    studio.pause(Duration::from_millis(500))?;

    let title = on_title(studio.rect(&window), 300);
    click(studio, title);
    click(studio, title);
    studio.follow(&window)?;
    studio.expect(&window, Rectangle::from_size(SIZE.into()))?;
    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    println!("ok: a double click on the title fills the screen");

    studio.tap(&[LOGO, SHIFT, LEFT]);
    studio.follow(&window)?;
    assert!(studio.rect(&window).loc.y >= 32);
    studio.tap(&[LOGO, T]);
    studio.wait_for("another window opens beside it", |state| {
        state.space.elements().count() == 2
    })?;
    let other = studio.state.active_window().unwrap();
    studio.tap(&[LOGO, SHIFT, RIGHT]);
    studio.follow(&other)?;
    studio.pause(Duration::from_millis(400))?;
    studio.save(&format!("{picture}.halves.ppm"))?;

    let edge = studio.rect(&window);
    let grip = Point::from((
        f64::from(edge.loc.x + edge.size.w) + 3.0,
        f64::from(edge.loc.y) + 200.0,
    ));
    press(studio, grip, ButtonState::Pressed);
    studio.step()?;
    press(
        studio,
        grip - Point::from((200.0, 0.0)),
        ButtonState::Released,
    );
    studio.pause(Duration::from_millis(300))?;
    assert_eq!(studio.rect(&window).loc, edge.loc);
    assert!(studio.rect(&window).size.w < edge.size.w - 150);
    println!("ok: dragging the edge of a window resizes it");

    let target = on_title(studio.rect(&other), 20);
    click(studio, target);
    studio.wait_for("the close button in the title works", |state| {
        state.space.elements().count() == 1
    })?;
    let rect = studio.rect(&window);
    let grip = (rect.loc + rect.size.to_point()).to_f64() + Point::from((-60.0, 3.0));
    press(studio, grip, ButtonState::Pressed);
    studio.step()?;
    press(
        studio,
        grip - Point::from((0.0, 400.0)),
        ButtonState::Released,
    );
    studio.pause(Duration::from_millis(300))?;
    let target = on_title(studio.rect(&window), 68);
    click(studio, target);
    studio.wait_for("the minimize button in the title works", |state| {
        state.stars.moving()
    })?;
    studio.pause(Duration::from_millis(1800))?;
    studio.state.reveal(&window);
    studio.pause(Duration::from_millis(1500))?;
    studio
        .state
        .move_pointer((600.0, 400.0).into(), InputTime::now());
    Ok(())
}

fn check_parallax(
    studio: &mut Studio,
    picture: &str,
    first: &Window,
) -> Result<(), Box<dyn Error>> {
    for count in 2..=4 {
        studio.tap(&[LOGO, T]);
        studio.wait_for("one more window for the switcher", move |state| {
            state.space.elements().count() == count
        })?;
        studio.pause(Duration::from_millis(500))?;
    }
    let newest = studio.state.active_window().unwrap();
    let place = studio.rect(&newest);
    studio.key(ALT, KeyState::Pressed);
    studio.tap(&[TAB]);
    assert_eq!(studio.state.active_window(), Some(newest.clone()));
    studio.pause(Duration::from_millis(230))?;
    studio.save(&format!("{picture}.parallax-opening.ppm"))?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.parallax.ppm"))?;
    assert!(!studio.state.parallax.as_ref().unwrap().moving());
    studio.tap(&[TAB]);
    studio.pause(Duration::from_millis(110))?;
    studio.save(&format!("{picture}.parallax-turning.ppm"))?;
    studio.tap(&[TAB]);
    studio.pause(Duration::from_millis(700))?;
    studio.key(ALT, KeyState::Released);
    assert_eq!(studio.state.active_window().as_ref(), Some(first));
    studio.pause(Duration::from_millis(900))?;
    assert!(studio.state.parallax.is_none() && !studio.state.animating());
    studio.expect(&newest, place)?;
    println!("ok: holding Alt and tapping Tab walks around the orbit");

    studio.tap(&[ALT, TAB]);
    assert_eq!(studio.state.active_window(), Some(newest.clone()));
    studio.pause(Duration::from_millis(500))?;
    assert!(studio.state.parallax.is_none());
    println!("ok: a quick Alt+Tab goes straight to the last window");

    studio.key(ALT, KeyState::Pressed);
    studio.tap(&[TAB]);
    studio.pause(Duration::from_millis(400))?;
    studio.tap(&[ESCAPE]);
    studio.key(ALT, KeyState::Released);
    studio.pause(Duration::from_millis(700))?;
    assert_eq!(studio.state.active_window(), Some(newest));
    println!("ok: Escape leaves everything as it was");
    for count in (1..=3).rev() {
        let extra = studio
            .state
            .space
            .elements()
            .find(|window| *window != first)
            .cloned();
        studio.state.focus(extra);
        studio.tap(&[LOGO, Q]);
        studio.wait_for("an extra window closes", move |state| {
            state.space.elements().count() == count
        })?;
    }
    studio.state.focus(Some(first.clone()));
    Ok(())
}

fn check_own_buttons(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let first = studio.state.space.elements().next().unwrap().clone();
    lists::write(OWN_BUTTONS_FILE, &["foot".into()])?;
    studio.tap(&[LOGO, T]);
    studio.wait_for("an application with its own buttons opens", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(500))?;
    let window = studio.state.active_window().unwrap();
    assert!(!is_titled(&window) && is_titled(&first));
    let mode = window
        .toplevel()
        .unwrap()
        .with_committed_state(|state| state.and_then(|state| state.decoration_mode));
    assert_eq!(mode, Some(Decoration::ClientSide));
    let square = |window: &Window| {
        let toplevel = window.toplevel().unwrap();
        toplevel.with_committed_state(|state| {
            state.is_some_and(|state| state.states.contains(State::TiledTop))
        })
    };
    assert!(square(&first) && !square(&window));
    println!("ok: it draws its own title while the others keep ours");
    lists::write(OWN_BUTTONS_FILE, &[])?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("it closes again", |state| {
        state.space.elements().count() == 1
    })?;
    studio.state.focus(Some(first));
    Ok(())
}

fn check_doors(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let first = studio.state.space.elements().next().unwrap().clone();
    studio.pause(Duration::from_millis(600))?;
    studio.save(&format!("{picture}.round.ppm"))?;
    let backdrop = studio.pixel((4, 1060))?;
    let place = studio.rect(&first);
    let top = place.loc.y - 32;
    let far = place.loc + place.size.to_point();
    for corner in [
        (place.loc.x, top),
        (far.x - 1, top),
        (place.loc.x, far.y - 1),
        (far.x - 1, far.y - 1),
    ] {
        assert_eq!(studio.pixel(corner)?, backdrop, "{corner:?} is not round");
    }
    assert_ne!(studio.pixel((place.loc.x + 40, top))?, backdrop);
    assert_ne!(studio.pixel((place.loc.x + 40, far.y - 1))?, backdrop);
    assert_ne!(studio.pixel((place.loc.x - 1, top + 100))?, backdrop);
    println!("ok: windows have round corners and a thin line");

    studio.tap(&[LOGO, T]);
    studio.wait_for("a window grows into view", |state| {
        state.space.elements().count() == 2 && state.doors.moving()
    })?;
    studio.pause(Duration::from_millis(70))?;
    studio.save(&format!("{picture}.door-open.ppm"))?;
    studio.pause(Duration::from_millis(900))?;
    assert!(!studio.state.animating());
    studio.save(&format!("{picture}.round.ppm"))?;

    studio.tap(&[LOGO, Q]);
    studio.wait_for("a closed window fades instead of vanishing", |state| {
        state.space.elements().count() == 1 && !state.doors.ghosts.is_empty()
    })?;
    assert!(studio.state.doors.ghosts[0].title.is_some());
    studio.pause(Duration::from_millis(60))?;
    studio.save(&format!("{picture}.door-close.ppm"))?;
    studio.pause(Duration::from_millis(900))?;
    assert!(!studio.state.animating() && studio.state.doors.ghosts.is_empty());
    println!("ok: and then nothing keeps drawing");
    Ok(())
}

fn pretend_tools(folder: &Path) -> Result<OsString, Box<dyn Error>> {
    let tools = folder.join("tools");
    std::fs::create_dir_all(&tools)?;
    let calls = folder.join("calls");
    for (name, answer) in [
        ("wpctl", "Volume: 0.40"),
        ("nmcli", "enabled"),
        ("bluetoothctl", "Powered: yes"),
        ("busctl", ""),
    ] {
        let path = tools.join(name);
        let calls = calls.display();
        let script = format!("#!/bin/sh\necho \"{name} $*\" >> {calls}\necho \"{answer}\"\n");
        std::fs::write(&path, script)?;
        std::fs::set_permissions(&path, Permissions::from_mode(0o755))?;
    }
    let mut search = tools.into_os_string();
    search.push(":");
    search.push(std::env::var_os("PATH").unwrap_or_default());
    Ok(search)
}

fn check_knobs(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let folder = std::env::var("XDG_CONFIG_HOME")?;
    let calls = || std::fs::read_to_string(format!("{folder}/calls")).unwrap_or_default();
    let time = InputTime::now();
    studio.state.move_pointer((730.0, 231.0).into(), time);
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Pressed, time);
    for x in [780.0, 840.0, 890.5] {
        studio
            .state
            .move_pointer((x, 231.0).into(), InputTime::now());
        studio.pause(Duration::from_millis(30))?;
    }
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Released, time);
    studio.pause(Duration::from_millis(500))?;
    let last = calls();
    let last = last
        .lines()
        .rfind(|call| call.contains("set-volume"))
        .unwrap_or_default();
    assert_eq!(last, "wpctl set-volume @DEFAULT_AUDIO_SINK@ 75%");
    println!("ok: dragging the sound slider changes the volume");

    for (x, y) in [(1110.0, 231.0), (830.0, 275.0)] {
        studio.state.move_pointer((x, y).into(), InputTime::now());
        for state in [ButtonState::Pressed, ButtonState::Released] {
            studio
                .state
                .press_button(LEFT_BUTTON, state, InputTime::now());
        }
        studio.pause(Duration::from_millis(60))?;
    }
    studio.save(&format!("{picture}.knobs.ppm"))?;
    studio.pause(Duration::from_millis(500))?;
    let calls = calls();
    assert!(calls.contains("SetBrightness ssu backlight"), "{calls}");
    assert!(calls.contains("nmcli radio wifi off"), "{calls}");
    println!("ok: brightness and Wi-Fi answer to a click");
    Ok(())
}

fn check_theme(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let before = studio.pixel((700, 100))?;
    let theme = ["accent = #ffb347", "base = #0a2a3a", "opacity = 100"];
    lists::write(THEME_FILE, &theme.map(String::from))?;
    studio.wait_for("saving the theme starts a change of colors", |state| {
        state.themes.moving()
    })?;
    let begun = Instant::now();
    let mut blues = vec![before[2]];
    while begun.elapsed() < Duration::from_millis(1500) {
        studio.step()?;
        let blue = studio.pixel((700, 100))?[2];
        if blues.last() != Some(&blue) {
            blues.push(blue);
        }
    }
    let after = studio.pixel((700, 100))?;
    assert!(blues.is_sorted() && blues.len() > 5, "{blues:?}");
    assert_eq!(after, [10, 42, 58, 255]);
    assert!(!studio.state.animating());
    studio.save(&format!("{picture}.theme.ppm"))?;
    println!("ok: colors glide to the new theme everywhere");
    std::fs::remove_file(lists::locate(THEME_FILE).unwrap())?;
    studio.pause(Duration::from_millis(1200))?;
    let restored = studio.pixel((700, 100))?;
    assert!(
        restored
            .iter()
            .zip(before)
            .all(|(now, old)| now.abs_diff(old) < 3)
    );
    println!("ok: deleting the file brings the original colors back");
    Ok(())
}

fn check_bar_drag(studio: &mut Studio, window: &Window) -> Result<(), Box<dyn Error>> {
    let free = studio.rect(window);
    let press = |studio: &mut Studio, at: (f64, f64), state: ButtonState| {
        studio.state.move_pointer(at.into(), InputTime::now());
        studio
            .state
            .press_button(LEFT_BUTTON, state, InputTime::now());
    };
    studio.tap(&[LOGO, M]);
    studio.follow(window)?;
    studio.pause(Duration::from_millis(500))?;
    press(studio, (400.0, 16.0), ButtonState::Pressed);
    studio.pause(Duration::from_millis(60))?;
    for step in 1..=20 {
        let by = f64::from(step) * 15.0;
        studio
            .state
            .move_pointer((400.0 + by, 16.0 + by).into(), InputTime::now());
        studio.pause(Duration::from_millis(8))?;
    }
    press(studio, (700.0, 316.0), ButtonState::Released);
    studio.pause(Duration::from_millis(700))?;
    let torn = studio.rect(window);
    assert_eq!(torn.size, free.size);
    let title = Rectangle::new(torn.loc - Point::from((0, 32)), (torn.size.w, 32).into());
    assert!(title.contains((700, 316)), "{torn:?} left the pointer");
    println!("ok: dragging the bar tears a maximized window off");

    studio.tap(&[LOGO, M]);
    studio.follow(window)?;
    studio.pause(Duration::from_millis(500))?;
    for state in [
        ButtonState::Pressed,
        ButtonState::Released,
        ButtonState::Pressed,
        ButtonState::Released,
    ] {
        press(studio, (400.0, 16.0), state);
        studio.pause(Duration::from_millis(40))?;
    }
    studio.pause(Duration::from_millis(600))?;
    assert_eq!(studio.rect(window), torn);
    println!("ok: a double click on the bar restores the window");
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
            .render_output(&mut self.renderer, &mut frame, 0, &elements, backdrop())?;
        self.state.send_frames(&self.output);
        self.state.after_events();
        Ok(())
    }

    fn rect(&self, window: &Window) -> Rectangle<i32, Logical> {
        self.state.space.element_geometry(window).unwrap()
    }

    fn expect(
        &mut self,
        window: &Window,
        place: Rectangle<i32, Logical>,
    ) -> Result<(), Box<dyn Error>> {
        let begun = Instant::now();
        while self.rect(window) != place && begun.elapsed() < PATIENCE {
            self.step()?;
        }
        assert_eq!(self.rect(window), place);
        Ok(())
    }

    fn changed(
        &mut self,
        window: &Window,
        from: Size<i32, Logical>,
    ) -> Result<Rectangle<i32, Logical>, Box<dyn Error>> {
        let begun = Instant::now();
        while self.rect(window).size == from && begun.elapsed() < PATIENCE {
            self.step()?;
        }
        self.run(30)?;
        Ok(self.rect(window))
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

    fn pixel(&mut self, at: (i32, i32)) -> Result<[u8; 4], Box<dyn Error>> {
        let frame = self.renderer.bind(&mut self.target)?;
        let place = Rectangle::new(at.into(), (1, 1).into());
        let mapping = self
            .renderer
            .copy_framebuffer(&frame, place, Fourcc::Abgr8888)?;
        let pixels = self.renderer.map_texture(&mapping)?;
        Ok(pixels.as_chunks::<4>().0[0])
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
