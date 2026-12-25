use std::{
    collections::HashMap,
    error::Error,
    ffi::OsString,
    fs::{File, Permissions},
    io::Write,
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};

use euphony_shell::{
    config::{HEALTH_MARK, LOCK_STATE, TERMINAL},
    focus::KeyFocus,
    frame::{Element, backdrop},
    guard::Ward,
    input::{LEFT_BUTTON, RIGHT_BUTTON},
    state::Euphony,
    titles::is_titled,
};
use euphony_ui::{
    config::{OWN_BUTTONS_FILE, THEME_FILE},
    lists,
    power::Power,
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
    reexports::wayland_server::Resource,
    utils::{Logical, Point, Rectangle, Size},
    wayland::idle_inhibit::IdleInhibitHandler,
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
const MUTE: u32 = 113;
const LOUDER: u32 = 115;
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

    let part = std::env::var("OFFSCREEN_PART").unwrap_or_default();
    if command.is_empty() && part.is_empty() {
        return run_parts(&gpu, &picture);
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

    match part.as_str() {
        "windows" => {
            check_windows(&mut studio)?;
            check_snapping(&mut studio)?;
            check_desks(&mut studio, &picture)?;
            check_titles(&mut studio, &picture)?;
            check_own_buttons(&mut studio)?;
            check_doors(&mut studio, &picture)?;
        }
        "bar" => {
            check_launcher(&mut studio, &picture)?;
            return check_bar(&mut studio, &picture);
        }
        "games" => {
            check_games(&mut studio)?;
            check_visits(&mut studio)?;
            return check_frameless(&mut studio);
        }
        "tools" => return check_tools(&mut studio, &picture),
        "crashes" => {
            check_guard(&mut studio)?;
            check_lock(&mut studio, &picture)?;
            assert_eq!(told_lock(), "open");
            println!("ok: the session always knows if the screen is locked");
            check_health(&mut studio)?;
            return check_x11(&mut studio, &picture);
        }
        other => return Err(format!("unknown part: {other}").into()),
    }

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

fn run_parts(gpu: &str, picture: &str) -> Result<(), Box<dyn Error>> {
    let mut running = Vec::new();
    for part in ["windows", "bar", "crashes", "tools", "games"] {
        let folder = std::env::temp_dir().join(format!("offscreen-{}-{part}", std::process::id()));
        std::fs::create_dir_all(folder.join("euphony"))?;
        std::fs::write(
            folder.join("user-dirs.dirs"),
            format!("XDG_PICTURES_DIR=\"{}\"\n", folder.display()),
        )?;
        let child = Command::new("dbus-run-session")
            .args(["--", "sh", "-c"])
            .arg("DBUS_SYSTEM_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS exec \"$0\" \"$@\"")
            .arg(std::env::current_exe()?)
            .args([gpu, &format!("{picture}.{part}")])
            .env("XDG_SESSION_ID", "test")
            .env("EUPHONY_TEST_HELPER", pretend_helper(&folder)?)
            .env("PATH", pretend_tools(&folder)?)
            .env("XDG_CONFIG_HOME", &folder)
            .env(LOCK_STATE, folder.join("lock-state"))
            .env(HEALTH_MARK, folder.join("healthy"))
            .env("OFFSCREEN_PART", part)
            .spawn()?;
        running.push((part, folder, child));
    }
    let mut failed = Vec::new();
    for (part, folder, mut child) in running {
        if !child.wait()?.success() {
            failed.push(part);
        }
        std::fs::remove_dir_all(folder)?;
    }
    if failed.is_empty() {
        println!("every part passed");
        Ok(())
    } else {
        Err(format!("failed: {}", failed.join(", ")).into())
    }
}

fn pretend_helper(folder: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let path = folder.join("helper");
    let script = r#"#!/bin/sh
read -r cookie
echo "PAM_PROMPT_ECHO_OFF Password: "
read -r password
sleep 0.4
if [ "$cookie" = secret-cookie ] && [ "$password" = ls ]; then
    echo SUCCESS
else
    echo FAILURE
fi
"#;
    std::fs::write(&path, script)?;
    std::fs::set_permissions(&path, Permissions::from_mode(0o755))?;
    Ok(path)
}

fn uses_pretend_helper() -> bool {
    if std::env::var_os("EUPHONY_TEST_HELPER").is_none() {
        return false;
    }
    let name = b"EUPHONY_TEST_HELPER";
    std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .find_map(|folder| std::fs::read(folder.join("euphony-ui")).ok())
        .is_some_and(|program| program.windows(name.len()).any(|part| part == name))
}

struct Authority(Mutex<mpsc::Sender<(String, String)>>);

type Details = HashMap<String, zbus::OwnedVariant>;

#[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
impl Authority {
    fn register_authentication_agent(
        &self,
        #[zbus(header)] header: zbus::message::Header<'_>,
        subject: (String, Details),
        _locale: String,
        path: String,
    ) {
        assert_eq!(subject.0, "unix-session");
        let sender = header.sender().unwrap().to_string();
        self.0.lock().unwrap().send((sender, path)).unwrap();
    }
}

struct Polkit {
    connection: zbus::Connection,
    agents: mpsc::Receiver<(String, String)>,
}

impl Polkit {
    fn pretend() -> Result<Self, Box<dyn Error>> {
        let (heard, agents) = mpsc::channel();
        let authority = Authority(Mutex::new(heard));
        let connection = zbus::block_on(
            zbus::connection::Builder::system()
                .name("org.freedesktop.PolicyKit1")
                .serve_at("/org/freedesktop/PolicyKit1/Authority", authority)
                .build(),
        )?;
        Ok(Self { connection, agents })
    }

    fn ask(&self, agent: &(String, String)) -> mpsc::Receiver<Result<(), String>> {
        let (tell, answer) = mpsc::channel();
        let (connection, (name, path)) = (self.connection.clone(), agent.clone());
        std::thread::spawn(move || {
            let user = std::fs::metadata("/proc/self").unwrap().uid();
            let identity = HashMap::from([("uid", zbus::Variant::from(user))]);
            let message = "Authentication is needed to install the update that keeps this computer safe from strangers";
            let done = zbus::block_on(connection.call_method(
                Some(name.as_str()),
                path.as_str(),
                Some("org.freedesktop.PolicyKit1.AuthenticationAgent"),
                "BeginAuthentication",
                &(
                    "org.euphony.test",
                    message,
                    "",
                    HashMap::<String, String>::new(),
                    "secret-cookie",
                    vec![("unix-user", identity)],
                ),
            ));
            let _ = tell.send(done.map(|_| ()).map_err(|error| error.to_string()));
        });
        answer
    }
}

fn check_password(
    studio: &mut Studio,
    picture: &str,
    polkit: &Polkit,
    window: &Window,
) -> Result<(), Box<dyn Error>> {
    let agent = polkit.agents.recv_timeout(PATIENCE)?;
    if !uses_pretend_helper() {
        println!("skipped: this euphony-ui would check passwords for real");
        return Ok(());
    }
    let keyboard = studio.state.seat.get_keyboard().unwrap();
    let asking = |state: &Euphony| state.commanding_panel().is_some();

    let answer = polkit.ask(&agent);
    studio.wait_for("a password dialog takes the keyboard", asking)?;
    studio.pause(Duration::from_millis(900))?;
    assert_ne!(keyboard.current_focus(), KeyFocus::of(window));
    studio.save(&format!("{picture}.asking.ppm"))?;
    for key in [S, S, S] {
        studio.tap(&[key]);
    }
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.password.ppm"))?;
    studio.tap(&[ENTER]);
    studio.pause(Duration::from_millis(1500))?;
    studio.save(&format!("{picture}.refused.ppm"))?;
    assert!(asking(&studio.state));
    assert!(answer.try_recv().is_err());
    println!("ok: a wrong password asks again");
    for key in [L, S, S, BACKSPACE, ENTER] {
        studio.tap(&[key]);
    }
    studio.wait_for("the right one closes it", |state| !asking(state))?;
    assert_eq!(answer.recv_timeout(PATIENCE)?, Ok(()));
    studio.pause(Duration::from_millis(900))?;
    assert_eq!(keyboard.current_focus(), KeyFocus::of(window));
    println!("ok: the application is allowed and the keyboard returns");

    for keys in [[ESCAPE], [LOGO]] {
        let answer = polkit.ask(&agent);
        studio.wait_for("another dialog opens", asking)?;
        studio.pause(Duration::from_millis(600))?;
        studio.tap(&[S]);
        studio.tap(&keys);
        studio.wait_for("it can be cancelled", |state| !asking(state))?;
        let refused = answer.recv_timeout(PATIENCE)?.unwrap_err();
        assert!(
            refused.contains("Cancelled") || refused.contains("closed"),
            "{refused}"
        );
        studio.pause(Duration::from_millis(1300))?;
    }
    let answer = polkit.ask(&agent);
    studio.wait_for("one more dialog opens", asking)?;
    for _ in 0..3 {
        studio.tap(&[S]);
        studio.tap(&[ENTER]);
        studio.pause(Duration::from_millis(1100))?;
    }
    assert!(!asking(&studio.state));
    assert!(answer.recv_timeout(PATIENCE)?.is_err());
    println!("ok: three wrong passwords end it");
    Ok(())
}

fn check_tools(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let window = studio.state.space.elements().next().unwrap().clone();
    let output = studio.output.clone();
    let mut components = Command::new("euphony-ui")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.wait_for("the bar appears for the tools", move |state| {
        state.work_area(&output).unwrap().size.h < SIZE.1
    })?;
    let checked = check_levels(studio, picture, &window)
        .and_then(|()| check_camera(studio, picture))
        .and_then(|()| check_power(studio, picture));
    components.kill()?;
    components.wait()?;
    checked
}

fn check_camera(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME")?).join("Screenshots");
    let open = |state: &Euphony| state.commanding_panel().is_some();
    let closed = |state: &Euphony| state.commanding_panel().is_none();
    let taken = || -> Vec<PathBuf> {
        let mut files: Vec<_> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        files.sort();
        files
    };
    let size = |path: &Path| -> Result<(u32, u32), Box<dyn Error>> {
        let bytes = std::fs::read(path)?;
        let number = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        Ok((number(16), number(20)))
    };
    studio
        .state
        .move_pointer((400.0, 300.0).into(), InputTime::now());
    studio.pause(Duration::from_millis(300))?;
    studio.save(&format!("{picture}.before.ppm"))?;
    let bright = studio.pixel((1500, 900))?;
    studio.tap(&[LOGO, CTRL, S]);
    studio.wait_for("Super+Ctrl+S opens the camera", open)?;
    let mut shades = Vec::new();
    for _ in 0..60 {
        shades.push(studio.pixel((1500, 900))?[2]);
        studio.pause(Duration::from_millis(8))?;
    }
    shades.dedup();
    assert!(shades.len() > 4, "the shade jumped: {shades:?}");
    studio.save(&format!("{picture}.camera.ppm"))?;
    let shaded = studio.pixel((1500, 900))?;
    assert!(shaded[2] < bright[2], "{bright:?} {shades:?}");
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Pressed, InputTime::now());
    for step in 1..=20 {
        let share = f64::from(step) / 20.0;
        let at = (400.0 + 600.0 * share, 300.0 + 400.0 * share);
        studio.state.move_pointer(at.into(), InputTime::now());
        studio.pause(Duration::from_millis(16))?;
    }
    studio.pause(Duration::from_millis(400))?;
    studio.save(&format!("{picture}.selecting.ppm"))?;
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    studio.wait_for("choosing an area closes the camera", closed)?;
    check_unfolding(studio)?;
    studio.save(&format!("{picture}.saved.ppm"))?;
    let files = taken();
    assert_eq!(files.len(), 1);
    assert_eq!(size(&files[0])?, (600, 400));
    std::fs::copy(&files[0], format!("{picture}.cut.png"))?;
    println!("ok: the chosen area is saved");

    let mut paste = Command::new("wl-paste")
        .args(["--type", "image/png"])
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .stdout(File::create(format!("{picture}.pasted.png"))?)
        .spawn()?;
    let begun = Instant::now();
    let finished = loop {
        studio.step()?;
        match paste.try_wait()? {
            Some(status) => break status.success(),
            None if begun.elapsed() > PATIENCE => {
                paste.kill()?;
                break paste.wait()?.success();
            }
            None => {}
        }
    };
    assert!(finished, "nothing was pasted");
    assert_eq!(
        std::fs::read(format!("{picture}.pasted.png"))?,
        std::fs::read(&files[0])?
    );
    println!("ok: the picture can be pasted");

    studio.tap(&[LOGO, CTRL, S]);
    studio.wait_for("the camera opens again", open)?;
    studio.pause(Duration::from_millis(300))?;
    studio.tap(&[ESCAPE]);
    studio.wait_for("Esc leaves the camera", closed)?;
    studio.pause(Duration::from_millis(300))?;
    assert_eq!(taken().len(), 1);
    studio.tap(&[LOGO, CTRL, S]);
    studio.wait_for("the camera opens a third time", open)?;
    studio.pause(Duration::from_millis(300))?;
    studio.tap(&[LOGO]);
    studio.wait_for("Super leaves the camera", closed)?;
    studio.pause(Duration::from_millis(1200))?;
    studio.tap(&[LOGO, CTRL, S]);
    studio.wait_for("the camera opens a last time", open)?;
    studio.pause(Duration::from_millis(300))?;
    studio.tap(&[ENTER]);
    studio.wait_for("Enter closes the camera", closed)?;
    check_unfolding(studio)?;
    let files = taken();
    assert_eq!(files.len(), 2);
    assert_eq!(size(&files[1])?, (SIZE.0 as u32, SIZE.1 as u32));
    println!("ok: Enter takes the whole screen");
    Ok(())
}

fn check_caret(studio: &mut Studio, at: (i32, i32)) -> Result<(), Box<dyn Error>> {
    let mut shades = Vec::new();
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(2500) {
        studio.step()?;
        shades.push(i32::from(studio.pixel(at)?[0]));
    }
    shades.dedup();
    let (low, high) = (shades.iter().min().unwrap(), shades.iter().max().unwrap());
    let middle = (low + high) / 2;
    let crossings = shades
        .windows(2)
        .filter(|pair| (pair[0] > middle) != (pair[1] > middle))
        .count();
    assert!(high - low > 60, "the caret does not show: {shades:?}");
    assert!((3..=5).contains(&crossings), "{crossings}: {shades:?}");
    assert!(shades.len() > 15, "the caret flickers: {shades:?}");
    println!("ok: the caret blinks softly, {crossings} turns in 2.5 seconds");
    Ok(())
}

fn check_power(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let folder = std::env::var("XDG_CONFIG_HOME")?;
    let asked = |action: &str| {
        let calls = std::fs::read_to_string(format!("{folder}/calls")).unwrap_or_default();
        calls
            .matches(&format!("login1.Manager {action} b false"))
            .count()
    };
    let point = |studio: &mut Studio, x: f64, y: f64| {
        studio.state.move_pointer((x, y).into(), InputTime::now());
    };
    let click = |studio: &mut Studio, x: f64, y: f64| {
        studio.state.move_pointer((x, y).into(), InputTime::now());
        for state in [ButtonState::Pressed, ButtonState::Released] {
            studio
                .state
                .press_button(LEFT_BUTTON, state, InputTime::now());
        }
    };
    let choose = |studio: &mut Studio, power: Power| {
        let [x, y, across, down] = power.frame(SIZE.0 as f32).map(f64::from);
        click(studio, x + across / 2.0, y + down / 2.0);
    };
    let wait = |studio: &mut Studio, time| studio.pause(Duration::from_millis(time));
    point(studio, 600.0, 600.0);
    wait(studio, 6000)?;
    let empty = studio.pixel((720, 200))?;

    point(studio, 960.0, 16.0);
    wait(studio, 100)?;
    point(studio, 600.0, 600.0);
    wait(studio, 700)?;
    assert_eq!(studio.pixel((720, 200))?, empty);
    println!("ok: passing over the clock opens nothing");
    point(studio, 960.0, 16.0);
    wait(studio, 350)?;
    click(studio, 960.0, 16.0);
    wait(studio, 700)?;
    assert_ne!(studio.pixel((720, 200))?, empty);
    println!("ok: resting on the clock opens it, and a click right after keeps it open");
    click(studio, 960.0, 16.0);
    wait(studio, 100)?;
    point(studio, 961.0, 16.0);
    wait(studio, 900)?;
    assert_eq!(studio.pixel((720, 200))?, empty);
    println!("ok: a click closes it and it stays closed");

    point(studio, 600.0, 600.0);
    wait(studio, 100)?;
    point(studio, 960.0, 16.0);
    wait(studio, 900)?;
    choose(studio, Power::Restart);
    wait(studio, 500)?;
    studio.save(&format!("{picture}.power.ppm"))?;
    assert_eq!(asked("Reboot"), 0);
    choose(studio, Power::ShutDown);
    wait(studio, 3600)?;
    choose(studio, Power::ShutDown);
    wait(studio, 300)?;
    assert_eq!((asked("Reboot"), asked("PowerOff")), (0, 0));
    println!("ok: one click never restarts or shuts down");
    choose(studio, Power::ShutDown);
    wait(studio, 300)?;
    assert_eq!((asked("Reboot"), asked("PowerOff")), (0, 1));
    println!("ok: the second click does");

    point(studio, 600.0, 600.0);
    wait(studio, 600)?;
    point(studio, 960.0, 16.0);
    wait(studio, 900)?;
    choose(studio, Power::Suspend);
    wait(studio, 300)?;
    assert_eq!(asked("Suspend"), 1);
    point(studio, 600.0, 600.0);
    wait(studio, 600)?;
    point(studio, 960.0, 16.0);
    wait(studio, 900)?;
    choose(studio, Power::Lock);
    studio.wait_for("the lock button locks the screen", |state| {
        state.lock.is_confirmed()
    })?;
    wait(studio, 500)?;
    signal("-USR1", studio.state.guard.process(Ward::Locker).unwrap())?;
    studio.wait_for("and it opens again", |state| {
        !state.lock.is_on() && !state.lock.moving()
    })
}

fn check_unfolding(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let empty = backdrop().map(|channel| (channel * 255.0).round() as u8);
    let mut heights = Vec::new();
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(1200) {
        studio.step()?;
        let mut height = 0;
        while height < 120 && studio.pixel((860, height))? != empty {
            height += 3;
        }
        heights.push(height);
    }
    heights.dedup();
    assert!(heights.len() > 5, "the note jumped: {heights:?}");
    println!("ok: the note unfolds after the camera is gone: {heights:?}");
    Ok(())
}

fn check_levels(studio: &mut Studio, picture: &str, window: &Window) -> Result<(), Box<dyn Error>> {
    let folder = std::env::var("XDG_CONFIG_HOME")?;
    let count = |call: &str| {
        let calls = std::fs::read_to_string(format!("{folder}/calls")).unwrap_or_default();
        calls.matches(call).count()
    };
    let louder = "set-volume @DEFAULT_AUDIO_SINK@ 45%";
    studio
        .state
        .move_pointer((600.0, 700.0).into(), InputTime::now());
    studio.pause(Duration::from_millis(600))?;
    let empty = studio.pixel((830, 38))?;
    let before = count(louder);
    studio.tap(&[LOUDER]);
    studio.pause(Duration::from_millis(900))?;
    assert_eq!(count(louder), before + 1);
    assert_ne!(studio.pixel((830, 38))?, empty);
    studio.save(&format!("{picture}.level.ppm"))?;
    println!("ok: the volume key changes the sound and shows it");
    studio.pause(Duration::from_millis(1800))?;
    assert_eq!(studio.pixel((830, 38))?, empty);
    println!("ok: the level leaves by itself");

    studio.tap(&[LOGO, F11]);
    studio.follow(window)?;
    studio.pause(Duration::from_millis(700))?;
    let covered = studio.pixel((830, 38))?;
    studio.key(LOUDER, KeyState::Pressed);
    studio.pause(Duration::from_millis(1300))?;
    assert_ne!(studio.pixel((830, 38))?, covered);
    studio.key(LOUDER, KeyState::Released);
    let steps = count("wpctl set-volume");
    assert!(steps >= before + 4, "{steps}");
    studio.pause(Duration::from_millis(400))?;
    let steps = count("wpctl set-volume");
    studio.pause(Duration::from_millis(2000))?;
    assert_eq!(count("wpctl set-volume"), steps);
    println!("ok: a held key repeats above a fullscreen window and stops");
    studio.tap(&[MUTE]);
    studio.pause(Duration::from_millis(300))?;
    assert_eq!(count("set-mute @DEFAULT_AUDIO_SINK@ toggle"), 1);
    studio.tap(&[LOGO, F11]);
    studio.follow(window)?;
    studio.pause(Duration::from_millis(2300))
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

    studio
        .state
        .move_pointer((600.0, 700.0).into(), InputTime::now());
    for state in [ButtonState::Pressed, ButtonState::Released] {
        studio
            .state
            .press_button(RIGHT_BUTTON, state, InputTime::now());
    }
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.caret.ppm"))?;
    check_caret(studio, (634, 723))?;
    for _ in 0..45 {
        studio.tap(&[S]);
    }
    studio.pause(Duration::from_millis(400))?;
    studio.save(&format!("{picture}.long.ppm"))?;
    studio.tap(&[ESCAPE]);
    studio.pause(Duration::from_millis(500))?;

    studio.tap(&[LOGO]);
    studio.wait_for("tapping Super again closes it", |state| !open(state))?;
    let keyboard = studio.state.seat.get_keyboard().unwrap();
    assert_eq!(keyboard.current_focus(), KeyFocus::of(&window));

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

fn signal(name: &str, pid: u32) -> Result<(), Box<dyn Error>> {
    let status = Command::new("kill")
        .args([name, &pid.to_string()])
        .status()?;
    assert!(status.success(), "cannot send {name} to {pid}");
    Ok(())
}

fn check_guard(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let first = studio.state.space.elements().next().unwrap().clone();
    let output = studio.output.clone();
    let has_bar = move |state: &Euphony| state.work_area(&output).unwrap().size.h < SIZE.1;

    studio.state.start(Ward::Components);
    studio.wait_for("the WM starts Horizon", &has_bar)?;
    for crash in 1..=3 {
        let old = studio.state.guard.process(Ward::Components).unwrap();
        signal("-KILL", old)?;
        studio.wait_for(&format!("Horizon returns after crash {crash}"), |state| {
            has_bar(state)
                && state
                    .guard
                    .process(Ward::Components)
                    .is_some_and(|new| new != old)
        })?;
    }
    signal(
        "-KILL",
        studio.state.guard.process(Ward::Components).unwrap(),
    )?;
    studio.wait_for("a Horizon that keeps crashing is left alone", |state| {
        state.guard.gave_up(Ward::Components) && !has_bar(state)
    })?;
    studio.pause(Duration::from_millis(1500))?;
    assert_eq!(studio.state.guard.process(Ward::Components), None);
    assert_eq!(studio.state.space.elements().count(), 1);

    studio.tap(&[LOGO]);
    studio.wait_for("Super brings Horizon back with the launcher", |state| {
        has_bar(state) && state.commanding_panel().is_some()
    })?;
    studio.pause(Duration::from_millis(700))?;
    let panel = studio.state.commanding_panel().unwrap();
    let launcher = panel.client().unwrap();
    let launcher = launcher.get_credentials(&studio.state.display)?.pid;
    signal("-STOP", launcher.try_into()?)?;
    studio.tap(&[LOGO]);
    studio.pause(Duration::from_millis(500))?;
    assert!(studio.state.commanding_panel().is_some());
    studio.wait_for("Super gets rid of a frozen launcher", |state| {
        state.commanding_panel().is_none()
    })?;
    let keyboard = studio.state.seat.get_keyboard().unwrap();
    assert_eq!(keyboard.current_focus(), KeyFocus::of(&first));

    studio.tap(&[LOGO, T]);
    studio.wait_for("a terminal opens to be frozen", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(500))?;
    let frozen = studio.state.active_window().unwrap();
    assert_ne!(frozen, first);
    let client = frozen.toplevel().unwrap().wl_surface().client().unwrap();
    let pid = client.get_credentials(&studio.state.display)?.pid;
    signal("-STOP", pid.try_into()?)?;
    studio.tap(&[LOGO, Q]);
    studio.pause(Duration::from_millis(500))?;
    studio.tap(&[LOGO, Q]);
    studio.pause(Duration::from_millis(1800))?;
    assert_eq!(studio.state.space.elements().count(), 2);
    println!("ok: two quick presses never force a window to close");
    studio.tap(&[LOGO, Q]);
    studio.wait_for("a later press ends the frozen window only", |state| {
        state.space.elements().count() == 1
    })?;
    assert!(studio.state.space.elements().any(|window| window == &first));

    for _ in 0..4 {
        if let Some(pid) = studio.state.guard.process(Ward::Components) {
            signal("-KILL", pid)?;
        }
        studio.pause(Duration::from_millis(1400))?;
    }
    assert!(
        studio.state.guard.gave_up(Ward::Components)
            && studio.state.guard.process(Ward::Components).is_none()
    );
    studio.state.focus(Some(first));
    studio
        .state
        .move_pointer((600.0, 400.0).into(), InputTime::now());
    studio.run(20)
}

fn check_health(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let mark = PathBuf::from(std::env::var_os(HEALTH_MARK).ok_or("no health mark")?);
    let after = Duration::from_millis(300);
    studio.state.prove_health(after);
    std::thread::sleep(after * 2);
    assert!(!mark.exists(), "a frozen WM was marked as healthy");
    studio.pause(after)?;
    assert!(mark.exists(), "a working WM was not marked as healthy");
    println!("ok: only a WM that responds is marked as healthy");
    Ok(())
}

fn told_lock() -> String {
    std::env::var(LOCK_STATE)
        .ok()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default()
}

fn check_lock(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let window = studio.state.space.elements().next().unwrap().clone();
    let keyboard = studio.state.seat.get_keyboard().unwrap();
    let inside = studio.rect(&window).loc + Point::from((40, 200));
    let wall = backdrop().map(|channel| (channel * 255.0).round() as u8);
    let hidden = |pixel: [u8; 4]| {
        let near = |a: u8, b: u8| a.abs_diff(b) <= 1;
        let same = near(pixel[0], wall[0]) && near(pixel[1], wall[1]) && near(pixel[2], wall[2]);
        let swapped = near(pixel[0], wall[2]) && near(pixel[1], wall[1]) && near(pixel[2], wall[0]);
        same || swapped
    };
    let content = studio.pixel((inside.x, inside.y))?;

    studio.tap(&[LOGO, ESCAPE]);
    let mut halfway = 0;
    let begun = Instant::now();
    while !studio.state.lock.is_confirmed() {
        studio.step()?;
        let alpha = studio.state.lock.alpha();
        halfway += u32::from(alpha > 0.05 && alpha < 0.95);
        assert!(begun.elapsed() < PATIENCE, "the screen never locked");
        if studio.state.lock.is_on() {
            assert_ne!(keyboard.current_focus(), KeyFocus::of(&window));
            assert_eq!(told_lock(), "locked");
        }
    }
    assert!(studio.state.lock.hides_everything());
    assert!(halfway >= 3, "the lock appeared at once");
    println!("ok: Super+Escape fades into the lock, which waits until all is hidden");
    studio.pause(Duration::from_millis(600))?;
    studio.save(&format!("{picture}.lock.ppm"))?;
    assert!(hidden(studio.pixel((inside.x, inside.y))?));
    let pointer = studio.state.pointer_location().to_i32_round::<i32>();
    assert!(
        hidden(studio.pixel((pointer.x + 3, pointer.y + 5))?),
        "the pointer stays on the lock screen"
    );
    let locker = |state: &Euphony| state.lock_target().map(KeyFocus::Surface);
    assert!(locker(&studio.state).is_some());
    assert_eq!(keyboard.current_focus(), locker(&studio.state));

    let count = studio.state.space.elements().count();
    for keys in [&[LOGO, T][..], &[LOGO, Q], &[ALT, TAB], &[LOGO], &[LOGO, M]] {
        studio.tap(keys);
        studio.pause(Duration::from_millis(150))?;
    }
    let time = InputTime::now();
    let aside = inside + Point::from((200, 60));
    studio.state.move_pointer(aside.to_f64(), time);
    for state in [ButtonState::Pressed, ButtonState::Released] {
        studio.state.press_button(LEFT_BUTTON, state, time);
    }
    let address = format!(
        "{}/euphony-{}",
        std::env::var("XDG_RUNTIME_DIR")?,
        studio.state.socket.display()
    );
    let name = studio.state.name_of(&window).unwrap();
    UnixStream::connect(address)?.write_all(format!("focus {name}\nclose {name}\n").as_bytes())?;
    studio.state.focus(Some(window.clone()));
    studio.pause(Duration::from_millis(800))?;
    assert_eq!(studio.state.space.elements().count(), count);
    assert!(studio.state.commanding_panel().is_none());
    assert_eq!(keyboard.current_focus(), locker(&studio.state));
    assert!(hidden(studio.pixel((inside.x, inside.y))?));
    println!("ok: shortcuts, clicks and requests do nothing while locked");

    let old = studio.state.guard.process(Ward::Locker).unwrap();
    signal("-KILL", old)?;
    let begun = Instant::now();
    loop {
        studio.step()?;
        assert!(studio.state.lock.is_on());
        assert_ne!(keyboard.current_focus(), KeyFocus::of(&window));
        assert!(hidden(studio.pixel((inside.x, inside.y))?));
        let new = studio.state.guard.process(Ward::Locker);
        if new.is_some_and(|new| new != old) && locker(&studio.state).is_some() {
            break;
        }
        assert!(begun.elapsed() < PATIENCE, "the locker never came back");
    }
    println!("ok: a crashed locker returns and nothing is shown in between");

    studio.pause(Duration::from_millis(500))?;
    assert_eq!(keyboard.current_focus(), locker(&studio.state));
    signal("-USR1", studio.state.guard.process(Ward::Locker).unwrap())?;
    studio.wait_for("unlocking gives the desktop back", |state| {
        !state.lock.is_on() && !state.lock.moving()
    })?;
    studio.pause(Duration::from_millis(500))?;
    assert_eq!(keyboard.current_focus(), KeyFocus::of(&window));
    assert_eq!(studio.pixel((inside.x, inside.y))?, content);
    assert_eq!(studio.state.guard.process(Ward::Locker), None);
    println!("ok: the same window has the keyboard again");

    studio.state.cover_for_sleep();
    studio.step()?;
    assert!(studio.state.lock.hides_everything());
    assert!(hidden(studio.pixel((inside.x, inside.y))?));
    println!("ok: everything is hidden in the first frame before sleep");
    studio.wait_for("the locker arrives behind the cover", |state| {
        locker(state).is_some() && !state.lock.moving()
    })?;
    studio.pause(Duration::from_millis(500))?;
    signal("-USR1", studio.state.guard.process(Ward::Locker).unwrap())?;
    studio.wait_for("it unlocks after sleep", |state| {
        !state.lock.is_on() && !state.lock.moving()
    })?;

    studio.state.lock_when_idle(Duration::from_millis(1500));
    studio.pause(Duration::from_millis(1000))?;
    studio.state.idle.touched();
    studio.pause(Duration::from_millis(1000))?;
    assert!(!studio.state.lock.is_on());
    println!("ok: using the computer puts off the automatic lock");
    let surface = window.toplevel().unwrap().wl_surface().clone();
    studio.state.inhibit(surface.clone());
    studio.pause(Duration::from_millis(2500))?;
    assert!(!studio.state.lock.is_on());
    println!("ok: a playing video keeps the screen unlocked");
    studio.state.uninhibit(surface);
    studio.wait_for("the screen locks by itself", |state| {
        state.lock.is_confirmed()
    })?;
    studio.pause(Duration::from_millis(500))?;
    signal("-USR1", studio.state.guard.process(Ward::Locker).unwrap())?;
    studio.wait_for("it opens again", |state| {
        !state.lock.is_on() && !state.lock.moving()
    })?;
    studio
        .state
        .inhibit(window.toplevel().unwrap().wl_surface().clone());
    studio
        .state
        .move_pointer((600.0, 400.0).into(), InputTime::now());
    studio.run(20)
}

fn check_bar(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let window = studio.state.space.elements().next().unwrap().clone();
    let free = studio.rect(&window);
    let screen = Rectangle::from_size(SIZE.into());
    let output = studio.output.clone();
    let room = move |state: &Euphony| state.work_area(&output).unwrap();

    let polkit = Polkit::pretend()?;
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
    check_notes(studio, picture)?;
    check_password(studio, picture, &polkit, &window)?;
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
        ("bluetoothctl", ""),
        ("busctl", "b true"),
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
    let rises = blues
        .windows(2)
        .all(|pair| pair[1].saturating_add(1) >= pair[0]);
    assert!(rises && blues.len() > 5, "{blues:?}");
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

fn check_games(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let desk = studio.state.space.elements().next().unwrap().clone();
    let folder = std::env::var("XDG_CONFIG_HOME")?;
    let script = format!("{folder}/game.py");
    std::fs::write(&script, include_str!("pretend_game.py"))?;
    for driver in ["wayland", "x11"] {
        let notes = format!("{folder}/{driver}");
        let said = || -> (i32, i32) {
            let text = std::fs::read_to_string(&notes).unwrap_or_default();
            let mut numbers = text.split(' ').map(|number| number.parse().unwrap_or(-1));
            (numbers.next().unwrap_or(-1), numbers.next().unwrap_or(-1))
        };
        let turn = |studio: &mut Studio, by: (f64, f64)| -> Result<(), Box<dyn Error>> {
            for _ in 0..100 {
                studio
                    .state
                    .nudge_pointer(by.into(), by.into(), InputTime::now());
                studio.step()?;
            }
            studio.pause(Duration::from_millis(200))
        };
        studio.state.launch(&format!(
            "env DBUS_SESSION_BUS_ADDRESS=disabled: SDL_VIDEODRIVER={driver} python3 {script} {notes}"
        ));
        studio.wait_for(&format!("a game opens through {driver}"), |state| {
            state.space.elements().count() == 2
        })?;
        studio.pause(Duration::from_millis(1200))?;
        let window = studio.state.active_window().unwrap();
        assert_ne!(window, desk);
        let rect = studio.rect(&window);
        let middle = (rect.loc + Point::from((rect.size.w / 2, rect.size.h / 2))).to_f64();
        studio.state.move_pointer(middle, InputTime::now());
        studio.pause(Duration::from_millis(300))?;

        let (_, before) = said();
        turn(studio, (40.0, 0.0))?;
        assert_eq!(studio.state.pointer_location(), middle, "{driver}");
        let turned = said().1 - before;
        assert!((3900..=4100).contains(&turned), "{driver}: {turned}");
        studio
            .state
            .press_button(LEFT_BUTTON, ButtonState::Pressed, InputTime::now());
        turn(studio, (-40.0, 0.0))?;
        studio
            .state
            .press_button(LEFT_BUTTON, ButtonState::Released, InputTime::now());
        assert_eq!(studio.state.pointer_location(), middle, "{driver}");
        assert!((said().1 - before).abs() < 100, "{driver}: {:?}", said());
        println!("ok: {driver}: a game turns without end while the pointer stays");

        studio.state.focus(Some(desk.clone()));
        studio.pause(Duration::from_millis(200))?;
        turn(studio, (0.0, 1.0))?;
        assert_ne!(studio.state.pointer_location(), middle, "{driver}");
        studio.state.focus(Some(window.clone()));
        studio.state.move_pointer(middle, InputTime::now());
        studio.pause(Duration::from_millis(400))?;
        turn(studio, (40.0, 0.0))?;
        assert_eq!(studio.state.pointer_location(), middle, "{driver}");
        println!("ok: {driver}: leaving the game frees the pointer, returning holds it");

        studio.tap(&[S]);
        studio.pause(Duration::from_millis(400))?;
        assert_eq!(said().0, 1);
        turn(studio, (40.0, 0.0))?;
        let at = studio.state.pointer_location();
        let edge = f64::from(rect.loc.x + rect.size.w);
        assert!(
            (edge - 3.0..edge).contains(&at.x),
            "{driver}: {at:?} {edge}"
        );
        println!("ok: {driver}: a confined pointer reaches the edge and stops there");
        studio.tap(&[S]);
        studio.pause(Duration::from_millis(400))?;
        turn(studio, (40.0, 0.0))?;
        assert!(studio.state.pointer_location().x > edge + 50.0, "{driver}");
        println!("ok: {driver}: the pointer is free again");

        studio.state.focus(Some(window));
        studio.tap(&[LOGO, Q]);
        studio.wait_for(&format!("the {driver} game closes"), |state| {
            state.space.elements().count() == 1
        })?;
    }
    Ok(())
}

fn check_visits(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(std::env::var_os("XDG_CONFIG_HOME").ok_or("no folder")?);
    let (script, report) = (folder.join("visits.py"), folder.join("visits"));
    std::fs::write(&script, include_str!("pretend_visits.py"))?;
    let (script, shown) = (script.display(), report.display());
    studio.state.launch(&format!("python3 {script} {shown}"));
    let ended = || std::fs::read_to_string(&report).unwrap_or_default();
    let begun = Instant::now();
    while ended().is_empty() {
        studio.step()?;
        assert!(
            begun.elapsed() < WATCH * 2,
            "the short X11 visits never end"
        );
    }
    assert_eq!(ended(), "0", "a short X11 visit was cut off");
    println!("ok: X11 applications that open one after another are never cut off");
    Ok(())
}

fn check_frameless(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let desk = studio.state.space.elements().next().unwrap().clone();
    let other = screen("beside");
    let global = other.create_global::<Euphony>(&studio.state.display);
    other.change_current_state(None, None, None, Some((SIZE.0, 0).into()));
    studio.state.space.map_output(&other, (SIZE.0, 0));
    let folder = std::env::var("XDG_CONFIG_HOME")?;
    let script = format!("{folder}/frameless.py");
    std::fs::write(&script, include_str!("pretend_frameless.py"))?;
    let here = Rectangle::from_size(SIZE.into());
    let there = Rectangle::new((SIZE.0, 0).into(), SIZE.into());

    studio.state.launch(&format!("python3 {script} game"));
    studio.wait_for("a frameless game opens", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(600))?;
    let game = studio.state.active_window().unwrap();
    assert_eq!(studio.rect(&game), here);
    for (key, goal) in [(RIGHT, there), (LEFT, here)] {
        studio.tap(&[LOGO, SHIFT, key]);
        studio.pause(Duration::from_millis(900))?;
        assert!(studio.state.space.elements().any(|window| window == &game));
        assert_eq!(studio.rect(&game), goal);
    }
    println!("ok: tiling moves it whole to the next screen");
    for key in [F11, F11, M, M] {
        studio.tap(&[LOGO, key]);
        studio.pause(Duration::from_millis(500))?;
        assert_eq!(studio.rect(&game), here, "{key}");
    }
    println!("ok: a frameless game fills the screen and never shrinks");

    studio.state.launch(&format!("python3 {script} note"));
    studio.wait_for("an X11 notification shows", |state| {
        state.x11.menus.len() == 1
    })?;
    studio.pause(Duration::from_millis(400))?;
    let note = studio.state.x11.menus[0].last_configure();
    assert_eq!(note, Rectangle::new((2200, 700).into(), (283, 90).into()));
    assert_eq!(studio.state.active_window(), Some(game));
    assert_eq!(studio.state.space.elements().count(), 2);
    println!("ok: an X11 notification stays where it asked and takes no focus");
    studio.wait_for("the notification leaves", |state| {
        state.x11.menus.is_empty()
    })?;

    studio.state.launch(&format!("python3 {script} late"));
    studio.wait_for("a window that changed its mind opens", |state| {
        state.space.elements().count() == 3
    })?;
    studio.pause(Duration::from_millis(500))?;
    let late = studio.state.active_window().unwrap();
    assert_eq!(studio.rect(&late), here);
    println!("ok: a window that comes back gets the size it asked for");

    for _ in 0..2 {
        studio.tap(&[LOGO, Q]);
        studio.pause(Duration::from_millis(500))?;
    }
    studio.wait_for("both frameless windows close", |state| {
        state.space.elements().count() == 1
    })?;
    studio.state.remove_output(&other);
    studio.state.display.remove_global::<Euphony>(global);
    studio.state.settle_desks();
    studio.state.focus(Some(desk));
    Ok(())
}

fn check_x11(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let wayland = studio.state.space.elements().next().unwrap().clone();
    studio.asleep()?;
    println!("ok: Xwayland sleeps until it is needed");
    studio.state.launch(
        "xterm -T first -geometry 80x24 -e sh -c 'while read line; do echo got $line; done'",
    );
    studio.wait_for("an X11 application opens", |state| {
        state.x11.is_running() && state.space.elements().any(Window::is_x11)
    })?;
    studio.pause(Duration::from_millis(900))?;
    let window = studio.state.active_window().unwrap();
    assert!(window.is_x11() && is_titled(&window));
    assert_eq!(studio.state.title_of(&window), "first");
    let free = studio.rect(&window);
    let agrees = |studio: &Studio| {
        let told = window.x11_surface().unwrap().last_configure();
        told.loc == studio.rect(&window).loc
    };
    assert!(agrees(studio));
    for key in [L, S, ENTER] {
        studio.tap(&[key]);
    }
    studio.pause(Duration::from_millis(400))?;
    studio.save(&format!("{picture}.x11.ppm"))?;

    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    studio.pause(Duration::from_millis(500))?;
    let full = studio.rect(&window);
    assert_eq!(full.loc, (0, 0).into());
    assert!(
        full.size.w > SIZE.0 - 40 && full.size.h > SIZE.1 - 40,
        "{full:?}"
    );
    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    studio.pause(Duration::from_millis(500))?;
    assert_eq!(studio.rect(&window), free);
    let grip = free.loc.to_f64() + Point::from((60.0, 60.0));
    studio.drag(LEFT_BUTTON, grip, (120.0, 70.0).into())?;
    assert_eq!(studio.rect(&window).loc, free.loc + Point::from((120, 70)));
    assert!(agrees(studio));
    println!("ok: it maximizes, restores and moves like any other window");

    studio.state.minimize(&window);
    studio.pause(Duration::from_millis(1800))?;
    studio.state.reveal(&window);
    studio.pause(Duration::from_millis(1500))?;
    assert_eq!(studio.state.active_window(), Some(window.clone()));
    println!("ok: it becomes a star and comes back");

    let other = screen("beside");
    let global = other.create_global::<Euphony>(&studio.state.display);
    other.change_current_state(None, None, None, Some((SIZE.0, 0).into()));
    studio.state.space.map_output(&other, (SIZE.0, 0));
    let display = studio.state.x11.display().unwrap();
    let main = |studio: &mut Studio, name: &str| -> Result<bool, Box<dyn Error>> {
        studio.pause(Duration::from_millis(600))?;
        let mut asked = Command::new("xrandr")
            .env("DISPLAY", &display)
            .stdout(Stdio::piped())
            .spawn()?;
        while asked.try_wait()?.is_none() {
            studio.step()?;
        }
        let answer = String::from_utf8(asked.wait_with_output()?.stdout)?;
        Ok(answer.contains(&format!("{name} connected primary")))
    };
    assert!(main(studio, "offscreen")?);
    studio.tap(&[LOGO, SHIFT, ALT, RIGHT]);
    assert!(main(studio, "beside")?);
    studio.state.focus(Some(wayland.clone()));
    assert!(main(studio, "beside")?);
    studio.state.focus(Some(window.clone()));
    studio.tap(&[LOGO, SHIFT, ALT, LEFT]);
    assert!(main(studio, "offscreen")?);
    studio.state.remove_output(&other);
    studio.state.display.remove_global::<Euphony>(global);
    studio.state.settle_desks();
    studio.pause(Duration::from_millis(300))?;
    println!("ok: X11 applications are told which screen they are used on");

    studio
        .state
        .launch("xmessage -buttons a,b -xrm '*message.scrollVertical: Never' hello");
    studio.wait_for("a second X11 application opens", |state| {
        state
            .space
            .elements()
            .filter(|window| window.is_x11())
            .count()
            == 2
    })?;
    studio.pause(Duration::from_millis(500))?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("Super+Q closes an X11 window", |state| {
        state
            .space
            .elements()
            .filter(|window| window.is_x11())
            .count()
            == 1
    })?;

    let own = std::process::id().to_string();
    let server = Command::new("pgrep")
        .args(["-P", &own, "-x", "Xwayland"])
        .output()?;
    let server: i32 = String::from_utf8(server.stdout)?.trim().parse()?;
    Command::new("kill").arg(server.to_string()).status()?;
    studio.wait_for("losing Xwayland only closes its own windows", |state| {
        !state.x11.is_running() && !state.space.elements().any(Window::is_x11)
    })?;
    assert!(studio.state.space.elements().any(|other| other == &wayland));

    studio.state.launch("xterm -T second -e sleep 60");
    studio.wait_for("and X11 applications open again", |state| {
        state.space.elements().any(Window::is_x11)
    })?;
    studio.pause(Duration::from_millis(500))?;
    studio.tap(&[LOGO, Q]);
    studio.asleep()?;
    println!("ok: Xwayland goes back to sleep after the last one");
    studio
        .state
        .move_pointer((600.0, 400.0).into(), InputTime::now());
    studio.state.focus(Some(wayland));
    Ok(())
}

fn notify(replaces: u32, title: &str, body: &str, hints: &str, timeout: &str) -> Command {
    let mut command = Command::new("gdbus");
    let service = "org.freedesktop.Notifications";
    command
        .args(["call", "--session", "--dest", service, "--object-path"])
        .args(["/org/freedesktop/Notifications", "--method"])
        .arg(format!("{service}.Notify"))
        .args(["test", &replaces.to_string(), "firefox", title, body])
        .args(["[\"default\",\"Open\"]", hints, timeout]);
    command
}

fn check_notes(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let folder = std::env::var("XDG_CONFIG_HOME")?;
    let heard = format!("{folder}/heard");
    let mut listener = Command::new("gdbus")
        .args([
            "monitor",
            "--session",
            "--dest",
            "org.freedesktop.Notifications",
        ])
        .stdout(File::create(&heard)?)
        .spawn()?;
    let heard = || std::fs::read_to_string(format!("{folder}/heard")).unwrap_or_default();
    studio
        .state
        .move_pointer((600.0, 600.0).into(), InputTime::now());
    studio.pause(Duration::from_millis(500))?;
    let empty = studio.pixel((960, 60))?;
    let body = "<b>Dinner</b> is ready &amp; the film starts in ten minutes, so please come downstairs before everything gets cold";
    let answer = notify(0, "Mum", body, "{}", "int32 -1").output()?;
    assert_eq!(String::from_utf8(answer.stdout)?.trim(), "(uint32 1,)");
    studio.pause(Duration::from_millis(900))?;
    assert_ne!(studio.pixel((960, 60))?, empty);
    studio.save(&format!("{picture}.note.ppm"))?;
    println!("ok: a notification opens out of the notch");

    let time = InputTime::now();
    studio.state.move_pointer((960.0, 50.0).into(), time);
    studio.pause(Duration::from_millis(100))?;
    for state in [ButtonState::Pressed, ButtonState::Released] {
        studio.state.press_button(LEFT_BUTTON, state, time);
    }
    studio.pause(Duration::from_millis(900))?;
    let told = heard();
    assert!(
        told.contains("ActionInvoked (uint32 1, 'default')"),
        "{told}"
    );
    assert!(
        told.contains("NotificationClosed (uint32 1, uint32 2)"),
        "{told}"
    );
    println!("ok: a click tells the application and closes it");

    studio
        .state
        .move_pointer((600.0, 600.0).into(), InputTime::now());
    let begun = Instant::now();
    notify(0, "First", "", "{}", "int32 100").status()?;
    notify(0, "Second", "", "{'urgency': <byte 2>}", "int32 100").status()?;
    while !heard().contains("NotificationClosed (uint32 2, uint32 1)") {
        studio.step()?;
        assert!(begun.elapsed() < Duration::from_secs(6), "{}", heard());
    }
    assert!(begun.elapsed() > Duration::from_secs(2));
    studio.pause(Duration::from_millis(3800))?;
    assert_ne!(studio.pixel((960, 50))?, empty);
    assert!(!heard().contains("NotificationClosed (uint32 3"));
    println!("ok: notes wait for their turn, and urgent ones stay");
    Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.Notifications",
        ])
        .args([
            "--object-path",
            "/org/freedesktop/Notifications",
            "--method",
        ])
        .args(["org.freedesktop.Notifications.CloseNotification", "3"])
        .stdout(std::process::Stdio::null())
        .status()?;
    studio.pause(Duration::from_millis(900))?;
    assert!(heard().contains("NotificationClosed (uint32 3, uint32 3)"));
    assert_eq!(studio.pixel((960, 60))?, empty);
    println!("ok: the application can take its note back");
    listener.kill()?;
    listener.wait()?;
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
            photo.develop(&mut self.renderer, self.state.scene());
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

    fn asleep(&mut self) -> Result<(), Box<dyn Error>> {
        let begun = Instant::now();
        while self.state.x11.is_running() {
            self.step()?;
            assert!(
                begun.elapsed() < PATIENCE * 4,
                "Xwayland never went to sleep"
            );
        }
        Ok(())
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
