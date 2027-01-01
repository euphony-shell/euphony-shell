use std::{
    collections::HashMap,
    error::Error,
    ffi::{OsStr, OsString},
    fs::{File, Permissions},
    io::{BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        io::OwnedFd,
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[path = "pretend/greetd.rs"]
mod greetd;
#[path = "pretend/radios.rs"]
mod radios;

use greetd::Greetd;

use euphony_shell::{
    clients::surface_of,
    config::{
        DRIVER_RECORD, HEALTH_MARK, LOCK_STATE, LOCKER_RETRY, SPARE_TERMINAL, TERMINAL,
        TYPING_PAUSE,
    },
    focus::KeyFocus,
    frame::{Element, backdrop},
    gpus::{self, Unseen},
    guard::Ward,
    inlay,
    input::{LEFT_BUTTON, RIGHT_BUTTON},
    login::{Login, Purpose},
    state::Euphony,
    titles::is_titled,
};
use euphony_ui::{
    config::{
        COLLAPSED, EXPANDED, LOCK_WALLPAPER_FILE, LOGIN_LOOK, LOOKS_FOLDER, NOTE_SECONDS,
        NVIDIA_DRIVER, OWN_BUTTONS_FILE, SETTINGS_FILE, SHORTCUTS_FILE, STYLE_FILE, THEME_FILE,
    },
    gate::Gate,
    image::Image,
    lists,
    live::{Reach, Touch},
    modes, pngs,
    power::Power,
    profile::Profile,
    shortcuts::{Action, Shortcuts},
    style::seat,
    theme::{self, Choices, DEFAULT},
    vitals::is_plugged,
    wallpaper,
};
use smithay::{
    backend::{
        allocator::{Fourcc, gbm::GbmDevice},
        drm::DrmNode,
        egl::{EGLContext, EGLDisplay},
        input::{
            Axis, AxisRelativeDirection, AxisSource, ButtonState, Device, DeviceCapability,
            Event as Happening, InputBackend, InputEvent, InputTime, KeyState, PointerAxisEvent,
            UnusedEvent,
        },
        renderer::{
            Bind, ExportMem, ImportDma as _, Offscreen, Renderer,
            damage::OutputDamageTracker,
            element::{
                Element as _, Id, Kind,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
            },
            gles::{GlesRenderbuffer, GlesRenderer},
            sync::SyncPoint,
            utils::{CommitCounter, with_renderer_surface_state},
        },
    },
    desktop::Window,
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::calloop::{EventLoop, Interest},
    reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as Decoration,
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State,
    reexports::wayland_server::{Resource, backend::GlobalId},
    utils::{DeviceFd, Logical, Point, Rectangle, Size, Transform},
    wayland::{
        dmabuf::{DmabufFeedbackBuilder, get_dmabuf},
        idle_inhibit::IdleInhibitHandler,
    },
};
use zbus::object_server::SignalEmitter;

const SIZE: (i32, i32) = (1920, 1080);
const REFRESH: i32 = 60_000;
const PARTS: [&str; 36] = [
    "glass",
    "panes",
    "bar",
    "horizon",
    "games",
    "busy",
    "tools",
    "index",
    "changes",
    "crashes",
    "windows",
    "lock",
    "front",
    "login",
    "main",
    "canvas",
    "launcher",
    "film",
    "symmetry",
    "picks",
    "carry",
    "power",
    "settings",
    "hidden",
    "core",
    "shortcuts",
    "papers",
    "places",
    "flock",
    "live",
    "readers",
    "share",
    "both",
    "radios",
    "steady",
    "wear",
];
const PARTS_AT_ONCE: usize = 6;
const PROFILES: &str = r#"case "$*" in *Profiles*)
echo 's "balanced"'
echo 'aa{sv} 3 1 "Profile" s "balanced" 1 "Profile" s "performance" 1 "Profile" s "power-saver"'
exit;; esac"#;
const BLUE: [u8; 3] = [40, 90, 220];
const GREEN: [u8; 3] = [40, 180, 90];
const RED: [u8; 3] = [220, 50, 40];
const YELLOW: [u8; 3] = [240, 200, 40];
const UNSEEN_PICTURES: usize = 150;
const UNSEEN_LIMIT: u64 = 80;
const OPEN_NOTCH: i32 = 560;
const DELAY_PRESSES: usize = 40;
const DELAY_LIMIT: Duration = Duration::from_millis(100);
const WEAR_WARMTH: usize = 10;
const WEAR_ROUNDS: usize = 30;
const WEAR_LIMIT: u64 = 40 << 10;
const BIG_FILE: u64 = 384 << 20;
const PATIENCE: Duration = Duration::from_secs(5);
const WATCH: Duration = Duration::from_secs(10);
const HEAVY_ROUNDS: u32 = 3000;
const STEADY_WRITER: &str = "foot sh -c 'while sleep 0.01; do date +%N; done'";
const STEADY_WARMTH: u64 = 5_000;
const STEADY_FRAMES: u64 = 40_000;
const STEADY_LIMIT: u64 = 6;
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
const D: u32 = 32;
const E: u32 = 18;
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
const F: u32 = 33;
const N: u32 = 49;
const R: u32 = 19;
const SPACE: u32 = 57;
const CAPS: u32 = 58;
const DELETE: u32 = 111;
const O: u32 = 24;
const I: u32 = 23;
const G: u32 = 34;
const A: u32 = 30;
const C: u32 = 46;
const V: u32 = 47;
const B: u32 = 48;
const Z: u32 = 44;
const ZERO: u32 = 11;
const EIGHT: u32 = 9;
const SLASH: u32 = 53;
const COMMA: u32 = 51;
const W: u32 = 17;

struct Studio {
    event_loop: EventLoop<'static, Euphony>,
    state: Euphony,
    renderer: GlesRenderer,
    target: GlesRenderbuffer,
    tracker: OutputDamageTracker,
    output: Output,
    global: GlobalId,
    gpu: DrmNode,
    photos: u32,
    pictures: bool,
}

fn main() -> Result<(), Box<dyn Error>> {
    euphony_ui::log::write_aside();
    gpus::stop_driver_record();
    let mut arguments = std::env::args().skip(1);
    if std::env::var_os("OFFSCREEN_GLOBALS").is_some() {
        return list_globals();
    }
    if let Some(address) = std::env::var_os("OFFSCREEN_SAY") {
        let mut stream = UnixStream::connect(address)?;
        stream.write_all(format!("{}\n", arguments.collect::<Vec<_>>().join(" ")).as_bytes())?;
        stream.shutdown(Shutdown::Write)?;
        std::io::copy(&mut stream, &mut std::io::sink())?;
        return Ok(());
    }
    let gpu = arguments
        .next()
        .ok_or("usage: offscreen GPU [PICTURE [COMMAND]]")?;
    let picture = arguments.next().unwrap_or_default();
    let command = arguments.collect::<Vec<_>>().join(" ");

    let part = std::env::var("OFFSCREEN_PART").unwrap_or_default();
    if command.is_empty() && part.is_empty() {
        return run_parts(&gpu, &picture);
    }
    if part == "login" {
        return check_login(&gpu, &picture);
    }
    let mut studio = Studio::open(&gpu)?;
    studio.pictures = !picture.is_empty();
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
    studio.state.launch(SPARE_TERMINAL);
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
            check_typing_pause(&mut studio)?;
            check_strangers(&mut studio)?;
        }
        "hidden" => {
            check_hidden(&mut studio)?;
            return check_unseen(&gpu);
        }
        "launcher" => return check_launcher(&mut studio, &picture),
        "bar" => return check_bar(&mut studio, &picture),
        "horizon" => return check_horizon(&mut studio, &picture),
        "games" => {
            check_games(&mut studio)?;
            check_visits(&mut studio)?;
            check_inlays(&mut studio)?;
            return check_frameless(&mut studio);
        }
        "busy" => return check_busy(&mut studio),
        "steady" => return check_steady(&mut studio),
        "wear" => return check_wear(&mut studio),
        "glass" => return check_glass(&mut studio, &picture),
        "panes" => return check_lock_panes(&mut studio, &picture),
        "tools" => return check_tools(&mut studio, &picture),
        "settings" => return check_settings(&mut studio),
        "power" => return check_modes(&mut studio),
        "radios" => return check_radios(&mut studio, &picture),
        "symmetry" => return check_symmetry(&mut studio, &picture),
        "shortcuts" => return check_shortcuts(&mut studio, &picture),
        "canvas" => return check_canvas(&mut studio, &picture),
        "papers" => return check_papers(&mut studio, &picture),
        "places" => return check_places(&mut studio),
        "flock" => return check_flock(&mut studio, &picture),
        "live" => return check_live(&mut studio, &picture),
        "readers" => return check_readers(&mut studio, &picture),
        "share" => return check_share(&mut studio, &picture, false),
        "both" => return check_share(&mut studio, &picture, true),
        "index" => return check_index(&mut studio, &picture),
        "core" => return check_core(&mut studio, &picture),
        "changes" => return check_changes(&mut studio, &picture),
        "picks" => return check_picks(&mut studio, &picture),
        "carry" => return check_carry(&mut studio, &picture),
        "film" => return check_film(&mut studio, &picture),
        "lock" => {
            check_lock(&mut studio, &picture)?;
            assert_eq!(told_lock(), "open");
            println!("ok: the session always knows if the screen is locked");
            return Ok(());
        }
        "front" => return check_front(&mut studio, &picture),
        "main" => return check_main(&mut studio, &picture),
        "crashes" => {
            check_guard(&mut studio)?;
            check_health(&mut studio)?;
            studio.asleep()?;
            let signals = open_signals()?;
            check_x11(&mut studio, &picture)?;
            studio.run(5)?;
            assert_eq!(open_signals()?, signals);
            println!("ok: a sleeping Xwayland leaves nothing open");
            return Ok(());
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

const LOCKING: &str = "ext_session_lock_manager_v1";
const HIDDEN: [&str; 6] = [
    LOCKING,
    "zwlr_layer_shell_v1",
    "ext_foreign_toplevel_list_v1",
    "ext_image_copy_capture_manager_v1",
    "ext_output_image_capture_source_manager_v1",
    "ext_foreign_toplevel_image_capture_source_manager_v1",
];

fn list_globals() -> Result<(), Box<dyn Error>> {
    let folder = std::env::var("XDG_RUNTIME_DIR")?;
    let display = std::env::var("WAYLAND_DISPLAY")?;
    for name in globals(&Path::new(&folder).join(display))? {
        println!("{name}");
    }
    Ok(())
}

fn globals(address: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut stream = UnixStream::connect(address)?;
    let ask = |opcode: u32, id: u32| [1, 12 << 16 | opcode, id];
    let words = [ask(1, 2), ask(0, 3)].concat();
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    stream.write_all(&bytes)?;
    let mut reader = BufReader::new(stream);
    let number =
        |bytes: &[u8]| -> Result<u32, Box<dyn Error>> { Ok(u32::from_ne_bytes(bytes.try_into()?)) };
    let mut names = Vec::new();
    loop {
        let mut head = [0; 8];
        reader.read_exact(&mut head)?;
        let (object, word) = (number(&head[..4])?, number(&head[4..])?);
        let mut body = vec![0; (word >> 16) as usize - head.len()];
        reader.read_exact(&mut body)?;
        match (object, word & 0xffff) {
            (3, 0) => return Ok(names),
            (2, 0) => {
                let length = number(&body[4..8])? as usize;
                let name = body
                    .get(8..8 + length.saturating_sub(1))
                    .ok_or("a broken name")?;
                names.push(String::from_utf8_lossy(name).into_owned());
            }
            _ => {}
        }
    }
}

fn check_strangers(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let address = Path::new(&std::env::var("XDG_RUNTIME_DIR")?).join(&studio.state.socket);
    let ours = std::thread::spawn(move || globals(&address).map_err(|error| error.to_string()));
    let mut lister = Command::new(std::env::current_exe()?)
        .env("OFFSCREEN_GLOBALS", "1")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .stdout(Stdio::piped())
        .spawn()?;
    let begun = Instant::now();
    while !ours.is_finished() || lister.try_wait()?.is_none() {
        studio.step()?;
        assert!(begun.elapsed() < PATIENCE, "the lists never came");
    }
    let ours = ours.join().map_err(|_| "the list broke")??;
    let mut seen = String::new();
    lister
        .stdout
        .take()
        .ok_or("no list")?
        .read_to_string(&mut seen)?;
    let seen: Vec<&str> = seen.lines().collect();
    assert!(seen.contains(&"xdg_wm_base"), "{seen:?}");
    for hidden in HIDDEN {
        let shown = ours.iter().any(|name| name == hidden);
        assert_eq!(shown, hidden != LOCKING, "{hidden} for Euphony");
        assert!(!seen.contains(&hidden), "{hidden} is offered to everyone");
    }
    println!("ok: only the lock screen may lock, even among the programs of Euphony");
    println!("ok: other applications see no panels, no lock, no window list and no screen");
    Ok(())
}

fn check_typing_pause(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let typed = studio.state.active_window().ok_or("nothing to type in")?;
    let keyboard = studio.state.seat.get_keyboard().unwrap();
    let before: Vec<Window> = studio.state.space.elements().cloned().collect();
    studio.state.launch(SPARE_TERMINAL);
    let begun = Instant::now();
    let arrived = loop {
        let fresh = studio
            .state
            .space
            .elements()
            .find(|window| !before.contains(window));
        if let Some(window) = fresh {
            break window.clone();
        }
        studio.tap(&[SHIFT]);
        studio.pause(Duration::from_millis(80))?;
        assert!(
            begun.elapsed() < PATIENCE,
            "the second terminal never opened"
        );
    };
    for _ in 0..4 {
        assert_eq!(studio.state.active_window().as_ref(), Some(&typed));
        assert_eq!(keyboard.current_focus(), KeyFocus::of(&typed));
        assert_eq!(studio.state.space.elements().last(), Some(&typed));
        studio.tap(&[SHIFT]);
        studio.pause(Duration::from_millis(300))?;
    }
    println!("ok: a window that opens while typing waits below it");
    studio.tap(&[SHIFT]);
    let last = Instant::now();
    studio.wait_for("it takes the keyboard once typing pauses", |state| {
        state.active_window().as_ref() == Some(&arrived)
    })?;
    let waited = last.elapsed();
    assert!(
        waited + Duration::from_millis(50) >= TYPING_PAUSE,
        "{waited:?}"
    );
    assert_eq!(keyboard.current_focus(), KeyFocus::of(&arrived));
    println!("ok: it takes the keyboard {waited:?} after the last key");
    studio.tap(&[LOGO, Q]);
    studio.wait_for("it closes", |state| {
        state.space.elements().count() == before.len()
    })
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

fn check_hidden(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    studio
        .state
        .launch("foot sh -c 'while :; do date +%N; sleep 0.05; done'");
    studio.wait_for("a busy window opens", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(500))?;
    let busy = studio.state.active_window().unwrap();
    assert!(studio.drawn(&busy).is_some());
    studio.state.launch("foot sh -c 'sleep 600'");
    studio.wait_for("a window opens above it", |state| {
        state.space.elements().count() == 3
    })?;
    studio.pause(Duration::from_millis(500))?;
    let above = studio.state.active_window().unwrap();
    assert!(studio.drawn(&busy).is_some());
    studio.tap(&[LOGO, M]);
    studio.follow(&above)?;
    studio.expect(&above, Rectangle::from_size(SIZE.into()))?;
    studio.pause(Duration::from_millis(500))?;
    let before = commit_of(&busy);
    studio.pause(Duration::from_millis(500))?;
    assert_ne!(commit_of(&busy), before);
    assert_eq!(studio.drawn(&busy), None);
    assert!(studio.drawn(&above).is_some());
    let output = studio.output.clone();
    for corner in [(SIZE.0, 0), (0, 0)] {
        let layout = [(output.clone(), corner.into())];
        studio.state.apply_layout(&layout);
        studio.run(5)?;
        assert_eq!(studio.rect(&above).loc, corner.into());
        assert_eq!(studio.drawn(&busy), None);
        assert!(studio.drawn(&above).is_some());
    }
    println!("ok: a covered window that keeps changing is not sent to the graphics card");
    studio.tap(&[LOGO, M]);
    let begun = Instant::now();
    while studio.drawn(&busy).is_none() && begun.elapsed() < PATIENCE {
        studio.step()?;
    }
    assert_eq!(studio.drawn(&busy), commit_of(&busy));
    println!("ok: it is up to date again in the first frame that shows it");
    for left in [2, 1] {
        studio.tap(&[LOGO, Q]);
        studio.wait_for("a window closes", |state| {
            state.space.elements().count() == left
        })?;
    }
    Ok(())
}

fn commit_of(window: &Window) -> Option<CommitCounter> {
    with_renderer_surface_state(&surface_of(window)?, |state| state.current_commit())
}

fn check_unseen(gpu: &str) -> Result<(), Box<dyn Error>> {
    let node = DrmNode::from_path(gpu)?;
    let file = File::options().read(true).write(true).open(gpu)?;
    let mut gpus = gpus::open()?;
    let device = GbmDevice::new(DeviceFd::from(OwnedFd::from(file)))?;
    gpus.as_mut().add(node, device)?;
    let whole = Rectangle::from_size(SIZE.into());
    let mut picture = MemoryRenderBuffer::new(Fourcc::Xrgb8888, SIZE, 1, Transform::Normal, None);
    let mut unseen = Unseen::default();
    let before = card_memory()?;
    let mut most = before;
    for _ in 0..UNSEEN_PICTURES {
        while unseen.is_full() {
            std::thread::sleep(Duration::from_millis(1));
        }
        picture
            .render()
            .draw(|_| Ok::<_, Box<dyn Error>>(vec![whole]))?;
        let mut painter = gpus.single_renderer(&node)?;
        MemoryRenderBufferRenderElement::from_buffer(
            &mut painter,
            (0.0, 0.0),
            &picture,
            None,
            None,
            None,
            Kind::Unspecified,
        )?;
        painter.cleanup_texture_cache()?;
        unseen.add(&mut painter)?;
        most = most.max(card_memory()?);
    }
    let grown = most - before;
    assert!(grown < UNSEEN_LIMIT, "{grown} MB");
    println!("ok: changes nobody sees never pile up in memory, {grown} MB at most");
    Ok(())
}

fn card_memory() -> Result<u64, Box<dyn Error>> {
    let maps = std::fs::read_to_string("/proc/self/maps")?;
    let bytes = maps.lines().filter(|line| line.contains("nvidiactl"));
    let bytes = bytes.filter_map(|line| {
        let (from, to) = line.split_whitespace().next()?.split_once('-')?;
        Some(u64::from_str_radix(to, 16).ok()? - u64::from_str_radix(from, 16).ok()?)
    });
    let nvidia = bytes.sum::<u64>() / 1024 / 1024;
    let mut intel = 0;
    for entry in std::fs::read_dir("/proc/self/fdinfo")?.flatten() {
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        let held = text
            .lines()
            .filter_map(|line| line.strip_prefix("drm-total-system0:"));
        let held = held.filter_map(|held| held.split_whitespace().next()?.parse::<u64>().ok());
        intel = intel.max(held.sum::<u64>() / 1024);
    }
    Ok(nvidia + intel)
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
    let only = std::env::var("ONLY").unwrap_or_default();
    let mut names: Vec<&str> = only.split_whitespace().collect();
    if names.is_empty() {
        names = PARTS.into();
    }
    let waiting = Mutex::new(names.into_iter());
    let failed = Mutex::new(Vec::new());
    let next = || waiting.lock().unwrap().next();
    std::thread::scope(|scope| {
        for _ in 0..PARTS_AT_ONCE {
            scope.spawn(|| {
                while let Some(part) = next() {
                    let passed = run_part(gpu, picture, part).unwrap_or_else(|error| {
                        println!("{part}: {error}");
                        false
                    });
                    if !passed {
                        failed.lock().unwrap().push(part);
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    if failed.is_empty() {
        println!("every part passed");
        Ok(())
    } else {
        Err(format!("failed: {}", failed.join(", ")).into())
    }
}

fn run_part(gpu: &str, picture: &str, part: &str) -> Result<bool, Box<dyn Error>> {
    let folder = std::env::temp_dir().join(format!("offscreen-{}-{part}", std::process::id()));
    let run = folder.join("run");
    for made in [&run, &folder.join("euphony")] {
        std::fs::create_dir_all(made)?;
    }
    std::fs::set_permissions(&run, Permissions::from_mode(0o700))?;
    std::fs::write(
        folder.join("user-dirs.dirs"),
        format!(
            "XDG_PICTURES_DIR=\"{0}\"\nXDG_VIDEOS_DIR=\"{0}\"\n",
            folder.display()
        ),
    )?;
    let mut arguments = vec![gpu.to_owned()];
    if !picture.is_empty() {
        arguments.push(format!("{picture}.{part}"));
    }
    let ended = Command::new("dbus-run-session")
        .args(["--", "sh", "-c"])
        .arg("DBUS_SYSTEM_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS exec \"$0\" \"$@\"")
        .arg(std::env::current_exe()?)
        .args(arguments)
        .env("SHELL", "/bin/sh")
        .env("XDG_SESSION_ID", "test")
        .env("EUPHONY_TEST_HELPER", pretend_helper(&folder)?)
        .env("EUPHONY_TEST_PASSWORD", "test")
        .env("PATH", pretend_tools(&folder)?)
        .env("XDG_CONFIG_HOME", &folder)
        .env("XDG_RUNTIME_DIR", &run)
        .env(LOCK_STATE, folder.join("lock-state"))
        .env(HEALTH_MARK, folder.join("healthy"))
        .env(LOGIN_LOOK, folder.join("look"))
        .env("OFFSCREEN_PART", part)
        .status()?;
    std::fs::remove_dir_all(folder)?;
    Ok(ended.success())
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
    pretends("EUPHONY_TEST_HELPER")
}

fn pretends(name: &str) -> bool {
    if std::env::var_os(name).is_none() {
        return false;
    }
    let name = name.as_bytes();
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
    println!("ok: the chosen area is saved");

    let pasted = folder.with_file_name("pasted.png");
    let mut paste = Command::new("wl-paste")
        .args(["--type", "image/png"])
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .stdout(File::create(&pasted)?)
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
    assert_eq!(std::fs::read(&pasted)?, std::fs::read(&files[0])?);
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
        let [x, y, across, down] = power.frame(SIZE.0 as f32 / 2.0).map(f64::from);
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
    force_open(studio)?;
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
        studio.pause(Duration::from_millis(150))?;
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

fn check_login(gpu: &str, picture: &str) -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME")?);
    let ours = folder.join("login");
    let look = ours.join("euphony");
    let tools = folder.join("login-tools");
    for made in [&look, &ours.join("home"), &tools] {
        std::fs::create_dir_all(made)?;
    }
    meet_moon()?;
    write_settings("clock = 12\nmaterial = liquid")?;
    let file = wallpaper::place().ok_or("no config folder")?;
    let scenery = folder.join("scenery.png");
    let made = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-nostdin", "-f", "lavfi", "-i"])
        .arg("gradients=size=1920x1080:c0=0x1d2b44:c1=0x6f7f8f:c2=0xc9a27c:nb_colors=3:x0=0:y0=0:x1=900:y1=1080:duration=0.04")
        .args(["-frames:v", "1"])
        .arg(&scenery)
        .status()?;
    assert!(made.success());
    wallpaper::hang(&scenery, (SIZE.0 as u32, SIZE.1 as u32), &file)?;
    let dress = || {
        let mut command = Command::new("euphony-ui");
        command.args(["login", "dress"]);
        command.env(LOGIN_LOOK, &look).status()
    };
    assert!(dress()?.success());
    let worn = std::fs::read_to_string(look.join("style"))?;
    let fonts: Vec<_> = worn
        .lines()
        .filter_map(|line| line.strip_prefix("font-file = "))
        .collect();
    let inside = |font: &&str| Path::new(font).starts_with(&look) && Path::new(font).exists();
    assert!(!fonts.is_empty() && fonts.iter().all(inside), "{worn}");
    for copied in ["wallpaper", "settings", "profile/name", "profile/face.png"] {
        let original = std::fs::read(folder.join("euphony").join(copied))?;
        assert_eq!(std::fs::read(look.join(copied))?, original, "{copied}");
    }
    println!("ok: the login screen gets its own copy of the look, fonts included");

    let calls = folder.join("login-calls");
    let busctl = tools.join("busctl");
    let script = format!("#!/bin/sh\necho \"$*\" >> {}\n", calls.display());
    std::fs::write(&busctl, script)?;
    std::fs::set_permissions(&busctl, Permissions::from_mode(0o755))?;
    let mut search = tools.into_os_string();
    search.push(":");
    search.push(std::env::var_os("PATH").unwrap_or_default());
    let socket = folder.join("greetd.sock");
    for (name, value) in [
        ("PATH", search.as_os_str()),
        ("XDG_CONFIG_HOME", ours.as_os_str()),
        ("HOME", ours.join("home").as_os_str()),
        ("GREETD_SOCK", socket.as_os_str()),
        ("EUPHONY_LOGIN_ACCOUNT", OsStr::new("moon")),
    ] {
        unsafe { std::env::set_var(name, value) };
    }
    let greetd = Greetd::serve(&socket)?;
    let orders = || std::fs::read_to_string(&calls).unwrap_or_default();
    let near = |a: [u8; 4], b: [u8; 4], by: u8| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= by);

    let mut studio = Studio::open_for(gpu, Purpose::Login)?;
    studio.pictures = !picture.is_empty();
    let spot = (1500, 700);
    studio.step()?;
    assert_eq!(
        studio.pixel(spot)?[..3],
        [0; 3],
        "it does not start in black"
    );
    assert!(studio.state.lock.is_on() && studio.state.x11.display().is_none());
    let mark = PathBuf::from(std::env::var(HEALTH_MARK)?);
    assert!(!mark.exists());
    let begun = Instant::now();
    let mut shades = vec![studio.pixel(spot)?];
    while begun.elapsed() < Duration::from_millis(2500) {
        studio.step()?;
        let seen = studio.pixel(spot)?;
        if shades.last() != Some(&seen) {
            shades.push(seen);
        }
    }
    assert!(matches!(
        studio.state.cursor,
        smithay::input::pointer::CursorImageStatus::Hidden
    ));
    let jump = shades
        .windows(2)
        .flat_map(|pair| (0..3).map(|part| pair[0][part].abs_diff(pair[1][part])))
        .max();
    assert!(shades.len() > 5 && jump < Some(60), "{shades:?}");
    assert!(mark.exists(), "nobody was told that it is ready");
    assert!(near(shades[shades.len() - 1], studio.pixel(spot)?, 0));
    println!(
        "ok: it comes out of black in {} steps and says it is ready",
        shades.len()
    );
    assert!(!panes(&mut studio).is_empty());
    println!("ok: the login screen is made of the glass that was chosen");
    studio.save(&format!("{picture}.rest.ppm"))?;
    studio.pause(Duration::from_secs(1))?;
    assert!(!studio.state.animating());

    for keys in [
        &[LOGO, T][..],
        &[LOGO],
        &[LOGO, E],
        &[LOGO, SHIFT, S],
        &[LOGO, ESCAPE],
    ] {
        studio.tap(keys);
        studio.pause(Duration::from_millis(250))?;
    }
    assert_eq!(studio.state.space.elements().count(), 0);
    assert!(studio.state.commanding_panel().is_none() && studio.state.lock.is_on());
    println!("ok: no shortcut opens anything");

    let cosmic = Point::from((64.0 + 118.0 * 1.5, 1080.0 - 66.0));
    let restart = Point::from((1920.0 - 64.0 - 118.0 * 1.5, 1080.0 - 66.0));
    let aside = Point::from((960.0, 900.0));
    studio.click(cosmic)?;
    studio.click(restart)?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.sure.ppm"))?;
    studio.state.move_pointer(aside, InputTime::now());
    studio.pause(Duration::from_millis(400))?;
    studio.click(restart)?;
    studio.pause(Duration::from_millis(400))?;
    assert!(!orders().contains("Reboot"), "one click restarted it");
    studio.click(restart)?;
    studio.pause(Duration::from_millis(400))?;
    assert_eq!(orders().matches("Reboot").count(), 1);
    println!("ok: restarting has to be clicked twice in a row");
    studio.state.move_pointer(aside, InputTime::now());

    for key in [N, O] {
        studio.tap(&[key]);
        studio.pause(Duration::from_millis(80))?;
    }
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.awake.ppm"))?;
    studio.tap(&[ENTER]);
    studio.pause(Duration::from_millis(1600))?;
    studio.save(&format!("{picture}.wrong.ppm"))?;
    assert_eq!(
        (
            greetd.heard("create_session"),
            greetd.heard("start_session")
        ),
        (1, 0)
    );
    assert!(greetd.last().contains("cancel_session"));
    assert!(!studio.state.login.as_ref().unwrap().is_leaving());
    println!("ok: a wrong password is refused and leaves nothing behind in greetd");

    for tried in 2..=5 {
        for key in [N, O, ENTER] {
            studio.tap(&[key]);
            studio.pause(Duration::from_millis(80))?;
        }
        studio.pause(Duration::from_millis(700))?;
        assert_eq!(greetd.heard("create_session"), tried);
    }
    let paused = Instant::now();
    for key in [M, O, O, N, ENTER] {
        studio.tap(&[key]);
        studio.pause(Duration::from_millis(80))?;
    }
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.pause.ppm"))?;
    assert_eq!(greetd.heard("create_session"), 5);
    assert!(paused.elapsed() < Duration::from_millis(3500));
    studio.pause(Duration::from_millis(5500).saturating_sub(paused.elapsed()))?;
    assert_eq!(greetd.heard("create_session"), 5);
    println!("ok: after five wrong passwords it waits and keeps what is typed");

    studio.tap(&[ENTER]);
    studio.wait_for("the right password ends it", |state| {
        state.login.as_ref().is_some_and(Login::is_leaving)
    })?;
    let begun = Instant::now();
    let mut shades = vec![studio.pixel(spot)?];
    while !studio.state.login.as_ref().unwrap().is_over() {
        studio.step()?;
        shades.push(studio.pixel(spot)?);
        assert!(begun.elapsed() < PATIENCE, "it never left");
    }
    let lighter = shades.windows(2).any(|pair| pair[1][0] > pair[0][0] + 1);
    assert!(!lighter && shades.len() > 5, "{shades:?}");
    assert_eq!(shades[shades.len() - 1][..3], [0; 3]);
    assert!(!studio.state.failed && studio.state.guard.process(Ward::Locker).is_none());
    println!("ok: it fades to black in {:?}", begun.elapsed());
    let started = greetd.last();
    assert!(
        started.contains("start_session")
            && started.contains("XDG_CURRENT_DESKTOP=COSMIC")
            && started.contains("start-cosmic"),
        "{started}"
    );
    let chosen = std::fs::read_to_string(ours.join("state/session"))?;
    assert_eq!(chosen, "COSMIC\n");
    println!("ok: the chosen session starts and is remembered");
    drop(studio);

    let mut studio = Studio::open_for(gpu, Purpose::Login)?;
    let ready = |state: &Euphony| state.login.as_ref().is_some_and(Login::is_ready);
    studio.wait_for("it opens again", ready)?;
    studio.pause(Duration::from_millis(1500))?;
    for round in 1..=2 {
        let before = studio.state.guard.process(Ward::Locker);
        assert!(before.is_some() && !studio.state.failed);
        for key in [B, O, O, M, ENTER] {
            studio.tap(&[key]);
            studio.pause(Duration::from_millis(80))?;
        }
        studio.wait_for("a check that breaks ends the login screen", |state| {
            let now = state.guard.process(Ward::Locker);
            state.failed || (now.is_some() && now != before)
        })?;
        assert!(studio.state.lock.is_on() && studio.state.lock.hides_everything());
        assert_eq!(studio.state.failed, round == 2);
        studio.pause(Duration::from_millis(1500))?;
    }
    assert!(!studio.state.login.as_ref().unwrap().is_leaving());
    println!("ok: after two crashes it gives up and COSMIC can take over");
    let cancelled = Command::new("euphony-ui")
        .args(["login", "cancel"])
        .status()?;
    assert!(cancelled.success() && greetd.last().contains("cancel_session"));
    println!("ok: what was left behind in greetd can be cancelled");
    Ok(())
}

fn locker_name(state: &Euphony) -> Option<String> {
    let pid = state.guard.process(Ward::Locker)?;
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim().to_owned())
}

fn check_main(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let (here, other) = (studio.output.clone(), screen("eDP-1"));
    other.create_global::<Euphony>(&studio.state.display);
    studio.state.space.map_output(&other, (SIZE.0, 0));
    studio.state.arrange_screens();
    let keyboard = studio.state.seat.get_keyboard().unwrap();
    let asked = {
        let keyboard = keyboard.clone();
        move |state: &Euphony, output: &Output| {
            let surface = state.lock.surface_on(output).cloned();
            surface.is_some() && keyboard.current_focus() == surface.map(KeyFocus::Surface)
        }
    };
    let words = |studio: &mut Studio| -> Result<usize, Box<dyn Error>> {
        let mut bright = 0;
        for y in (72..104).step_by(4) {
            for x in (60..200).step_by(4) {
                bright += usize::from(studio.pixel((x, y))?[..3].iter().all(|part| *part > 170));
            }
        }
        Ok(bright)
    };
    studio.tap(&[LOGO, ESCAPE]);
    studio.wait_for("the laptop asks for the password at first", |state| {
        state.lock.is_confirmed() && asked(state, &other)
    })?;
    studio.pause(Duration::from_millis(2500))?;
    assert_eq!(words(studio)?, 0);
    studio.save(&format!("{picture}.aside.ppm"))?;
    for at in [(300.0, 300.0), (2500.0, 300.0), (900.0, 700.0)] {
        studio.state.move_pointer(at.into(), InputTime::now());
        studio.pause(Duration::from_millis(150))?;
        assert!(
            asked(&studio.state, &other),
            "the password follows the mouse"
        );
    }
    println!("ok: the password stays on the main screen wherever the mouse goes");

    write_settings("main-screen = offscreen")?;
    studio.wait_for("another main screen takes over", |state| {
        asked(state, &here)
    })?;
    studio.pause(Duration::from_millis(1500))?;
    let full = words(studio)?;
    assert!(full > 3, "the details are missing: {full}");
    studio.save(&format!("{picture}.main.ppm"))?;
    write_settings("main-screen = eDP-1")?;
    studio.wait_for("and gives it back", |state| asked(state, &other))?;
    studio.pause(Duration::from_millis(1500))?;
    assert_eq!(words(studio)?, 0);

    studio.state.remove_output(&other);
    studio.state.arrange_screens();
    studio.wait_for(
        "the screen that is left asks when it is unplugged",
        |state| asked(state, &here),
    )?;
    studio.pause(Duration::from_millis(1500))?;
    assert!(words(studio)? > 3, "the details did not move");
    studio.state.space.map_output(&other, (SIZE.0, 0));
    studio.state.arrange_screens();
    studio.wait_for("the main screen asks again when it is back", |state| {
        asked(state, &other)
    })?;
    force_open(studio)?;
    studio.wait_for("the desktop returns", |state| {
        !state.lock.is_on() && !state.lock.moving()
    })?;
    studio.state.remove_output(&other);
    Ok(())
}

fn check_front(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    meet_moon()?;
    write_settings("clock = 12")?;
    let folder = std::env::var("XDG_CONFIG_HOME")?;
    let window = studio.state.space.elements().next().unwrap().clone();
    let keyboard = studio.state.seat.get_keyboard().unwrap();
    let keyed = |state: &Euphony| state.lock_target().map(KeyFocus::Surface);
    let shut = |state: &Euphony| state.lock.is_confirmed() && state.lock_target().is_some();
    let open = |state: &Euphony| !state.lock.is_on() && !state.lock.moving();
    let file = wallpaper::place().ok_or("no config folder")?;
    let scenery = format!("{folder}/scenery.png");
    let made = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-nostdin", "-f", "lavfi", "-i"])
        .arg("gradients=size=1920x1080:c0=0x1d2b44:c1=0x6f7f8f:c2=0xc9a27c:nb_colors=3:x0=0:y0=0:x1=900:y1=1080:duration=0.04")
        .args(["-vf", "drawgrid=w=96:h=96:t=5:c=0x2a3a30"])
        .args(["-frames:v", "1", &scenery])
        .status()?;
    assert!(made.success());
    wallpaper::hang(Path::new(&scenery), (SIZE.0 as u32, SIZE.1 as u32), &file)?;
    studio.wait_for("the wallpaper hangs", |state| {
        state.wall.shows().is_some() && !state.wall.moving()
    })?;
    studio.wait_for_stillness()?;

    let bare = (1500, 1000);
    let corner = (1780, 1030);
    let paper = studio.pixel(corner)?;
    let place = studio.rect(&window);
    let inside = (place.loc.x + 40, place.loc.y + place.size.h - 40);
    let content = studio.pixel(inside)?;
    let near = |a: [u8; 4], b: [u8; 4], by: u8| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= by);
    studio.tap(&[LOGO, ESCAPE]);
    let begun = Instant::now();
    while !shut(&studio.state) {
        studio.step()?;
        let seen = studio.pixel(corner)?;
        assert!(near(seen, paper, 2), "the wallpaper flickered: {seen:?}");
        assert!(begun.elapsed() < PATIENCE, "the screen never locked");
    }
    println!(
        "ok: windows dissolve into the wallpaper, locked after {:?}",
        begun.elapsed()
    );
    assert_eq!(locker_name(&studio.state).as_deref(), Some("euphony-ui"));
    studio.pause(Duration::from_millis(2400))?;
    assert_ne!(studio.pixel(inside)?, content);
    studio.save(&format!("{picture}.rest.ppm"))?;
    assert!(!studio.state.animating());
    let pid = studio.state.guard.process(Ward::Locker).unwrap();
    let busy = || -> Result<u64, Box<dyn Error>> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"))?;
        let fields: Vec<&str> = stat
            .rsplit(')')
            .next()
            .unwrap()
            .split_whitespace()
            .collect();
        Ok(fields[11].parse::<u64>()? + fields[12].parse::<u64>()?)
    };
    let second = || std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() % 60;
    while !(3..56).contains(&second()) {
        studio.step()?;
    }
    let begun = Instant::now();
    loop {
        let before = busy()?;
        studio.pause(Duration::from_secs(2))?;
        let spent = busy()? - before;
        if spent <= 1 {
            break;
        }
        assert!(
            begun.elapsed() < PATIENCE,
            "the lock screen is busy at rest: {spent}"
        );
    }
    println!("ok: at rest it does nothing and holds {}", share_of(pid));

    let socket = PathBuf::from(std::env::var("XDG_RUNTIME_DIR")?)
        .join(format!("euphony-{}", studio.state.socket.display()));
    for app in ["Messages", "Mail", "Messages"] {
        UnixStream::connect(&socket)?.write_all(format!("noted {app}\n").as_bytes())?;
        studio.run(8)?;
    }
    let badge = (SIZE.0 - 28 - 336 + 20, 64 + 31);
    studio.pause(Duration::from_millis(900))?;
    let badged = studio.pixel(badge)?;
    let art = format!("{folder}/cover.png");
    let made = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-nostdin", "-f", "lavfi", "-i"])
        .arg("gradients=size=600x600:c0=0xb4643c:c1=0x3c5a78:nb_colors=2:duration=0.04")
        .args(["-frames:v", "1", &art])
        .status()?;
    assert!(made.success());
    let jukebox = Jukebox {
        playing: true,
        song: 0,
        art: format!("file://{art}"),
        place: STARTED,
        site: "https://www.youtube.com/watch",
    };
    let connection = zbus::block_on(
        zbus::connection::Builder::session()
            .serve_at("/org/mpris/MediaPlayer2", jukebox)
            .name("org.mpris.MediaPlayer2.test")
            .build(),
    )?;
    studio.pause(Duration::from_millis(1500))?;
    studio.save(&format!("{picture}.music.ppm"))?;
    println!("ok: notifications are counted and music has its card, {badged:?}");

    let line = (bare.0 / 96 * 96 + 2, 1000);
    let sharp = studio.pixel(line)?;
    studio.tap(&[LEFT]);
    let mut shades = vec![sharp];
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(1200) {
        studio.step()?;
        let seen = studio.pixel(line)?;
        if shades.last() != Some(&seen) {
            shades.push(seen);
        }
    }
    let jump = shades
        .windows(2)
        .flat_map(|pair| (0..3).map(|part| pair[0][part].abs_diff(pair[1][part])))
        .max();
    assert!(shades.len() > 4 && jump < Some(40), "{shades:?}");
    assert!(matches!(
        studio.state.cursor,
        smithay::input::pointer::CursorImageStatus::Hidden
    ));
    studio.save(&format!("{picture}.awake.ppm"))?;
    let aside = Point::from((300.0, 800.0));
    let spot = (302, 805);
    let bare_spot = studio.settled(spot)?;
    studio.state.move_pointer(aside, InputTime::now());
    studio.pause(Duration::from_millis(300))?;
    let arrow = studio.pixel(spot)?;
    assert!(!near(arrow, bare_spot, 40), "no pointer: {arrow:?}");
    studio.save(&format!("{picture}.pointer.ppm"))?;
    studio.tap(&[CTRL]);
    studio.pause(Duration::from_millis(300))?;
    let gone = studio.pixel(spot)?;
    assert!(
        near(gone, bare_spot, 3),
        "{bare_spot:?} {arrow:?} {gone:?} {:?}",
        studio.state.cursor
    );
    println!("ok: moving the mouse shows the pointer and a key hides it");
    println!("ok: a key blurs the wallpaper in {} steps", shades.len());

    let blurred = studio.pixel(line)?;
    studio.pause(Duration::from_secs(2))?;
    let clock = busy()?;
    studio.pause_paced(Duration::from_secs(4))?;
    let spent = busy()? - clock;
    assert!(spent <= 60, "waiting for a password is busy: {spent}");
    println!("ok: waiting for a password costs {spent} ticks in 4 s at 144 Hz");
    studio.scroll(120);
    let back = studio.settled(line)?;
    assert!(near(back, sharp, 3), "{back:?} is not {sharp:?}");
    studio.scroll(-30);
    let back = studio.settled(line)?;
    assert!(near(back, sharp, 3), "a small scroll opened it: {back:?}");
    studio.scroll(-120);
    let woken = studio.settled(line)?;
    assert!(near(woken, blurred, 6), "{woken:?} is not {blurred:?}");
    println!("ok: scrolling up opens the password, down puts it away, a little does nothing");

    let film = Jukebox {
        playing: true,
        song: 1,
        art: format!("file://{art}"),
        place: STARTED,
        site: "https://www.youtube.com/watch",
    };
    let films = zbus::block_on(
        zbus::connection::Builder::session()
            .serve_at("/org/mpris/MediaPlayer2", film)
            .serve_at("/org/mpris/MediaPlayer2", Named("Films"))
            .name("org.mpris.MediaPlayer2.films")
            .build(),
    )?;
    studio.pause(Duration::from_millis(1500))?;
    studio.save(&format!("{picture}.players.ppm"))?;
    let title = |studio: &mut Studio| -> Result<Vec<[u8; 4]>, Box<dyn Error>> {
        (875..1000).map(|x| studio.pixel((x, 657))).collect()
    };
    let before = title(studio)?;
    studio.click((960.0 + 59.0, 622.0 - 28.0).into())?;
    studio.pause(Duration::from_millis(1500))?;
    studio.save(&format!("{picture}.picked.ppm"))?;
    assert_ne!(title(studio)?, before, "the other player was not picked");
    studio.click((960.0 - 59.0, 622.0 - 28.0).into())?;
    studio.state.move_pointer(aside, InputTime::now());
    studio.pause(Duration::from_millis(3000))?;
    let back = title(studio)?;
    let same = back.iter().zip(&before).all(|(a, b)| near(*a, *b, 6));
    assert!(same, "{back:?} is not {before:?}");
    println!("ok: the card can switch between two players");
    zbus::block_on(films.close())?;
    studio.pause(Duration::from_millis(1200))?;

    let play = Point::from((960.0, 622.0 + 164.0 - 29.0));
    let playing = || {
        let jukebox = connection
            .object_server()
            .interface::<_, Jukebox>("/org/mpris/MediaPlayer2");
        zbus::block_on(async { jukebox.await.unwrap().get().await.playing })
    };
    studio.click(play)?;
    studio.pause(Duration::from_millis(600))?;
    assert!(!playing());
    studio.click(play)?;
    studio.pause(Duration::from_millis(600))?;
    assert!(playing());
    println!("ok: the music can be paused without opening the lock");
    let place = || {
        let jukebox = connection
            .object_server()
            .interface::<_, Jukebox>("/org/mpris/MediaPlayer2");
        zbus::block_on(async { jukebox.await.unwrap().get().await.place })
    };
    let at = |share: f64| Point::from((812.0 + 296.0 * share, 716.5));
    studio.state.move_pointer(at(0.2), InputTime::now());
    studio.pause(Duration::from_millis(300))?;
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Pressed, InputTime::now());
    for step in 1..=12 {
        let share = 0.2 + 0.3 * f64::from(step) / 12.0;
        studio.state.move_pointer(at(share), InputTime::now());
        studio.step()?;
    }
    studio.pause(Duration::from_millis(300))?;
    studio.save(&format!("{picture}.line.ppm"))?;
    assert_eq!(place(), STARTED);
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    studio.pause(Duration::from_millis(500))?;
    assert!((place() - 120_000_000).abs() < 5_000_000, "{}", place());
    assert!(shut(&studio.state));
    println!("ok: the line of a song can be dragged on the lock too");
    studio.click((836.0, 668.0).into())?;
    studio.pause(Duration::from_millis(250))?;
    studio.save(&format!("{picture}.growing.ppm"))?;
    studio.pause(Duration::from_millis(1200))?;
    studio.save(&format!("{picture}.cover.ppm"))?;
    println!("ok: a click on the cover makes it large");
    studio.click((960.0, 460.0).into())?;
    studio.pause(Duration::from_millis(900))?;

    if pretends("EUPHONY_TEST_PASSWORD") {
        for key in [T, E, S] {
            studio.tap(&[key]);
        }
        studio.pause(Duration::from_millis(500))?;
        studio.save(&format!("{picture}.typed.ppm"))?;
        studio.tap(&[ENTER]);
        studio.pause(Duration::from_millis(200))?;
        studio.save(&format!("{picture}.checking.ppm"))?;
        studio.pause(Duration::from_millis(330))?;
        studio.save(&format!("{picture}.shaking.ppm"))?;
        studio.pause(Duration::from_millis(700))?;
        studio.save(&format!("{picture}.wrong.ppm"))?;
        assert!(shut(&studio.state));
        assert_eq!(keyboard.current_focus(), keyed(&studio.state));
        println!("ok: a wrong password opens nothing");
        for key in [T, E, S, T, ENTER] {
            studio.tap(&[key]);
        }
        let begun = Instant::now();
        while studio.state.lock.is_on() {
            studio.step()?;
            assert!(begun.elapsed() < PATIENCE, "the right password is refused");
        }
        studio.save(&format!("{picture}.leaving.ppm"))?;
        let seen = studio.pixel(line)?;
        assert!(near(seen, sharp, 3), "{seen:?} is not {sharp:?}");
        studio.wait_for("the right password brings the windows back", open)?;
        studio.pause(Duration::from_millis(500))?;
        assert_eq!(keyboard.current_focus(), KeyFocus::of(&window));
        assert_eq!(studio.pixel(inside)?, content);
        assert_eq!(studio.state.guard.process(Ward::Locker), None);
    } else {
        force_open(studio)?;
        studio.wait_for("the way out opens it", open)?;
    }
    zbus::block_on(connection.close())?;

    studio.state.lock_screen();
    for crash in 1..=2 {
        studio.wait_for("our own lock screen locks", shut)?;
        assert_eq!(locker_name(&studio.state).as_deref(), Some("euphony-ui"));
        let old = studio.state.guard.process(Ward::Locker).unwrap();
        signal("-KILL", old)?;
        let begun = Instant::now();
        while studio
            .state
            .guard
            .process(Ward::Locker)
            .is_none_or(|new| new == old)
        {
            studio.step()?;
            assert!(studio.state.lock.is_on());
            assert!(near(studio.pixel(bare)?, paper, 2) || crash == 2);
            assert_ne!(studio.pixel(inside)?, content);
            assert!(begun.elapsed() < PATIENCE, "it never came back");
        }
    }
    studio.wait_for("after two crashes swaylock takes over", shut)?;
    studio.pause(Duration::from_millis(500))?;
    assert_eq!(locker_name(&studio.state).as_deref(), Some("swaylock"));
    studio.save(&format!("{picture}.spare.ppm"))?;
    for _ in 0..2 {
        let old = studio.state.guard.process(Ward::Locker).unwrap();
        signal("-KILL", old)?;
        let begun = Instant::now();
        while studio
            .state
            .guard
            .process(Ward::Locker)
            .is_none_or(|new| new == old)
        {
            studio.step()?;
            assert!(studio.state.lock.is_on());
            assert_ne!(studio.pixel(inside)?, content);
            assert!(begun.elapsed() < LOCKER_RETRY + PATIENCE, "it gave up");
        }
        studio.wait_for("the lock screen returns", shut)?;
    }
    println!("ok: a lock screen that keeps failing never opens the screen");
    force_open(studio)?;
    studio.wait_for("and the way out works there too", open)?;
    studio.pause(Duration::from_millis(500))?;
    assert_eq!(studio.pixel(inside)?, content);
    assert_eq!(studio.state.guard.process(Ward::Locker), None);
    studio.state.lock_screen();
    studio.wait_for("the next lock is our own again", shut)?;
    assert_eq!(locker_name(&studio.state).as_deref(), Some("euphony-ui"));
    let beside = screen("beside");
    let _global = beside.create_global::<Euphony>(&studio.state.display);
    studio.state.space.map_output(&beside, (SIZE.0, 0));
    let other = beside.clone();
    studio.wait_for(
        "a screen plugged in while locked is covered",
        move |state| state.lock.surface_on(&other).is_some(),
    )?;
    let first = std::mem::replace(&mut studio.output, beside);
    studio.pause(Duration::from_millis(1200))?;
    studio.save(&format!("{picture}.second.ppm"))?;
    let quiet = studio.pixel(bare)?;
    assert!(near(quiet, paper, 2), "{quiet:?}");
    let beside = std::mem::replace(&mut studio.output, first);
    studio.state.remove_output(&beside);
    studio.pause(Duration::from_millis(500))?;
    assert!(shut(&studio.state));
    assert_eq!(keyboard.current_focus(), keyed(&studio.state));
    force_open(studio)?;
    studio.wait_for("it opens", open)
}

fn force_open(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let mut asked = Command::new("euphony-ui").arg("unlock").spawn()?;
    let begun = Instant::now();
    loop {
        studio.step()?;
        if let Some(ended) = asked.try_wait()? {
            assert!(ended.success(), "the way out is closed");
            return Ok(());
        }
        assert!(begun.elapsed() < PATIENCE, "nobody opened the lock");
    }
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

fn meet_moon() -> Result<(), Box<dyn Error>> {
    let profile = Profile::ours().ok_or("no config folder")?;
    let photo = lists::locate("euphony/moon.png").ok_or("no config folder")?;
    let paint = |index: usize| {
        let (x, y) = ((index % 480) as f32 - 240.0, (index / 480) as f32 - 160.0);
        if x.hypot(y) < 90.0 {
            [210, 226, 240, 255]
        } else {
            [120, 74, 58, 255]
        }
    };
    let image = Image {
        pixels: (0..480 * 320).map(paint).collect(),
        width: 480,
        height: 320,
    };
    std::fs::create_dir_all(photo.parent().ok_or("no folder")?)?;
    pngs::write(File::create(&photo)?, &image, &[])?;
    profile.wear(&photo)?;
    Ok(profile.rename("Moon")?)
}

fn check_flock(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    for count in 2..=4 {
        studio.tap(&[LOGO, T]);
        studio.wait_for("another window opens", |state| {
            state.space.elements().count() == count
        })?;
        studio.pause(Duration::from_millis(500))?;
    }
    studio.wait_for_stillness()?;
    let places = |studio: &Studio| -> Vec<_> {
        let windows = studio.state.space.elements();
        windows.map(|window| studio.rect(window)).collect()
    };
    let before = places(studio);
    let looks = studio.colors()?;
    let flights = |state: &Euphony| state.stars.flights.len();
    let lock = |studio: &mut Studio, name: &str| -> Result<Duration, Box<dyn Error>> {
        studio.tap(&[LOGO, ESCAPE]);
        let begun = Instant::now();
        while !studio.state.lock.is_on() {
            studio.step()?;
            assert!(begun.elapsed() < PATIENCE, "it never locked");
        }
        let begun = Instant::now();
        assert_eq!(flights(&studio.state), 4, "not every window is a star");
        let mut shots = [0.25, 0.4, 0.55, 0.75, 0.95].into_iter().peekable();
        while !studio.state.lock.is_confirmed() {
            studio.step()?;
            let seen = |flight: &euphony_shell::stars::Flight| flight.body().is_some();
            if studio.state.stars.flights.iter().any(seen) {
                assert!(!studio.state.lock.hides_everything());
            }
            let progress = studio.state.stars.flights[0].progress();
            if let Some(share) = shots.next_if(|share| progress >= *share) {
                studio.save(&format!("{picture}.{name}-{share}.ppm"))?;
            }
        }
        Ok(begun.elapsed())
    };
    let took = lock(studio, "leave")?;
    assert!(took < Duration::from_millis(1450), "it had to be hurried");
    println!("ok: every window leaves as a star, locked after {took:?}");
    studio.pause(Duration::from_millis(2500))?;
    assert!(!studio.state.stars.moving());

    force_open(studio)?;
    let begun = Instant::now();
    let mut shots = [0.8, 0.6, 0.4, 0.2].into_iter().peekable();
    while studio.state.lock.moving() {
        studio.step()?;
        let flight = studio.state.stars.flights.first();
        let progress = flight.map_or(0.0, |flight| flight.progress());
        if let Some(share) = shots.next_if(|share| progress <= *share) {
            studio.save(&format!("{picture}.return-{share}.ppm"))?;
        }
        assert!(begun.elapsed() < PATIENCE, "they never came back");
    }
    println!("ok: they come back as stars in {:?}", begun.elapsed());
    studio.wait_for_stillness()?;
    assert_eq!(places(studio), before);
    assert_eq!(flights(&studio.state), 0);
    assert_eq!(studio.colors()?, looks, "something looks different now");

    lock(studio, "again")?;
    studio.pause(Duration::from_millis(400))?;
    force_open(studio)?;
    studio.pause(Duration::from_millis(250))?;
    let middle = studio.state.stars.flights[0].progress();
    assert!(middle > 0.0 && middle < 1.0);
    studio.state.lock_screen();
    studio.wait_for("it locks again while the stars return", |state| {
        state.lock.is_confirmed()
    })?;
    force_open(studio)?;
    studio.wait_for("and it still opens", |state| {
        !state.lock.is_on() && !state.lock.moving()
    })?;
    studio.pause(Duration::from_millis(900))?;
    assert_eq!(places(studio), before);
    println!("ok: the stars can turn around on their way");

    let mut components = Command::new("euphony-ui")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    let greeted = check_greeting(studio, picture);
    components.kill()?;
    components.wait()?;
    greeted
}

fn check_greeting(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let output = studio.output.clone();
    studio.wait_for("the notch appears", move |state| {
        state.work_area(&output).unwrap().size.h < SIZE.1
    })?;
    studio.pause(Duration::from_millis(900))?;
    let beside = (960 - 82, 12);
    let bare = studio.pixel(beside)?;
    let notch = studio.pixel((960 - 60, 12))?;
    studio.tap(&[LOGO, ESCAPE]);
    studio.wait_for("it locks with a notch", |state| state.lock.is_confirmed())?;
    studio.pause(Duration::from_millis(700))?;
    force_open(studio)?;
    let begun = Instant::now();
    let mut widened = false;
    let mut shots = [60, 200, 400, 800, 1250].into_iter().peekable();
    while begun.elapsed() < Duration::from_millis(2600) {
        studio.step()?;
        widened |= studio.pixel(beside)? == notch;
        if let Some(at) = shots.next_if(|at| begun.elapsed() >= Duration::from_millis(*at)) {
            studio.save(&format!("{picture}.hello-{at}.ppm"))?;
        }
    }
    assert!(widened, "nobody says welcome back");
    assert_eq!(studio.pixel(beside)?, bare, "the welcome never ends");
    println!("ok: the notch says welcome back and closes again");
    Ok(())
}

fn check_lock(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let window = studio.state.space.elements().next().unwrap().clone();
    let keyboard = studio.state.seat.get_keyboard().unwrap();
    let inside = studio.rect(&window).loc + Point::from((40, 200));
    let wall = backdrop().map(|channel| (channel * 255.0).round() as u8);
    let hidden = |pixel: [u8; 4]| {
        (0..=36).any(|percent| {
            let shaded = |channel: u8, ground: u8| {
                let share = percent as f32 / 100.0;
                f32::from(channel) * (1.0 - share) + f32::from(ground) * share
            };
            let meant = [
                shaded(wall[0], 12),
                shaded(wall[1], 12),
                shaded(wall[2], 16),
            ];
            let near = |(is, meant): (&u8, f32)| (f32::from(*is) - meant).abs() <= 1.5;
            pixel.iter().zip(meant).all(near)
        })
    };
    studio.wait_for_stillness()?;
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
    assert!(
        matches!(
            studio.state.cursor,
            smithay::input::pointer::CursorImageStatus::Hidden
        ),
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
    force_open(studio)?;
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
    force_open(studio)?;
    studio.wait_for("it unlocks after sleep", |state| {
        !state.lock.is_on() && !state.lock.moving()
    })?;

    studio
        .state
        .darken_when_idle(Some(Duration::from_millis(1500)));
    studio.pause(Duration::from_millis(1000))?;
    studio.state.idle.touched();
    studio.pause(Duration::from_millis(1000))?;
    assert!(!studio.state.night.is_on());
    println!("ok: using the computer keeps the screens on");
    let surface = window.toplevel().unwrap().wl_surface().clone();
    studio.state.inhibit(surface.clone());
    studio.pause(Duration::from_millis(2500))?;
    assert!(!studio.state.night.is_on());
    println!("ok: a playing video keeps the screens on");
    studio.state.uninhibit(surface);
    let frame = studio.rect(&window);
    let spot = (inside.x, frame.loc.y + frame.size.h - 40);
    let content = studio.pixel(spot)?;
    assert!(!hidden(content), "the window looks like the wallpaper");
    let mut shades = Vec::new();
    let begun = Instant::now();
    while !studio.state.night.is_dark() {
        studio.step()?;
        let alpha = studio.state.night.alpha();
        if alpha > 0.0 {
            shades.push(alpha);
        }
        assert!(begun.elapsed() < PATIENCE, "the screens never went dark");
    }
    let largest = shades.windows(2).map(|pair| pair[1] - pair[0]);
    assert!(shades.len() > 30 && largest.fold(0.0, f32::max) < 0.1);
    studio.run(5)?;
    assert_eq!(studio.pixel(spot)?[..3], [0, 0, 0]);
    assert!(!studio.state.animating() && !studio.state.lock.is_on());
    println!(
        "ok: the screens fade to black in {} steps, unlocked",
        shades.len()
    );

    let press = |studio: &mut Studio, state| {
        let now = InputTime::now();
        studio.state.press_button(RIGHT_BUTTON, state, now);
    };
    let count = studio.state.space.elements().count();
    studio.tap(&[LOGO, Q]);
    studio.wait_for("a key brings the picture back", |state| {
        !state.night.moving() && !state.night.is_on()
    })?;
    studio.pause(Duration::from_millis(300))?;
    assert_eq!(studio.state.space.elements().count(), count);
    assert_eq!(studio.pixel(spot)?, content);
    assert_eq!(keyboard.modifier_state(), Default::default());
    println!("ok: any key wakes the screens without a password and does nothing else");

    studio.wait_for("the screens go dark again", |state| state.night.is_on())?;
    studio.pause(Duration::from_millis(700))?;
    let middle = studio.state.night.alpha();
    assert!(middle > 0.05 && middle < 0.95);
    press(studio, ButtonState::Pressed);
    studio.step()?;
    assert!((studio.state.night.alpha() - middle).abs() < 0.2);
    press(studio, ButtonState::Released);
    studio.wait_for("the picture returns midway", |state| {
        !state.night.moving() && !state.night.is_on()
    })?;
    println!("ok: the fade turns around midway without a jump");

    studio.tap(&[LOGO, ESCAPE]);
    studio.wait_for("Super+Escape still locks", |state| {
        state.lock.is_confirmed()
    })?;
    studio.wait_for("a locked screen goes dark too", |state| {
        state.night.is_dark()
    })?;
    studio.state.stir();
    studio.pause(Duration::from_millis(700))?;
    assert!(studio.state.lock.is_confirmed());
    println!("ok: waking a locked screen still asks for the password");
    force_open(studio)?;
    studio.wait_for("it opens again", |state| {
        !state.lock.is_on() && !state.lock.moving()
    })?;

    write_settings("lock-when-off = yes")?;
    studio.wait_for("the settings can ask for a lock", |state| {
        state.choices.lock_when_off
    })?;
    studio.wait_for("the screens go dark with that setting", |state| {
        state.night.is_dark()
    })?;
    studio.wait_for("they lock themselves in the dark", |state| {
        state.lock.is_confirmed() && locker(state).is_some()
    })?;
    studio.state.stir();
    let brightest = wall[..3].iter().max().unwrap() + 1;
    while studio.state.night.moving() {
        studio.step()?;
        let pixel = studio.pixel(spot)?;
        assert!(pixel[..3].iter().all(|part| *part <= brightest));
    }
    studio.step()?;
    assert!(hidden(studio.pixel(spot)?));
    println!("ok: waking up shows the lock and never the desktop");
    force_open(studio)?;
    studio.wait_for("the password opens it", |state| {
        !state.lock.is_on() && !state.lock.moving()
    })?;
    std::fs::remove_file(lists::locate(SETTINGS_FILE).unwrap())?;
    studio.wait_for("without the file nothing locks by itself", |state| {
        !state.choices.lock_when_off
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

fn check_horizon(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    const LAPTOP: &str = "screens = offscreen 0,0 eDP-1 1920,0";
    let (here, other) = (studio.output.clone(), screen("eDP-1"));
    let global = other.create_global::<Euphony>(&studio.state.display);
    studio.state.space.map_output(&other, (SIZE.0, 0));
    write_settings(LAPTOP)?;
    studio.wait_for("the laptop stands on the right", |state| {
        state.corner_of(&other) == Some((SIZE.0, 0))
    })?;
    let mut components = Command::new("euphony-ui")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    let barred = |state: &Euphony| {
        [&here, &other].map(|output| {
            let whole = state.space.output_geometry(output);
            whole.is_some() && state.work_area(output) != whole
        })
    };
    studio.wait_for("every screen has a Horizon at first", |state| {
        barred(state) == [true; 2]
    })?;
    let window = studio.state.space.elements().next().unwrap().clone();
    studio.state.throw(1);
    studio.pause(Duration::from_millis(900))?;
    let free = studio.rect(&window);
    assert!(free.loc.x > SIZE.0, "{free:?}");
    studio.watch(&other);
    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    let below = Rectangle::new((SIZE.0, 32).into(), (SIZE.0, SIZE.1 - 32).into());
    studio.expect(&window, below)?;
    assert!(!is_titled(&window));
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.with.ppm"))?;

    write_settings(&format!("{LAPTOP}\nwithout-horizon = eDP-1"))?;
    studio.pause(Duration::from_millis(120))?;
    studio.save(&format!("{picture}.leaving.ppm"))?;
    studio.wait_for("Horizon leaves the laptop and keeps the monitor", |state| {
        barred(state) == [true, false]
    })?;
    studio.pause(Duration::from_millis(700))?;
    assert_eq!(studio.rect(&window), below);
    assert!(is_titled(&window));
    studio.save(&format!("{picture}.without.ppm"))?;
    println!("ok: a maximized window without Horizon keeps its own title");
    let button = |x: i32| Point::from((f64::from(SIZE.0 + x), 16.0));
    studio.click(button(1876))?;
    studio.follow(&window)?;
    studio.expect(&window, free)?;
    println!("ok: the button in that title restores it");
    studio.tap(&[LOGO, M]);
    studio.follow(&window)?;
    studio.expect(&window, below)?;
    studio.tap(&[LOGO, F11]);
    studio.follow(&window)?;
    studio.expect(&window, Rectangle::new((SIZE.0, 0).into(), SIZE.into()))?;
    assert!(!is_titled(&window));
    studio.tap(&[LOGO, F11]);
    studio.follow(&window)?;
    studio.expect(&window, below)?;
    println!("ok: fullscreen still has no title");
    studio.pause(Duration::from_millis(500))?;

    studio.watch(&here);
    studio.pause(Duration::from_millis(300))?;
    let empty = studio.colors()?;
    studio.state.minimize(&window);
    let mut seen = Vec::new();
    while !studio.state.stars.flights.is_empty() {
        studio.step()?;
        let flight = studio.state.stars.flights.first();
        let Some(star) = flight.and_then(|flight| flight.star()) else {
            continue;
        };
        let at = (star.center.x as i32, star.center.y as i32);
        if at.1 > 60 && (40..SIZE.0 - 40).contains(&at.0) {
            let place = (at.1 * SIZE.0 + at.0) as usize * 3;
            let now = studio.pixel(at)?;
            seen.push(now[..3] != empty[place..place + 3]);
            if seen.len() == 12 {
                studio.save(&format!("{picture}.crossing.ppm"))?;
            }
        }
    }
    assert!(seen.len() > 12, "the star never crossed: {}", seen.len());
    assert!(!seen.contains(&false), "the star is not drawn there");
    assert_eq!(studio.state.stars_on(&here).count(), 1);
    assert_eq!(studio.state.stars_on(&other).count(), 0);
    println!("ok: the star crosses to the Horizon on the other screen");
    studio.pause(Duration::from_millis(1500))?;
    assert!(!studio.state.animating());
    studio.save(&format!("{picture}.star.ppm"))?;
    studio.press((960.0, 16.0).into(), RIGHT_BUTTON)?;
    studio.wait_for("that notch calls the window back", |state| {
        state.space.elements().count() == 1
    })?;
    studio.wait_for("the window has landed", |state| {
        state.stars.flights.is_empty()
    })?;
    assert_eq!(studio.rect(&window), below);
    println!("ok: it returns to the screen it came from");

    studio.watch(&other);
    studio.state.remove_output(&here);
    let gone = studio.global.clone();
    studio.state.display.remove_global::<Euphony>(gone);
    studio.state.arrange_screens();
    studio.wait_for("Horizon moves to the only screen left", |state| {
        barred(state) == [false, true]
    })?;
    studio.pause(Duration::from_millis(900))?;
    assert!(!is_titled(&window));
    studio.save(&format!("{picture}.alone.ppm"))?;
    studio.global = here.create_global::<Euphony>(&studio.state.display);
    studio.state.space.map_output(&here, (SIZE.0 * 2, 0));
    studio.state.arrange_screens();
    studio.wait_for("and goes back when the monitor returns", |state| {
        barred(state) == [true, false]
    })?;
    studio.pause(Duration::from_millis(700))?;
    assert_eq!(studio.rect(&window), below);
    assert!(is_titled(&window));

    write_settings(LAPTOP)?;
    studio.wait_for("Horizon returns to every screen", |state| {
        barred(state) == [true; 2]
    })?;
    studio.pause(Duration::from_millis(900))?;
    assert!(!is_titled(&window));
    assert_eq!(studio.rect(&window), below);
    components.kill()?;
    components.wait()?;
    studio.watch(&here);
    studio.state.remove_output(&other);
    studio.state.display.remove_global::<Euphony>(global);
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
        studio.pause(Duration::from_millis(150))?;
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
    studio.tap(&[LOGO, SHIFT, T]);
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
        ("pw-play", ""),
        ("busctl", "b true"),
        ("apt-get", "Inst libdrm2 [2.4.1] (2.4.2 Pop [amd64])"),
        (
            "dpkg-query",
            "libdrm2:amd64: /usr/lib/x86_64-linux-gnu/libdrm.so.2",
        ),
    ] {
        let path = tools.join(name);
        let calls = calls.display();
        let script =
            format!("#!/bin/sh\necho \"{name} $*\" >> {calls}\n{PROFILES}\necho \"{answer}\"\n");
        std::fs::write(&path, script)?;
        std::fs::set_permissions(&path, Permissions::from_mode(0o755))?;
    }
    let mut search = tools.into_os_string();
    search.push(":");
    search.push(std::env::var_os("PATH").unwrap_or_default());
    Ok(search)
}

fn name_radios(folder: &Path) -> Result<OsString, Box<dyn Error>> {
    let tools = folder.join("names");
    std::fs::create_dir_all(&tools)?;
    for (name, asked, answer, other) in [
        ("nmcli", "TYPE,NAME", "802-11-wireless:Studio", "enabled"),
        (
            "bluetoothctl",
            "Connected",
            "Device 00:00:00:00:00:01 Quiet Buds of the Neighbour",
            "Powered: yes",
        ),
    ] {
        let path = tools.join(name);
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in *{asked}*) echo \"{answer}\";; *) echo \"{other}\";; esac\n"
        );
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

fn write_settings(text: &str) -> Result<(), Box<dyn Error>> {
    let lines: Vec<String> = text.lines().map(String::from).collect();
    Ok(lists::write(SETTINGS_FILE, &lines)?)
}

fn check_settings(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let (here, other) = (studio.output.clone(), screen("other"));
    studio.state.space.map_output(&other, (SIZE.0, 0));
    studio.state.arrange_screens();
    let window = studio.state.space.elements().next().unwrap().clone();
    let first = studio.rect(&window);
    let corners = |state: &Euphony| [&here, &other].map(|output| state.corner_of(output));
    let usual = [Some((0, 0)), Some((SIZE.0, 0))];
    assert_eq!(corners(&studio.state), usual);

    for (screens, places) in [
        ("offscreen 1920,0 other 0,0", [(1920, 0), (0, 0)]),
        ("offscreen 0,1080 other 0,0", [(0, 1080), (0, 0)]),
        ("offscreen 0,0 other 0,1080", [(0, 0), (0, 1080)]),
        ("offscreen 0,0 other -1920,-200", [(1920, 200), (0, 0)]),
    ] {
        let corner = |studio: &Studio| Point::from(studio.state.corner_of(&here).unwrap());
        let before = corner(studio);
        let pointer = studio.state.pointer_location() - before.to_f64();
        studio.tap(&[LOGO, M]);
        studio.follow(&window)?;
        write_settings(&format!("screens = {screens}"))?;
        studio.wait_for("the screens move while the desktop runs", |state| {
            corners(state) == places.map(Some)
        })?;
        let after = corner(studio);
        studio.expect(&window, Rectangle::new(after, SIZE.into()))?;
        assert_eq!(studio.state.pointer_location() - after.to_f64(), pointer);
        studio.tap(&[LOGO, M]);
        studio.follow(&window)?;
        studio.expect(&window, Rectangle::new(first.loc + after, first.size))?;
        studio.tap(&[LOGO, ALT, RIGHT]);
        studio.tap(&[LOGO, ALT, RIGHT]);
        let last = if places[0] > places[1] { &here } else { &other };
        assert_eq!(studio.state.active_output().as_ref(), Some(last));
        let inside = after + Point::from((600, 400));
        studio.state.move_pointer(inside.to_f64(), InputTime::now());
        studio.state.focus(Some(window.clone()));
    }
    println!("ok: windows, their old size and the pointer move with their screen");

    studio.state.remove_output(&other);
    studio.state.arrange_screens();
    assert_eq!(studio.state.corner_of(&here), Some((0, 0)));
    studio.state.space.map_output(&other, (SIZE.0, 0));
    studio.state.arrange_screens();
    let places = [(1920, 200), (0, 0)].map(Some);
    assert_eq!(corners(&studio.state), places);
    println!("ok: a screen returns to its place when it is plugged in again");

    let good = "screens = offscreen 0,1080 other 0,0";
    for broken in [
        "screens = offscreen 0,0 other 1900,0",
        "screens = offscreen 0,0 other 2500,0",
        "screens = offscreen 0,0 other",
        "\u{0}\u{7f}=\n=\n= = =",
        "",
    ] {
        write_settings(good)?;
        studio.wait_for("a good file is used", |state| {
            corners(state)[0] == Some((0, 1080))
        })?;
        write_settings(broken)?;
        studio.wait_for("a broken one means the usual order", |state| {
            corners(state) == usual
        })?;
    }
    let path = lists::locate(SETTINGS_FILE).unwrap();
    write_settings(good)?;
    studio.wait_for("the good file is back", |state| corners(state) != usual)?;
    std::fs::write(&path, [0xff, 0xfe, 0x00, 0x9f])?;
    studio.wait_for("a file that is not text is ignored", |state| {
        corners(state) == usual
    })?;
    studio.state.remove_output(&other);
    studio.state.arrange_screens();

    studio
        .state
        .darken_when_idle(Some(Duration::from_millis(1200)));
    write_settings("screens-off = never")?;
    studio.wait_for("the screens may stay on forever", |state| {
        state.night_limit().is_none()
    })?;
    studio.pause(Duration::from_millis(1500))?;
    assert!(!studio.state.night.is_on());
    write_settings("screens-off = 5")?;
    studio.wait_for("or turn off after five minutes", |state| {
        state.night_limit() == Some(Duration::from_secs(300))
    })?;

    let log = path.with_file_name("wayland-log");
    let heard = |words: &str| std::fs::read_to_string(&log).is_ok_and(|log| log.contains(words));
    let command = format!("WAYLAND_DEBUG=1 foot 2> '{}'", log.display());
    studio.state.launch(&command);
    studio.wait_for("an application starts with the usual keyboard", |state| {
        state.space.elements().count() == 2 && heard("repeat_info(25, 600)")
    })?;
    write_settings("repeat-delay = 250\nrepeat-rate = 40\nwheel-speed = 2.5")?;
    studio.wait_for("keys repeat faster in open applications", |_| {
        heard("repeat_info(40, 250)")
    })?;
    let listener = studio.state.active_window().unwrap();
    let place = studio.rect(&listener).to_f64();
    let middle = place.loc + place.size.downscale(2.0).to_point();
    studio.state.move_pointer(middle, InputTime::now());
    for source in [AxisSource::Wheel, AxisSource::Finger] {
        studio.state.handle_input(InputEvent::<Mouse>::PointerAxis {
            event: Notch(source, 1.0),
        });
    }
    studio.wait_for("the wheel turns further, the touchpad does not", |_| {
        heard("axis_discrete(0, 2)") && heard("0, 37.5") && heard("0, 15.0")
    })?;
    std::fs::remove_file(path)?;
    studio.wait_for("deleting the file brings everything back", |state| {
        state.choices == Default::default()
    })
}

#[derive(Default)]
struct Machine {
    profile: String,
    profiles: Vec<&'static str>,
    orders: u32,
    blocked: String,
    asked: u32,
    slept: u32,
}

type Shared = Arc<Mutex<Machine>>;
struct Profiles(Shared);
struct Logind(Shared);

#[zbus::interface(name = "org.freedesktop.UPower.PowerProfiles")]
impl Profiles {
    #[zbus(property)]
    fn active_profile(&self) -> String {
        self.0.lock().unwrap().profile.clone()
    }

    #[zbus(property)]
    fn set_active_profile(&mut self, profile: String) {
        let mut machine = self.0.lock().unwrap();
        machine.profile = profile;
        machine.orders += 1;
    }

    #[zbus(property)]
    fn profiles(&self) -> Vec<Details> {
        let machine = self.0.lock().unwrap();
        let entry = |name: &&'static str| {
            let name = zbus::Variant::from(*name).try_into().unwrap();
            HashMap::from([("Profile".to_owned(), name)])
        };
        machine.profiles.iter().map(entry).collect()
    }
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Logind {
    #[zbus(property)]
    fn block_inhibited(&self) -> String {
        let mut machine = self.0.lock().unwrap();
        machine.asked += 1;
        machine.blocked.clone()
    }

    fn suspend(&self, interactive: bool) {
        assert!(!interactive);
        self.0.lock().unwrap().slept += 1;
    }
}

fn gets_nvidia(studio: &mut Studio, folder: &Path) -> Result<bool, Box<dyn Error>> {
    let (told, program) = (folder.join("eden.env"), folder.join("tools/eden"));
    let script = format!("#!/bin/sh\nenv > {0}.new\nmv {0}.new {0}\n", told.display());
    std::fs::write(&program, script)?;
    std::fs::set_permissions(&program, Permissions::from_mode(0o755))?;
    std::fs::create_dir_all(folder.join("applications"))?;
    let entry = "[Desktop Entry]\nName=Eden\nExec=eden\nPrefersNonDefaultGPU=true\n";
    std::fs::write(folder.join("applications/eden.desktop"), entry)?;
    let mut orbit = Command::new("euphony-ui")
        .arg("orbit")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .env("XDG_DATA_HOME", folder)
        .spawn()?;
    studio.wait_for("The Orbit opens", |state| {
        state.commanding_panel().is_some()
    })?;
    studio.pause(Duration::from_millis(500))?;
    for key in [E, D, E, N, ENTER] {
        studio.tap(&[key]);
        studio.pause(Duration::from_millis(100))?;
    }
    studio.wait_for("an application starts from it", |_| told.exists())?;
    let heard = std::fs::read_to_string(&told)?;
    std::fs::remove_file(told)?;
    studio.wait_for("The Orbit leaves", |state| {
        state.commanding_panel().is_none()
    })?;
    orbit.wait()?;
    Ok(heard.contains("__NV_PRIME_RENDER_OFFLOAD=1"))
}

fn check_modes(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let bus = |name| std::env::var(name).ok();
    let system = bus("DBUS_SYSTEM_BUS_ADDRESS").ok_or("this would reach the real computer")?;
    assert_eq!(bus("DBUS_SESSION_BUS_ADDRESS"), Some(system));
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME")?);
    std::fs::remove_file(folder.join("tools/busctl"))?;
    let found = PathBuf::from(std::env::var("XDG_RUNTIME_DIR")?).join("euphony-session/mode");
    std::fs::create_dir_all(found.parent().unwrap())?;
    let follow = |profile: &[&str]| {
        let ended = Command::new("euphony-ui")
            .arg("mode")
            .args(profile)
            .status();
        ended.is_ok_and(|status| status.success())
    };
    assert!(follow(&[]) && !found.exists());
    println!("ok: a computer without power modes is left alone");

    let machine = Shared::default();
    let see = || machine.lock().unwrap();
    see().profile = "balanced".into();
    see().profiles = vec!["balanced", "performance", "power-saver"];
    let name = "org.freedesktop.UPower.PowerProfiles";
    let _services = zbus::block_on(
        zbus::connection::Builder::system()
            .name(name)
            .name("org.freedesktop.login1")
            .serve_at(
                format!("/{}", name.replace('.', "/")),
                Profiles(machine.clone()),
            )
            .serve_at("/org/freedesktop/login1", Logind(machine.clone()))
            .build(),
    )?;
    let choose = |mode: &str| write_settings(&format!("mode = {mode}\nbattery-mode = {mode}"));
    let runs = |profile: &str| see().profile == profile;
    choose("maximum")?;
    studio.wait_for("choosing Maximum changes the computer", |_| {
        runs("performance")
    })?;
    assert_eq!(
        gets_nvidia(studio, &folder)?,
        Path::new(NVIDIA_DRIVER).exists()
    );
    println!("ok: an application gets the graphics card it asks for");
    choose("saver")?;
    studio.wait_for("so does choosing Saver", |_| runs("power-saver"))?;
    assert!(!gets_nvidia(studio, &folder)?);
    println!("ok: Saver keeps it off the NVIDIA card");
    assert_eq!(std::fs::read_to_string(&found)?, "balanced");
    println!("ok: the mode from before Euphony is remembered");
    for mode in [
        "maximum", "saver", "balanced", "saver", "balanced", "maximum",
    ] {
        choose(mode)?;
        studio.pause(Duration::from_millis(9))?;
    }
    studio.pause(Duration::from_millis(900))?;
    assert!(runs("performance"), "{}", see().profile);
    println!("ok: the last of many quick changes wins");

    see().orders = 0;
    studio.state.plugged = !is_plugged();
    studio.state.look_at_charger();
    assert_eq!(studio.state.plugged, is_plugged());
    studio.wait_for(
        "the mode is looked up again when the charger changes",
        |_| see().orders > 0,
    )?;
    see().profiles = vec!["balanced", "power-saver"];
    choose("saver")?;
    studio.wait_for("Saver works without Maximum", |_| runs("power-saver"))?;
    choose("maximum")?;
    studio.wait_for("Maximum is Balanced where there is no Maximum", |_| {
        runs("balanced")
    })?;
    assert!(follow(&["power-saver"]) && runs("power-saver"));
    println!("ok: the end of a session can bring back what it found");

    write_settings("sleep = 45\nbattery-sleep = 45")?;
    studio.wait_for("the settings decide when the computer sleeps", |state| {
        state.sleep_limit() == Some(Duration::from_secs(45 * 60))
    })?;
    let often = Some(Duration::from_millis(250));
    let long = Duration::from_millis(1100);
    see().blocked = "handle-power-key:sleep".into();
    studio.state.sleep_when_idle(often);
    studio.pause(long)?;
    assert!(see().asked > 0 && see().slept == 0);
    println!("ok: an application can keep the computer awake");
    see().blocked = "handle-power-key".into();
    let (sound, calls) = (folder.join("tools/wpctl"), folder.join("calls"));
    let quiet = std::fs::read_to_string(&sound)?;
    let rewrite = |script: &str| -> std::io::Result<()> {
        let fresh = folder.join("wpctl");
        std::fs::write(&fresh, script)?;
        std::fs::set_permissions(&fresh, Permissions::from_mode(0o755))?;
        std::fs::rename(&fresh, &sound)
    };
    rewrite(&quiet.replace("Volume: 0.40", "output_FL > Speaker [active]"))?;
    studio.pause(Duration::from_millis(300))?;
    (see().slept, see().asked) = (0, 0);
    std::fs::write(&calls, "")?;
    studio.pause(long)?;
    assert!(std::fs::read_to_string(&calls)?.contains("wpctl status"));
    assert!(see().asked == 0 && see().slept == 0);
    println!("ok: playing sound keeps the computer awake");
    let window = studio.state.space.elements().next().unwrap().clone();
    let surface = window.toplevel().unwrap().wl_surface().clone();
    studio.state.inhibit(surface.clone());
    rewrite(&quiet)?;
    studio.pause(Duration::from_millis(300))?;
    (see().slept, see().asked) = (0, 0);
    studio.pause(long)?;
    assert!(see().asked == 0 && see().slept == 0);
    println!("ok: a playing video keeps the computer awake");
    studio.state.uninhibit(surface);
    studio.wait_for("a computer nobody uses goes to sleep", |_| see().slept > 0)?;
    studio.state.sleep_when_idle(None);

    studio.state.fall_asleep();
    studio.wait_for("the screens go dark", |state| state.night.is_dark())?;
    studio.state.wake_up();
    studio.wait_for("waking the computer lights them", |state| {
        !state.night.is_on() && !state.night.moving()
    })
}

fn check_radios(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let world = radios::Pretended::start()?;
    let output = studio.output.clone();
    let folder = std::env::var("XDG_CONFIG_HOME")?;
    let mut horizon = Command::new("euphony-ui")
        .env("PATH", name_radios(Path::new(&folder))?)
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.wait_for("the bar appears", move |state| {
        state.work_area(&output).unwrap().size.h < SIZE.1
    })?;
    studio
        .state
        .move_pointer((960.0, 16.0).into(), InputTime::now());
    studio.pause(Duration::from_millis(1300))?;
    studio.save(&format!("{picture}.panel.ppm"))?;
    studio.click((936.0, 275.0).into())?;
    studio.wait_for("the arrow in the notch opens Symmetry", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(1500))?;
    studio.save(&format!("{picture}.wifi.ppm"))?;
    let called = |studio: &mut Studio, wanted: &str| -> Result<(), Box<dyn Error>> {
        let begun = Instant::now();
        while !world.calls().iter().any(|call| call == wanted) {
            studio.step()?;
            let calls = world.calls();
            assert!(begun.elapsed() < PATIENCE, "{wanted} is not in {calls:?}");
        }
        Ok(())
    };
    let row = |index: i32| Point::from((1000.0, f64::from(493 + 54 * index)));
    let write = |studio: &mut Studio, words: &str| {
        for letter in words.chars() {
            studio.tap(&[if letter == 's' { S } else { L }]);
        }
    };
    called(studio, "scan")?;
    studio.click(row(2))?;
    write(studio, "sllssllss");
    studio.pause(Duration::from_millis(600))?;
    studio.save(&format!("{picture}.secret.ppm"))?;
    studio.tap(&[ENTER]);
    called(studio, "add 2 wpa-psk false")?;
    studio.pause(Duration::from_millis(250))?;
    studio.save(&format!("{picture}.joining.ppm"))?;
    called(studio, "delete 2")?;
    println!("ok: a wrong password is forgotten");
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.refused.ppm"))?;
    write(studio, radios::PASSWORD);
    studio.tap(&[ENTER]);
    called(studio, "add 2 wpa-psk true")?;
    studio.pause(Duration::from_millis(1800))?;
    studio.save(&format!("{picture}.joined.ppm"))?;
    println!("ok: the right one is asked for again and connects");
    studio.click(row(1))?;
    called(studio, "activate 0 0")?;
    println!("ok: a saved network needs only a click");
    studio.pause(Duration::from_millis(1500))?;
    studio.click((1300.0, 493.0).into())?;
    called(studio, "disconnect")?;
    println!("ok: it can be left");

    studio.click((640.0, 383.0).into())?;
    called(studio, "search")?;
    studio.pause(Duration::from_millis(1200))?;
    studio.save(&format!("{picture}.bluetooth.ppm"))?;
    studio.click(row(1))?;
    called(studio, "pair Old Phone")?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.code.ppm"))?;
    studio.click((1230.0, 493.0 + 54.0 + 46.0).into())?;
    called(studio, "refused Old Phone")?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.unpaired.ppm"))?;
    println!("ok: a code that is not confirmed pairs nothing");
    studio.click(row(1))?;
    studio.pause(Duration::from_millis(900))?;
    studio.click((1310.0, 493.0 + 54.0 + 46.0).into())?;
    called(studio, "confirmed Old Phone")?;
    called(studio, "trust Old Phone")?;
    called(studio, "connect Old Phone")?;
    println!("ok: a confirmed code pairs, trusts and connects");
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.paired.ppm"))?;
    studio.click((1300.0, 493.0 + 54.0).into())?;
    called(studio, "disconnect Quiet Buds")?;
    println!("ok: a device can be disconnected");
    studio.click((640.0, 319.0).into())?;
    called(studio, "rest")?;
    println!("ok: leaving the page ends the search");
    horizon.kill()?;
    horizon.wait()?;
    Ok(())
}

fn check_symmetry(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    meet_moon()?;
    let (here, other) = (studio.output.clone(), screen("eDP-1"));
    other.create_global::<Euphony>(&studio.state.display);
    studio.state.space.map_output(&other, (SIZE.0, 0));
    write_settings("screens = offscreen 0,0 eDP-1 1920,0")?;
    studio.wait_for("the laptop stands on the right", |state| {
        state.corner_of(&other) == Some((SIZE.0, 0))
    })?;
    studio.state.arrange_screens();
    let terminal = studio.state.space.elements().next().unwrap().clone();
    let mut horizon = Command::new("euphony-ui")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    let barred = |state: &Euphony| {
        [&here, &other].map(|output| state.work_area(output).unwrap().size.h < SIZE.1)
    };
    studio.wait_for("both screens get a bar", |state| barred(state) == [true; 2])?;
    studio.go_through(Gate::Symmetry, &format!("{picture}.gate.ppm"))?;
    studio.wait_for("a button in Horizon opens Symmetry", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(900))?;
    let window = studio.state.active_window().unwrap();
    let place = studio.rect(&window);
    assert_eq!((place.size.w, place.size.h), (860, 560));
    studio.save(&format!("{picture}.screens.ppm"))?;

    let at = |x: f64, y: f64| place.loc.to_f64() + Point::from((x, y));
    let page = |index: i32| at(100.0, 27.0 + 32.0 * f64::from(index));
    let names = [
        "wifi",
        "bluetooth",
        "power",
        "input",
        "shortcuts",
        "profile",
        "about",
    ];
    for (index, name) in names.into_iter().enumerate() {
        studio.click(page(index as i32 + 1))?;
        studio.save(&format!("{picture}.{name}-soon.ppm"))?;
        studio.pause(Duration::from_millis(900))?;
        studio.save(&format!("{picture}.{name}.ppm"))?;
    }
    for key in [TAB, ENTER] {
        studio.tap(&[key]);
        studio.pause(Duration::from_millis(1200))?;
    }
    studio.save(&format!("{picture}.updates.ppm"))?;

    studio.check_rest(&window)?;

    studio.click(page(6))?;
    studio.pause(Duration::from_millis(700))?;
    studio.click(at(674.0, 471.0))?;
    studio.wait_for("a click counts the hours to twelve", |state| {
        state.choices.twelve_hour
    })?;
    studio.click(at(780.0, 134.0))?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.twelve.ppm"))?;
    studio.check_rest(&window)?;

    studio.click(page(3))?;
    for key in [TAB, RIGHT, DOWN, DOWN, RIGHT] {
        studio.tap(&[key]);
    }
    studio.wait_for(
        "the keyboard sets the mode and the time until the screens turn off",
        |state| {
            state.choices.mode == modes::Mode::Maximum
                && state.night_limit() == Some(Duration::from_secs(1200))
        },
    )?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.focus.ppm"))?;

    studio.click(page(0))?;
    studio.pause(Duration::from_millis(700))?;
    studio
        .state
        .move_pointer(at(530.0, 480.0), InputTime::now());
    studio.scroll(600);
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.horizon.ppm"))?;
    for (what, kept) in [
        ("a switch takes Horizon off the laptop", [true, false]),
        ("and the same switch brings it back", [true; 2]),
    ] {
        studio.click(at(794.0, 452.0))?;
        studio.wait_for(what, |state| barred(state) == kept)?;
        studio.pause(Duration::from_millis(700))?;
    }
    studio.scroll(-600);
    studio.pause(Duration::from_millis(900))?;
    let corners = |state: &Euphony| [&here, &other].map(|output| state.corner_of(output));
    let laptop = at(628.0, 230.0);
    studio.state.move_pointer(laptop, InputTime::now());
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Pressed, InputTime::now());
    for step in 1..=20 {
        let share = f64::from(step) / 20.0;
        let place = laptop + Point::from((-205.0 * share, 112.0 * share));
        studio.state.move_pointer(place, InputTime::now());
        studio.step()?;
    }
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.drag.ppm"))?;
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    studio.wait_for("a dragged screen moves the real one", |state| {
        corners(state) == [Some((0, 0)), Some((0, 1080))]
    })?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.dropped.ppm"))?;
    assert!(horizon.try_wait()?.is_none());
    assert_eq!(barred(&studio.state), [true; 2]);
    println!("ok: Horizon stays on both screens while they move");

    studio.state.focus(Some(terminal));
    studio.state.launch("euphony-ui symmetry");
    studio.wait_for("opening it twice returns to the open window", |state| {
        state.active_window().as_ref() == Some(&window)
    })?;
    assert_eq!(studio.state.space.elements().count(), 2);
    studio.tap(&[ESCAPE]);
    studio.wait_for("Escape closes it", |state| {
        state.space.elements().count() == 1
    })?;
    horizon.kill()?;
    horizon.wait()?;
    studio.state.remove_output(&other);
    Ok(())
}

fn check_shortcuts(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let saved = || lists::read(SHORTCUTS_FILE).unwrap_or_default();
    let count = |state: &Euphony| state.space.elements().count();
    let terminal = studio.state.space.elements().next().unwrap().clone();
    studio.tap(&[LOGO, SLASH]);
    studio.wait_for("Super and / open the shortcuts", |state| count(state) == 2)?;
    studio.pause(Duration::from_millis(900))?;
    let window = studio.state.active_window().unwrap();
    let place = studio.rect(&window);
    let at = |x: f64, y: f64| place.loc.to_f64() + Point::from((x, y));
    studio.save(&format!("{picture}.page.ppm"))?;
    studio.check_rest(&window)?;
    for key in [C, L, O, S, E] {
        studio.tap(&[key]);
    }
    studio.pause(Duration::from_millis(60))?;
    studio.save(&format!("{picture}.finding.ppm"))?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.found.ppm"))?;
    let last = at(782.0, 184.0);
    let listening = |state: &Euphony| state.learner.is_some();
    studio.click(last)?;
    studio.wait_for("a click on the keys starts listening", listening)?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.listening.ppm"))?;
    studio.tap(&[LOUDER]);
    assert!(listening(&studio.state));
    studio.tap(&[LOGO, M]);
    studio.wait_for("the next keys are taken", |state| !listening(state))?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.taken.ppm"))?;
    assert_eq!(studio.rect(&window), place);
    assert!(saved().is_empty());
    println!("ok: taken keys ask first and do nothing else");
    for key in [RIGHT, ENTER] {
        studio.tap(&[key]);
    }
    let moved = ["close = Super+Q, Super+M", "maximize = none"];
    studio.wait_for("a yes moves the keys at once", |state| {
        saved() == moved && state.shortcuts.of(Action::Maximize).is_empty()
    })?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.moved.ppm"))?;

    studio.click(at(795.0, 41.0))?;
    studio.wait_for("Reset brings every key back", |state| {
        saved().is_empty() && state.shortcuts == Shortcuts::default()
    })?;

    let mark = lists::locate("euphony/started").ok_or("no config folder")?;
    let own = format!("own = Super+W command echo a > '{}'", mark.display());
    lists::write(SHORTCUTS_FILE, &[own, "nonsense".into()])?;
    studio.wait_for("an edited file is followed", |state| {
        state.shortcuts.own().len() == 1
    })?;
    studio.tap(&[LOGO, W]);
    studio.wait_for("an own command starts", |_| mark.exists())?;
    assert_eq!(count(&studio.state), 2);

    studio.click(last)?;
    studio.wait_for("it listens again", listening)?;
    studio.state.focus(Some(terminal));
    studio.wait_for("leaving the window ends it", |state| !listening(state))?;
    studio.tap(&[LOGO, SLASH]);
    studio.wait_for("the same keys return to the open page", |state| {
        state.active_window().as_ref() == Some(&window)
    })?;
    assert_eq!(count(&studio.state), 2);
    studio.click(last)?;
    studio.wait_for("it listens once more", listening)?;
    studio.tap(&[ESCAPE]);
    studio.wait_for("Escape stops listening", |state| !listening(state))?;
    assert_eq!(count(&studio.state), 2);
    for _ in 0..2 {
        studio.pause(Duration::from_millis(300))?;
        studio.tap(&[ESCAPE]);
    }
    studio.wait_for("Escape clears the search and then closes", |state| {
        count(state) == 1
    })?;
    studio.tap(&[LOGO, SLASH]);
    studio.wait_for("the page opens again", |state| count(state) == 2)?;
    studio.pause(Duration::from_millis(900))?;
    for _ in 0..20 {
        studio
            .state
            .move_pointer(at(500.0, 300.0), InputTime::now());
        studio.state.handle_input(InputEvent::<Mouse>::PointerAxis {
            event: Notch(AxisSource::Wheel, 1.0),
        });
    }
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.own.ppm"))?;
    studio.click(at(500.0, 244.0))?;
    for key in [N, O, T, E] {
        studio.tap(&[key]);
    }
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.adding.ppm"))?;
    studio.tap(&[ENTER]);
    studio.wait_for("a new own shortcut asks for its keys", |state| {
        listening(state) && saved().len() == 3
    })?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.added.ppm"))?;
    let window = studio.state.active_window().unwrap();
    let process = process_of(&studio.state, &window)?;
    signal("-KILL", process as u32)?;
    studio.wait_for("a crashed window leaves no one listening", |state| {
        count(state) == 1 && !listening(state)
    })?;
    studio.tap(&[LOGO, SLASH]);
    studio.wait_for("shortcuts work after it", |state| count(state) == 2)?;
    studio.pause(Duration::from_millis(900))?;
    studio.click(at(500.0, 184.0))?;
    studio.wait_for("it listens a last time", listening)?;
    studio.tap(&[CTRL, ALT, BACKSPACE]);
    assert!(listening(&studio.state));
    println!("ok: the emergency keys are never taken for a shortcut");
    Ok(())
}

fn check_canvas(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let terminal = studio.state.space.elements().next().unwrap().clone();
    let screen = studio.output.clone();
    let mut horizon = Command::new("euphony-ui")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.wait_for("Horizon opens", |state| {
        state.work_area(&screen).unwrap().size.h < SIZE.1
    })?;
    studio.go_through(Gate::Canvas, &format!("{picture}.gate.ppm"))?;
    studio.wait_for("a button in Horizon opens Canvas", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(900))?;
    let window = studio.state.active_window().unwrap();
    let place = studio.rect(&window);
    let at = |x: f64, y: f64| place.loc.to_f64() + Point::from((x, y));
    let page = |index: i32| at(100.0, 27.0 + 32.0 * f64::from(index));
    let undo = at(795.0, 41.0);
    studio.save(&format!("{picture}.themes.ppm"))?;
    studio.check_rest(&window)?;
    studio.state.focus(Some(terminal));
    studio.state.launch("euphony-ui canvas");
    studio.wait_for("opening it twice returns to the open window", |state| {
        state.active_window().as_ref() == Some(&window)
    })?;
    assert_eq!(studio.state.space.elements().count(), 2);

    let file = lists::locate(THEME_FILE).ok_or("no config folder")?;
    let saved = || Choices::read(&file).unwrap_or(DEFAULT);
    let before = studio.pixel((30, 1050))?;
    studio.click(at(524.0, 180.0))?;
    studio.wait_for("a click on a theme changes the desktop", |state| {
        state.themes.moving()
    })?;
    studio.pause(Duration::from_millis(1200))?;
    let nocturne = saved();
    assert_eq!(theme::code(nocturne.base), "#0a0e1a");
    assert_ne!(studio.pixel((30, 1050))?, before);
    assert_eq!(theme::theme(), nocturne.theme());
    studio.save(&format!("{picture}.nocturne.ppm"))?;

    studio.click(page(1))?;
    studio.pause(Duration::from_millis(700))?;
    let hold = |studio: &mut Studio, state| {
        studio
            .state
            .press_button(LEFT_BUTTON, state, InputTime::now());
    };
    studio
        .state
        .move_pointer(at(400.0, 268.0), InputTime::now());
    hold(studio, ButtonState::Pressed);
    let mut written = vec![nocturne.accent];
    let mut worn = vec![theme::theme().accent];
    let begun = Instant::now();
    for step in 0..90 {
        let place = at(400.0 + f64::from(step) * 4.0, 268.0);
        studio.state.move_pointer(place, InputTime::now());
        studio.pause(Duration::from_millis(8))?;
        let (accent, shown) = (saved().accent, theme::theme().accent);
        if written.last() != Some(&accent) {
            written.push(accent);
        }
        if worn.last() != Some(&shown) {
            worn.push(shown);
        }
    }
    let most = begun.elapsed().as_millis() / 60 + 2;
    studio.save(&format!("{picture}.hue.ppm"))?;
    hold(studio, ButtonState::Released);
    assert!(written.len() > 4 && written.len() as u128 <= most);
    assert!(
        worn.len() > written.len(),
        "{} {}",
        worn.len(),
        written.len()
    );
    println!(
        "ok: a dragged color is written {} times and shown in {} steps",
        written.len() - 1,
        worn.len() - 1
    );
    studio.pause(Duration::from_millis(900))?;
    let dragged = saved();
    assert_eq!(theme::theme(), dragged.theme());

    for key in [ZERO, ZERO, EIGHT, EIGHT, F, F] {
        studio.tap(&[key]);
        studio.pause(Duration::from_millis(60))?;
    }
    studio.wait_for("a typed code becomes the accent", |_| {
        theme::code(saved().accent) == "#0088ff"
    })?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.typed.ppm"))?;
    for (name, expected) in [
        ("Undo brings the dragged color back", dragged),
        ("Undo goes one drag back at once", nocturne),
        ("Undo goes back to the first theme", DEFAULT),
    ] {
        studio.click(undo)?;
        studio.wait_for(name, |_| saved() == expected)?;
        studio.pause(Duration::from_millis(500))?;
    }

    studio.click(page(0))?;
    studio.pause(Duration::from_millis(500))?;
    let look = lists::locate(LOOKS_FOLDER)
        .ok_or("no config folder")?
        .join("Look 1");
    studio.tap(&[SHIFT, TAB]);
    studio.pause(Duration::from_millis(500))?;
    studio.tap(&[ENTER]);
    studio.wait_for("a look is kept", |_| Choices::read(&look) == Some(DEFAULT))?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.kept.ppm"))?;
    studio.tap(&[ENTER]);
    studio.wait_for("and removed again", |_| !look.exists())?;

    lists::write_to(
        &file,
        &["base = #808080", "text = #808080"].map(String::from),
    )?;
    studio.wait_for("a theme written by hand is followed", |state| {
        state.themes.moving()
    })?;
    studio.pause(Duration::from_millis(900))?;
    let [r, g, b, _] = theme::theme().text;
    assert!(theme::contrast([r, g, b], [128; 3]) >= 2.0);
    studio.click(page(1))?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.same.ppm"))?;
    println!("ok: text in the color of its background stays readable");
    studio.tap(&[SHIFT, TAB]);
    studio.tap(&[SHIFT, TAB]);
    studio.pause(Duration::from_millis(300))?;
    studio.tap(&[ENTER]);
    studio.wait_for("Fix makes it comfortable", |_| {
        theme::contrast(saved().text, saved().base) >= 4.5
    })?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.fixed.ppm"))?;

    studio.click(page(4))?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.material.ppm"))?;
    studio.click(page(3))?;
    studio.pause(Duration::from_millis(900))?;
    studio.click(at(814.0, 455.0))?;
    studio.wait_for("the corners follow their slider", |_| saved().corners == 24)?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.shape.ppm"))?;
    studio.check_rest(&window)?;
    assert!(horizon.try_wait()?.is_none());
    studio.tap(&[ESCAPE]);
    studio.wait_for("Escape closes it", |state| {
        state.space.elements().count() == 1
    })?;
    horizon.kill()?;
    horizon.wait()?;
    Ok(())
}

fn check_papers(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let file = wallpaper::place().ok_or("no config folder")?;
    let pictures = file.parent().unwrap().with_file_name("walls");
    std::fs::create_dir_all(&pictures)?;
    let (spot, dot) = (Point::from((700.0, 100.0)), (700, 100));
    let plain = studio.pixel(dot)?;
    let near = |is: [u8; 4], meant: [u8; 3]| is.iter().zip(meant).all(|(a, b)| a.abs_diff(b) < 4);
    for (name, color) in [("blue", BLUE), ("green", GREEN), ("red", RED)] {
        paint(&pictures.join(format!("{name}.png")), color)?;
    }
    let hang = |name: &str| {
        let size = (SIZE.0 as u32, SIZE.1 as u32);
        wallpaper::hang(&pictures.join(name), size, &file)
    };
    hang("blue.png")?;
    studio.wait_for("a new wallpaper begins to appear", |state| {
        state.wall.moving()
    })?;
    let (mut blues, mut longest) = (vec![studio.pixel(dot)?[2]], Duration::ZERO);
    let mut swapped = false;
    while studio.state.wall.moving() {
        let begun = Instant::now();
        studio.step()?;
        longest = longest.max(begun.elapsed());
        let seen = studio.pixel(dot)?;
        if blues.last() != Some(&seen[2]) {
            blues.push(seen[2]);
        }
        if !swapped && blues.len() > 4 {
            swapped = true;
            hang("green.png")?;
        }
        if near(seen, BLUE) {
            break;
        }
    }
    assert!(blues.is_sorted() && blues.len() > 8, "{blues:?}");
    println!("ok: it fades in, the longest step took {longest:?}");
    studio.shows("one that came during the fade follows", spot, GREEN)?;
    studio.pause(Duration::from_millis(900))?;
    assert!(!studio.state.animating());
    let shown = studio.state.wall.shows().cloned();
    assert_eq!(shown, Some(pictures.join("green.png")));
    std::fs::write(&file, "nothing of use")?;
    let plain_color = [plain[0], plain[1], plain[2]];
    studio.shows("a spoiled file gives the plain color", spot, plain_color)?;
    hang("red.png")?;
    studio.shows("and a good one works again", spot, RED)?;
    studio.pause(Duration::from_millis(900))?;
    wallpaper::take_down(&file)?;
    studio.shows(
        "without the file the plain color is back",
        spot,
        plain_color,
    )?;
    check_style(studio, picture)
}

fn check_places(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let file = wallpaper::place().ok_or("no config folder")?;
    let pictures = file.parent().unwrap().with_file_name("walls");
    std::fs::create_dir_all(&pictures)?;
    for (name, color) in [("green", GREEN), ("red", RED)] {
        paint(&pictures.join(format!("{name}.png")), color)?;
    }
    let size = (SIZE.0 as u32, SIZE.1 as u32);
    wallpaper::hang(&pictures.join("red.png"), size, &file)?;
    studio.shows("the desktop has a picture", (700.0, 100.0).into(), RED)?;
    studio.pause(Duration::from_millis(900))?;
    check_mantle(studio, &pictures)?;
    check_sway(studio, &pictures)
}

fn check_mantle(studio: &mut Studio, pictures: &Path) -> Result<(), Box<dyn Error>> {
    let own = lists::locate(LOCK_WALLPAPER_FILE).ok_or("no config folder")?;
    let (size, spot) = ((SIZE.0 as u32, SIZE.1 as u32), (400, 700));
    let near = |is: [u8; 4], meant: [u8; 3]| is.iter().zip(meant).all(|(a, b)| a.abs_diff(b) < 4);
    for (name, meant) in [(Some("green.png"), GREEN), (None, RED)] {
        match name {
            Some(name) => wallpaper::hang(&pictures.join(name), size, &own)?,
            None => wallpaper::take_down(&own)?,
        }
        studio.state.lock_screen();
        studio.wait_for("it locks", |state| state.lock.is_confirmed())?;
        studio.pause(Duration::from_millis(900))?;
        let seen = studio.pixel(spot)?;
        assert!(near(seen, meant), "{seen:?} is not {meant:?}");
        force_open(studio)?;
        studio.wait_for("it opens", |state| {
            !state.lock.is_on() && !state.lock.moving()
        })?;
        studio.pause(Duration::from_millis(300))?;
        assert!(studio.state.mantle.shows().is_none());
        assert!(near(studio.pixel((700, 100))?, RED));
    }
    println!("ok: the lock shows its own picture, or the one of the desktop");
    Ok(())
}

fn check_sway(studio: &mut Studio, pictures: &Path) -> Result<(), Box<dyn Error>> {
    let (width, height) = (SIZE.0 as usize, SIZE.1 as usize);
    let [first, second] = [BLUE, RED].map(|[r, g, b]| [b, g, r, 255]);
    let row = [vec![first; width / 2], vec![second; width / 2]].concat();
    let image = Image {
        pixels: row.repeat(height),
        width,
        height,
    };
    let picture = pictures.join("halves.png");
    pngs::write(File::create(&picture)?, &image, &[])?;
    let file = wallpaper::place().ok_or("no config folder")?;
    wallpaper::hang(&picture, (width as u32, height as u32), &file)?;
    let edge = |studio: &mut Studio| -> Result<i32, Box<dyn Error>> {
        for x in 940..980 {
            if studio.pixel((x, 1050))?[0] > studio.pixel((x, 1050))?[2] {
                return Ok(x);
            }
        }
        Err("the edge is not there".into())
    };
    let still = |studio: &mut Studio, x: f64| -> Result<i32, Box<dyn Error>> {
        studio
            .state
            .move_pointer((x, 60.0).into(), InputTime::now());
        studio.pause(Duration::from_millis(2500))?;
        assert!(!studio.state.animating(), "it never rests");
        edge(studio)
    };
    let usual = [still(studio, 5.0)?, still(studio, 1900.0)?];
    assert_eq!(usual[0], usual[1]);
    lists::write(STYLE_FILE, &["wallpaper-moves = yes".to_owned()])?;
    let left = still(studio, 5.0)?;
    studio
        .state
        .move_pointer((1900.0, 60.0).into(), InputTime::now());
    let mut places = vec![left];
    while studio.state.animating() || places.len() < 4 {
        studio.step()?;
        places.push(edge(studio)?);
    }
    let steps = places.windows(2).map(|pair| pair[0] - pair[1]);
    assert!(
        steps.clone().all(|step| (0..=2).contains(&step)),
        "{places:?}"
    );
    let right = places.last().unwrap();
    assert!((17..=21).contains(&(left - right)), "{left} {right}");
    println!("ok: the wallpaper follows the pointer without a jump, when it is asked to");

    studio.tap(&[LOGO, M]);
    studio.pause(Duration::from_millis(1500))?;
    for x in [200.0, 1700.0, 900.0] {
        studio
            .state
            .move_pointer((x, 500.0).into(), InputTime::now());
        studio.run(3)?;
        assert!(!studio.state.animating(), "it moves behind a full window");
    }
    println!("ok: it rests behind a window that covers it");
    Ok(())
}

fn check_style(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let screen = studio.output.clone();
    let mut horizon = Command::new("euphony-ui")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.wait_for("Horizon opens", |state| {
        state.work_area(&screen).unwrap().size.h < SIZE.1
    })?;
    studio.state.launch("euphony-ui canvas");
    let before = studio.state.space.elements().count();
    studio.wait_for("Canvas opens", |state| {
        state.space.elements().count() > before
    })?;
    studio.pause(Duration::from_millis(900))?;
    let window = studio.state.active_window().unwrap();
    let place = studio.rect(&window);
    let at = |x: f64, y: f64| place.loc.to_f64() + Point::from((x, y));
    for (index, name) in ["themes", "colors", "wallpaper", "shape", "font"]
        .iter()
        .enumerate()
    {
        studio.click(at(100.0, 27.0 + 32.0 * index as f64))?;
        studio.pause(Duration::from_millis(1800))?;
        studio.save(&format!("{picture}.{name}.ppm"))?;
    }
    studio.click(at(100.0, 91.0))?;
    studio.pause(Duration::from_millis(700))?;
    studio.click(at(781.0, 285.0))?;
    let config = PathBuf::from(std::env::var("XDG_CONFIG_HOME")?);
    studio.wait_for("Choose opens Index", |state| {
        let mut windows = state.space.elements();
        windows.any(|window| state.app_id_of(window) == "euphony-picker")
    })?;
    studio.pause(Duration::from_millis(1500))?;
    studio.save(&format!("{picture}.picker.ppm"))?;
    for letter in [W, A, ENTER] {
        studio.tap(&[letter]);
        studio.pause(Duration::from_millis(300))?;
    }
    studio.pause(Duration::from_millis(900))?;
    for letter in [R, E, D] {
        studio.tap(&[letter]);
    }
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.picked.ppm"))?;
    studio.tap(&[ENTER]);
    studio.shows(
        "the picture chosen in Index becomes the wallpaper",
        (100.0, 900.0).into(),
        RED,
    )?;
    studio.click(at(674.0, 156.0))?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.lock-place.ppm"))?;
    let lock = wallpaper::lock_place().and_then(|file| wallpaper::source_of(&file));
    assert!(lock.is_some_and(|picture| picture.ends_with("red.png")));
    println!("ok: the lock follows the desktop until it is given a picture");
    studio.click(at(390.0, 156.0))?;
    studio.pause(Duration::from_millis(600))?;
    let list = config.join("euphony/wallpapers");
    let kept = std::fs::read_to_string(&list)?;
    assert!(kept.starts_with(config.join("walls/red.png").to_str().unwrap()));
    println!("ok: and it stays in Canvas");
    studio.pause(Duration::from_millis(1500))?;
    studio.click(at(340.0, 372.0))?;
    studio.pause(Duration::from_millis(1500))?;
    studio
        .state
        .move_pointer(at(500.0, 372.0), InputTime::now());
    studio.pause(Duration::from_millis(600))?;
    studio.save(&format!("{picture}.hung.ppm"))?;
    studio.check_rest(&window)?;

    let width = SIZE.0 as f32;
    let still = |studio: &mut Studio| studio.pause(Duration::from_millis(1200));
    for (side, lean) in [("left", -1.0), ("right", 1.0)] {
        lists::write(STYLE_FILE, &[format!("notch = {side}")])?;
        still(studio)?;
        studio.save(&format!("{picture}.{side}.ppm"))?;
        let spot = (f64::from(seat(lean, width, COLLAPSED.width)), 16.0);
        studio.state.move_pointer(spot.into(), InputTime::now());
        still(studio)?;
        studio.save(&format!("{picture}.{side}-open.ppm"))?;
        let [x, y, across, down] = Gate::Canvas
            .frame(seat(lean, width, EXPANDED.width))
            .map(f64::from);
        studio.state.focus(None);
        studio.click((x + across / 2.0, y + down / 2.0).into())?;
        let what = format!("its buttons work on the {side}");
        studio.wait_for(&what, |state| {
            state.active_window().as_ref() == Some(&window)
        })?;
        studio
            .state
            .move_pointer((960.0, 1000.0).into(), InputTime::now());
        still(studio)?;
    }
    studio.state.minimize(&window);
    studio.pause(Duration::from_millis(250))?;
    studio.save(&format!("{picture}.flight.ppm"))?;
    still(studio)?;
    studio.save(&format!("{picture}.star.ppm"))?;
    horizon.kill()?;
    horizon.wait()?;
    Ok(())
}

fn paint(path: &Path, [r, g, b]: [u8; 3]) -> Result<(), Box<dyn Error>> {
    let (width, height) = (600, 400);
    let image = Image {
        pixels: vec![[b, g, r, 255]; width * height],
        width,
        height,
    };
    Ok(pngs::write(File::create(path)?, &image, &[])?)
}

fn furnish(home: &Path) -> Result<(), Box<dyn Error>> {
    for folder in [".tools", "Documents/Letters", "Pictures"] {
        std::fs::create_dir_all(home.join(folder))?;
    }
    for name in [
        "notes.txt",
        "page 2.md",
        "page 10.md",
        ".secret",
        "song.flac",
    ] {
        std::fs::write(home.join(name), "one line\n".repeat(30))?;
    }
    for (name, color) in [("blue", BLUE), ("green", GREEN), ("red", RED)] {
        paint(&home.join(format!("Pictures/{name}.png")), color)?;
    }
    let gio = home.join(".tools/gio");
    let calls = home.join(".tools/calls");
    let script = format!("#!/bin/sh\necho \"$*\" >> \"{}\"\n", calls.display());
    std::fs::write(&gio, script)?;
    Ok(std::fs::set_permissions(
        gio,
        Permissions::from_mode(0o755),
    )?)
}

fn inventory(folder: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let facts = path.symlink_metadata()?;
        let own = [".config", ".cache", ".tools"];
        if own.iter().any(|name| path.ends_with(name)) {
            continue;
        }
        let (inode, mode, changed) = (facts.ino(), facts.mode(), facts.modified()?);
        if facts.is_dir() {
            found.push(format!("{} {inode} {mode}", path.display()));
            found.extend(inventory(&path)?);
        } else {
            let bytes = std::fs::read(&path)?;
            found.push(format!(
                "{} {inode} {mode} {changed:?} {bytes:?}",
                path.display()
            ));
        }
    }
    found.sort();
    Ok(found)
}

fn open_index(state: &Euphony, home: &Path, folder: Option<&Path>) -> std::io::Result<Child> {
    let mut search = home.join(".tools").into_os_string();
    search.push(":");
    search.push(std::env::var_os("PATH").unwrap_or_default());
    Command::new("euphony-ui")
        .arg("index")
        .args(folder)
        .env("WAYLAND_DISPLAY", &state.socket)
        .env("PATH", search)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .spawn()
}

fn tile(slot: i32) -> Point<f64, Logical> {
    let (column, row) = (f64::from(slot % 4), f64::from(slot / 4));
    Point::from((294.0 + 141.5 * column, 134.0 + 130.0 * row))
}

fn check_delay(studio: &mut Studio, folder: &Path) -> Result<(), Box<dyn Error>> {
    let shell = folder.join("echo");
    let paint = |[r, g, b]: [u8; 3]| format!("printf '\\033[48;2;{r};{g};{b}m\\033[2J\\033[H'");
    let script = format!(
        "#!/bin/sh\n{}\nwhile read -r x; do\n{}\nread -r x\n{}\ndone\n",
        paint(RED),
        paint(GREEN),
        paint(RED)
    );
    std::fs::write(&shell, script)?;
    std::fs::set_permissions(&shell, Permissions::from_mode(0o755))?;
    let command = format!("SHELL='{}' euphony-core", shell.display());
    studio.state.launch(&command);
    let open = |state: &Euphony| {
        let mut windows = state.space.elements();
        windows.any(|window| state.app_id_of(window) == "euphony-core")
    };
    studio.wait_for("Core opens to be timed", open)?;
    studio.pause(Duration::from_millis(500))?;
    let window = studio.state.active_window().ok_or("Core is not active")?;
    let place = studio.rect(&window).loc + Point::from((400, 300));
    let spot = (place.x, place.y);
    let mut delays = Vec::new();
    for press in 0..DELAY_PRESSES {
        let before = studio.settled_soon(spot)?;
        let begun = Instant::now();
        studio.tap(&[ENTER]);
        while studio.pixel(spot)? == before {
            assert!(begun.elapsed() < PATIENCE, "press {press} changes nothing");
            studio.step()?;
        }
        delays.push(begun.elapsed());
    }
    delays.sort_unstable();
    let (middle, worst) = (delays[delays.len() / 2], delays[delays.len() - 1]);
    assert!(middle < DELAY_LIMIT, "{delays:?}");
    println!("ok: a key is on the screen after {middle:?}, {worst:?} at worst");
    studio.tap(&[CTRL, D]);
    studio.wait_for("and it closes again", |state| !open(state))
}

fn check_core(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let folder = lists::locate("core").ok_or("no config folder")?;
    std::fs::create_dir_all(&folder)?;
    let shell = folder.join("shell");
    let paint = |[r, g, b]: [u8; 3]| format!("printf '\\033[48;2;{r};{g};{b}m\\033[2J\\033[H'");
    let script = format!(
        "#!/bin/sh\n{}\necho 'one two three'\nread -r x\n{}\nread -r x\n[ \"$x\" = two ] && {}\nread -r x\n",
        paint(RED),
        paint(GREEN),
        paint(BLUE)
    );
    std::fs::write(&shell, script)?;
    std::fs::set_permissions(&shell, Permissions::from_mode(0o755))?;
    let named = |state: &Euphony, name: &str| {
        let windows = state.space.elements();
        windows
            .filter(|window| state.app_id_of(window) == name)
            .count()
    };
    let shell = shell.display();
    studio
        .state
        .launch(&format!("SHELL='{shell}' euphony-core"));
    studio.wait_for("Core opens", |state| named(state, "euphony-core") == 1)?;
    let window = studio.state.active_window().unwrap();
    studio.pause(Duration::from_millis(500))?;
    let place = studio.rect(&window);
    let at = |x: f64, y: f64| place.loc.to_f64() + Point::from((x, y));
    let middle = at(400.0, 300.0);
    studio.shows("its shell paints the whole screen", middle, RED)?;
    studio.save(&format!("{picture}.open.ppm"))?;
    studio.check_rest(&window)?;
    let word = at(10.0 + 8.0 * 5.5, 10.0 + 8.5);
    studio.click(word)?;
    studio.click(word)?;
    studio.pause(Duration::from_millis(100))?;
    studio.tap(&[CTRL, SHIFT, C]);
    studio.pause(Duration::from_millis(200))?;
    studio.save(&format!("{picture}.chosen.ppm"))?;
    studio.tap(&[ENTER]);
    studio.shows("a key reaches the shell", middle, GREEN)?;
    studio.tap(&[CTRL, SHIFT, V]);
    studio.pause(Duration::from_millis(200))?;
    studio.tap(&[ENTER]);
    studio.shows("a copied word is pasted", middle, BLUE)?;
    studio.tap(&[ENTER]);
    studio.wait_for("Core closes with its shell", |state| {
        named(state, "euphony-core") == 0
    })?;
    check_delay(studio, &folder)?;

    studio.tap(&[LOGO, T]);
    studio.wait_for("Super+T opens Core", |state| {
        named(state, "euphony-core") == 1
    })?;
    studio.pause(Duration::from_millis(400))?;
    for key in [L, S, SPACE, ENTER, C, A, T, ENTER] {
        studio.tap(&[key]);
    }
    studio.pause(Duration::from_millis(400))?;
    studio.save(&format!("{picture}.shell.ppm"))?;
    studio.tap(&[LOGO, Q]);
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.asks.ppm"))?;
    assert_eq!(named(&studio.state, "euphony-core"), 1);
    println!("ok: it asks before a running program is stopped");
    studio.tap(&[RIGHT]);
    studio.tap(&[ENTER]);
    studio.wait_for("and closes when told to", |state| {
        named(state, "euphony-core") == 0
    })?;

    check_core_settings(studio, picture)?;

    let before = named(&studio.state, "foot");
    studio.tap(&[LOGO, SHIFT, T]);
    studio.wait_for("Super+Shift+T opens foot", |state| {
        named(state, "foot") == before + 1
    })?;
    studio
        .state
        .launch(&format!("export SHELL='{shell}'; rm '{shell}'; {TERMINAL}"));
    studio.wait_for("Core opens without a usable $SHELL", |state| {
        named(state, "euphony-core") == 1
    })?;
    let broken = folder.join("euphony-core");
    std::fs::write(&broken, "#!/bin/sh\nkill -ABRT $$\n")?;
    std::fs::set_permissions(&broken, Permissions::from_mode(0o755))?;
    let folder = folder.display();
    studio
        .state
        .launch(&format!("PATH='{folder}':$PATH; {TERMINAL}"));
    studio.wait_for("foot takes over when Core fails", |state| {
        named(state, "foot") == before + 2
    })
}

fn check_core_settings(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let open = |state: &Euphony| {
        let mut windows = state.space.elements();
        windows.any(|window| state.app_id_of(window) == "euphony-core")
    };
    let kept = |line: &str| {
        let lines = lists::read("euphony/core").unwrap_or_default();
        lines.iter().any(|kept| kept == line)
    };
    studio.tap(&[LOGO, T]);
    studio.wait_for("Core opens once more", |state| open(state))?;
    studio.pause(Duration::from_millis(500))?;
    studio.tap(&[CTRL, COMMA]);
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.settings.ppm"))?;
    let window = studio.state.active_window().ok_or("Core is not active")?;
    let place = studio.rect(&window);
    let larger = Point::from((place.size.w - 43, 156));
    studio.click((place.loc + larger).to_f64())?;
    studio.wait_for("Ctrl+comma opens its settings, and they are kept", |_| {
        kept("font-size = 14")
    })?;
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.larger.ppm"))?;
    studio.tap(&[ESCAPE]);
    studio.pause(Duration::from_millis(500))?;
    let window = studio.state.active_window().unwrap();
    studio.check_rest(&window)?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("it closes without a question", |state| !open(state))?;
    lists::write("euphony/core", &["window = 700x480".into()])?;
    studio.tap(&[LOGO, T]);
    studio.wait_for("Core opens at its own size", |state| open(state))?;
    studio.pause(Duration::from_millis(500))?;
    let window = studio.state.active_window().unwrap();
    let size = studio.rect(&window).size;
    assert_eq!((size.w, size.h), (700, 480));
    studio.tap(&[LOGO, Q]);
    studio.wait_for("and closes again", |state| !open(state))?;
    std::fs::remove_file(lists::locate("euphony/core").ok_or("no config folder")?)?;
    Ok(())
}

fn check_index(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let home = lists::locate("home").ok_or("no config folder")?;
    furnish(&home)?;
    let before = inventory(&home)?;
    let mut index = open_index(&studio.state, &home, None)?;
    studio.wait_for("Index opens", |state| state.space.elements().count() == 2)?;
    studio.pause(Duration::from_millis(1200))?;
    let window = studio.state.active_window().unwrap();
    let place = studio.rect(&window);
    assert_eq!((place.size.w, place.size.h), (1080, 660));
    let at = |x: f64, y: f64| place.loc.to_f64() + Point::from((x, y));
    let tile = |slot: i32| at(0.0, 0.0) + tile(slot);
    let seen = |slot: i32| tile(slot) - Point::from((16.0, 10.0));
    let middle = at(643.0, 308.0);
    studio.save(&format!("{picture}.home.ppm"))?;
    studio.check_rest(&window)?;

    for _ in 0..2 {
        studio.click(tile(1))?;
    }
    studio.shows("a double click opens a folder of pictures", seen(0), BLUE)?;
    studio.shows("each picture shows itself", seen(2), RED)?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.pictures.ppm"))?;

    studio.click(tile(0))?;
    studio.tap(&[SPACE]);
    studio.pause(Duration::from_millis(60))?;
    studio.save(&format!("{picture}.peek-soon.ppm"))?;
    studio.shows("Space shows it large", middle, BLUE)?;
    studio.tap(&[RIGHT]);
    studio.shows("an arrow shows the next one", middle, GREEN)?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.peek.ppm"))?;
    studio.tap(&[ESCAPE]);
    studio.shows("Escape puts it back", seen(1), GREEN)?;
    studio.pause(Duration::from_millis(500))?;

    for key in [R, E, D] {
        studio.tap(&[key]);
    }
    studio.shows("typing keeps what fits", seen(0), RED)?;
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.typed.ppm"))?;
    studio.tap(&[ESCAPE]);
    studio.shows("Escape brings the rest back", seen(0), BLUE)?;

    let looks = home.join(".config/euphony/index");
    let kept = |line: &str| {
        let lines = lists::read_from(&looks).unwrap_or_default();
        lines.iter().any(|kept| kept == line)
    };
    studio.tap(&[CTRL, TWO]);
    studio.wait_for("the list is remembered", |_| kept("view = list"))?;
    studio.shows("each row has a small picture", at(247.0, 103.0), BLUE)?;
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.list.ppm"))?;
    studio.check_rest(&window)?;
    studio.tap(&[CTRL, ONE]);
    studio.shows("and the tiles come back", seen(1), GREEN)?;
    let preview = at(940.0, 176.0);
    studio.click(tile(0))?;
    studio.shows("the chosen picture is told about beside", preview, BLUE)?;
    studio.tap(&[RIGHT]);
    studio.shows("and so is the next one", preview, GREEN)?;
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.details.ppm"))?;
    studio.check_rest(&window)?;
    studio.tap(&[CTRL, I]);
    studio.wait_for("Ctrl+I puts the details away", |_| kept("details = no"))?;
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.plain.ppm"))?;
    studio.check_rest(&window)?;
    studio.tap(&[CTRL, I]);
    studio.shows("and brings them back", preview, GREEN)?;

    paint(&home.join("Pictures/apple.png"), YELLOW)?;
    studio.shows("a new file appears by itself", seen(0), YELLOW)?;
    studio.shows("and the others make room", seen(3), RED)?;
    std::fs::remove_file(home.join("Pictures/apple.png"))?;
    studio.shows("a removed one leaves", seen(0), BLUE)?;
    studio.pause(Duration::from_millis(500))?;

    studio.tap(&[BACKSPACE]);
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.above.ppm"))?;
    studio.tap(&[ENTER]);
    studio.shows("Backspace goes up and Enter returns", seen(2), RED)?;
    studio.pause(Duration::from_millis(500))?;
    studio.tap(&[ALT, LEFT]);
    studio.pause(Duration::from_millis(900))?;
    studio.tap(&[RIGHT]);
    studio.tap(&[ENTER]);
    let calls = home.join(".tools/calls");
    let opened = format!("open {}\n", home.join("notes.txt").display());
    studio.wait_for("Enter opens a file with its application", |_| {
        std::fs::read_to_string(&calls).is_ok_and(|calls| calls == opened)
    })?;

    let terminal = studio.state.space.elements().next().unwrap().clone();
    assert!(terminal != window);
    studio.state.focus(Some(terminal));
    let mut again = open_index(&studio.state, &home, None)?;
    studio.wait_for("opening it twice returns to the open window", |state| {
        state.active_window().as_ref() == Some(&window)
    })?;
    assert!(again.wait()?.success());
    assert_eq!(studio.state.space.elements().count(), 2);
    studio.tap(&[CTRL, N]);
    studio.wait_for("Ctrl+N opens a second window", |state| {
        state.space.elements().count() == 3
    })?;
    studio.pause(Duration::from_millis(900))?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("which closes on its own", |state| {
        state.space.elements().count() == 2
    })?;
    assert!(index.try_wait()?.is_none());

    assert_eq!(inventory(&home)?, before);
    println!("ok: nothing in the folders was changed");
    studio.state.focus(Some(window));
    studio.tap(&[LOGO, Q]);
    studio.wait_for("Index closes", |state| state.space.elements().count() == 1)?;
    assert!(index.wait()?.success());
    Ok(())
}

fn check_changes(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let home = &lists::locate("home").ok_or("no config folder")?;
    furnish(home)?;
    let mut index = open_index(&studio.state, home, None)?;
    studio.wait_for("Index opens to change files", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(1200))?;
    let window = studio.state.active_window().unwrap();
    let place = studio.rect(&window);
    let tile = |slot: i32| place.loc.to_f64() + tile(slot);
    let has = |name: &str| home.join(name).exists();
    let rest = Duration::from_millis(600);

    studio.tap(&[CTRL, SHIFT, N]);
    studio.wait_for("Ctrl+Shift+N makes a folder", |_| has("New Folder"))?;
    studio.pause(rest)?;
    studio.save(&format!("{picture}.naming.ppm"))?;
    for key in [R, E, D] {
        studio.tap(&[key]);
    }
    studio.tap(&[ENTER]);
    studio.wait_for("which takes the name that is typed", |_| {
        has("red") && !has("New Folder")
    })?;
    studio.pause(rest)?;
    studio.save(&format!("{picture}.named.ppm"))?;

    studio.tap(&[CTRL, SHIFT, F]);
    studio.wait_for("Ctrl+Shift+F makes a file", |_| has("New File.txt"))?;
    studio.pause(rest)?;
    studio.save(&format!("{picture}.writing.ppm"))?;
    studio.tap(&[ESCAPE]);
    studio.tap(&[CTRL, Z]);
    studio.wait_for("and Ctrl+Z takes it back", |_| !has("New File.txt"))?;
    studio.pause(rest)?;

    studio.click(tile(4))?;
    studio.press(tile(4), RIGHT_BUTTON)?;
    studio.pause(rest)?;
    studio.save(&format!("{picture}.menu.ppm"))?;
    studio.tap(&[ESCAPE]);
    studio.pause(rest)?;
    let songs = std::fs::read(home.join("song.flac"))?;
    studio.tap(&[ESCAPE]);
    for key in [S, O, N, G] {
        studio.tap(&[key]);
    }
    studio.pause(rest)?;
    studio.tap(&[CTRL, C]);
    studio.pause(rest)?;
    studio.tap(&[ESCAPE]);
    let mut other = open_index(&studio.state, home, Some(&home.join("red")))?;
    studio.wait_for("a second window opens", |state| {
        state.space.elements().count() == 3
    })?;
    studio.pause(Duration::from_millis(900))?;
    studio.tap(&[CTRL, V]);
    studio.wait_for("a file copied in one window lands in another", |_| {
        std::fs::read(home.join("red/song.flac")).is_ok_and(|copy| copy == songs)
    })?;
    studio.pause(rest)?;
    studio.tap(&[CTRL, V]);
    studio.pause(rest)?;
    studio.save(&format!("{picture}.clash.ppm"))?;
    studio.tap(&[ENTER]);
    studio.wait_for("a taken name is asked about and both are kept", |_| {
        has("red/song (2).flac")
    })?;
    studio.pause(rest)?;
    studio.tap(&[CTRL, Z]);
    studio.wait_for("Ctrl+Z takes the copy back", |_| !has("red/song (2).flac"))?;
    studio.pause(rest)?;

    let big = home.join("red/big");
    std::fs::File::create(&big)?.set_len(BIG_FILE)?;
    studio.pause(rest)?;
    studio.tap(&[B]);
    studio.pause(rest)?;
    studio.tap(&[CTRL, C]);
    studio.pause(rest)?;
    studio.tap(&[CTRL, V]);
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(500) {
        studio.step()?;
    }
    studio.save(&format!("{picture}.progress.ppm"))?;
    let copying = !has("red/big (2)");
    studio.tap(&[LOGO, Q]);
    studio.wait_for("a window closes while it copies", |state| {
        state.space.elements().count() == 2
    })?;
    if copying {
        println!(
            "ok: the copy was still going: {}",
            other.try_wait()?.is_none()
        );
    }
    assert!(other.wait()?.success());
    assert_eq!(home.join("red/big (2)").metadata()?.len(), BIG_FILE);
    println!("ok: the copy is whole after the window is gone");
    for name in ["red/big", "red/big (2)"] {
        std::fs::remove_file(home.join(name))?;
    }

    studio.state.focus(Some(window.clone()));
    studio.pause(rest)?;
    for key in [S, O, N, G] {
        studio.tap(&[key]);
    }
    studio.pause(rest)?;
    studio.tap(&[DELETE]);
    let kept = home.join(".local/share/Trash/files/song.flac");
    studio.wait_for("Delete moves a file to Trash", |_| {
        !has("song.flac") && kept.exists()
    })?;
    studio.pause(rest)?;
    studio.save(&format!("{picture}.trashed.ppm"))?;
    studio.tap(&[CTRL, Z]);
    studio.wait_for("and Ctrl+Z brings it back", |_| {
        has("song.flac") && !kept.exists()
    })?;
    studio.pause(rest)?;
    studio.tap(&[DELETE]);
    studio.wait_for("a file is deleted once more", |_| kept.exists())?;
    let trash = home.join(".local/share/Trash/files");
    let mut bin = open_index(&studio.state, home, Some(&trash))?;
    studio.wait_for("a window opens on Trash", |state| {
        state.space.elements().count() == 3
    })?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.bin.ppm"))?;
    let area = studio.rect(&studio.state.active_window().unwrap());
    let button = Point::from((f64::from(area.size.w) - 380.0, 26.0));
    studio.click(area.loc.to_f64() + button)?;
    studio.pause(rest)?;
    studio.save(&format!("{picture}.asked.ppm"))?;
    println!("ok: Empty Trash asks first: {}", kept.exists());
    assert!(kept.exists());
    studio.tap(&[RIGHT]);
    studio.tap(&[ENTER]);
    studio.wait_for("and deletes everything after a yes", |_| !kept.exists())?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.emptied.ppm"))?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("the window on Trash closes", |state| {
        state.space.elements().count() == 2
    })?;
    assert!(bin.wait()?.success());
    studio.state.focus(Some(window));
    studio.pause(rest)?;
    studio.check_rest(&studio.state.active_window().unwrap())?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("Index closes after the changes", |state| {
        state.space.elements().count() == 1
    })?;
    assert!(index.wait()?.success());
    Ok(())
}

fn check_carry(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let home = &lists::locate("home").ok_or("no config folder")?;
    furnish(home)?;
    let has = |name: &str| home.join(name).exists();
    let rest = Duration::from_millis(500);
    let mut index = open_index(&studio.state, home, None)?;
    studio.wait_for("Index opens to drag files", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(1200))?;
    let window = studio.state.active_window().unwrap();
    let corner = Point::from((40, 80));
    studio
        .state
        .space
        .map_element(window.clone(), corner, false);
    studio.pause(rest)?;
    let near = |slot: i32| corner.to_f64() + tile(slot);
    let before = inventory(home)?;

    studio.lift(near(2))?;
    studio.carry(near(2), near(0))?;
    studio.pause(rest)?;
    assert!(studio.state.carries.holding());
    let carried = |studio: &Studio| {
        let mut all = studio.state.carries.iter();
        all.next().map(|carry| (carry.place(), carry.alpha()))
    };
    let (place, alpha) = carried(studio).ok_or("nothing is drawn under the pointer")?;
    assert_eq!(alpha, 1.0);
    let aside = place - near(0);
    assert!(aside.x.abs() < 20.0 && aside.y.abs() < 20.0, "{aside:?}");
    println!("ok: the file hangs under the pointer");
    studio.save(&format!("{picture}.over.ppm"))?;
    studio.let_go();
    studio.wait_for("a file dropped on a folder goes into it", |_| {
        has("Documents/notes.txt") && !has("notes.txt")
    })?;
    studio.wait_for("and its picture fades away", |state| {
        !state.carries.moving()
    })?;
    studio.pause(rest)?;
    studio.tap(&[CTRL, Z]);
    studio.wait_for("Ctrl+Z brings it back", |_| {
        has("notes.txt") && !has("Documents/notes.txt")
    })?;
    studio.pause(rest)?;

    let bare = corner.to_f64() + Point::from((640.0, 520.0));
    for escape in [false, true] {
        studio.lift(near(2))?;
        studio.carry(near(2), if escape { near(0) } else { bare })?;
        studio.pause(rest)?;
        let (from, _) = carried(studio).unwrap();
        if escape {
            studio.tap(&[ESCAPE]);
        } else {
            studio.let_go();
        }
        let mut last = from;
        let mut largest = 0.0_f64;
        let mut steps = 0;
        while let Some((at, alpha)) = carried(studio) {
            let gone = at - last;
            largest = largest.max(gone.x.hypot(gone.y));
            assert!((0.0..=1.0).contains(&alpha));
            (last, steps) = (at, steps + 1);
            studio.pause_paced(Duration::from_millis(6))?;
            assert!(steps < 600, "it never returns");
        }
        let way = (near(2) - last) + aside;
        println!("returned in {steps} frames, at most {largest:.0} pixels each, {way:?} short");
        assert!(steps > 10 && way.x.abs() < 3.0 && way.y.abs() < 3.0);
        if escape {
            studio.let_go();
        }
        studio.pause(rest)?;
        assert_eq!(inventory(home)?, before);
    }
    println!("ok: a refused file and Escape both return it without a change");

    studio.lift(near(2))?;
    studio.carry(near(2), near(0))?;
    studio.pause(rest)?;
    studio.key(CTRL, KeyState::Pressed);
    studio.pause(rest)?;
    studio.save(&format!("{picture}.copy.ppm"))?;
    studio.let_go();
    studio.key(CTRL, KeyState::Released);
    studio.wait_for("Ctrl copies, even when the pointer stands still", |_| {
        has("Documents/notes.txt")
    })?;
    studio.pause(rest)?;
    assert!(has("notes.txt"));

    let mut other = open_index(&studio.state, home, Some(&home.join("Documents")))?;
    studio.wait_for("a second window opens beside it", |state| {
        state.space.elements().count() == 3
    })?;
    studio.pause(Duration::from_millis(1200))?;
    let second = studio.state.active_window().unwrap();
    let across = Point::from((corner.x + 760, corner.y + 420));
    studio.state.space.map_element(second.clone(), across, true);
    let far = across.to_f64() + Point::from((640.0, 560.0));
    studio.click(near(3))?;
    studio.key(CTRL, KeyState::Pressed);
    studio.click(near(1))?;
    studio.key(CTRL, KeyState::Released);
    studio.pause(rest)?;
    studio.lift(near(3))?;
    studio.carry(near(3), far)?;
    studio.pause(rest)?;
    studio.save(&format!("{picture}.across.ppm"))?;
    studio.let_go();
    studio.wait_for("several things go to the other window together", |_| {
        has("Documents/page 2.md") && has("Documents/Pictures/red.png")
    })?;
    studio.pause(rest)?;
    assert!(!has("page 2.md") && !has("Pictures"));
    let kept = std::fs::read(home.join("Documents/notes.txt"))?;
    std::fs::write(home.join("notes.txt"), "another")?;
    studio.pause(rest)?;
    studio.lift(near(1))?;
    studio.carry(near(1), far)?;
    studio.pause(rest)?;
    studio.let_go();
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.taken.ppm"))?;
    assert!(has("notes.txt") && std::fs::read(home.join("Documents/notes.txt"))? == kept);
    println!("ok: a taken name is asked about before anything moves");
    studio.state.focus(Some(second.clone()));
    studio.tap(&[ESCAPE]);
    studio.pause(rest)?;
    assert!(has("notes.txt"));
    studio.check_rest(&window)?;
    studio.check_rest(&second)?;

    studio.lift(near(1))?;
    studio.carry(near(1), far)?;
    studio.pause(rest)?;
    index.kill()?;
    index.wait()?;
    studio.wait_for("a program may end while its file is carried", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(rest)?;
    studio.let_go();
    studio.wait_for("and nothing stays under the pointer", |state| {
        !state.carries.moving() && !state.carries.holding()
    })?;
    assert!(has("notes.txt") && other.try_wait()?.is_none());
    studio.state.focus(Some(second));
    studio.tap(&[LOGO, Q]);
    studio.wait_for("the other window closes", |state| {
        state.space.elements().count() == 1
    })?;
    assert!(other.wait()?.success());
    Ok(())
}

fn check_picks(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let home = lists::locate("home").ok_or("no config folder")?;
    furnish(&home)?;
    std::fs::create_dir(home.join("red"))?;
    let mut index = open_index(&studio.state, &home, None)?;
    studio.wait_for("Index opens for several files", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(1200))?;
    check_many(studio, picture, &home)?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("and closes again", |state| {
        state.space.elements().count() == 1
    })?;
    assert!(index.wait()?.success());
    check_guide(studio, picture, &home)
}

fn check_many(studio: &mut Studio, picture: &str, home: &Path) -> Result<(), Box<dyn Error>> {
    let window = studio.state.active_window().unwrap();
    let corner = studio.rect(&window).loc.to_f64();
    let tile = |slot: i32| corner + tile(slot);
    let here = |names: &[&str]| names.iter().all(|name| home.join(name).exists());
    let gone = |names: &[&str]| !names.iter().any(|name| home.join(name).exists());
    let rest = Duration::from_millis(600);

    studio.click(tile(3))?;
    let windows: Vec<Window> = studio.state.space.elements().cloned().collect();
    let terminal = windows.into_iter().find(|other| *other != window).unwrap();
    let aside = (SIZE.0 - 700, SIZE.1 - 400);
    studio
        .state
        .space
        .map_element(terminal.clone(), aside, false);
    studio.state.focus(Some(terminal));
    studio.pause(rest)?;
    studio.key(CTRL, KeyState::Pressed);
    studio.click(tile(5))?;
    studio.key(CTRL, KeyState::Released);
    studio.pause(rest)?;
    studio.save(&format!("{picture}.chosen.ppm"))?;
    studio.tap(&[DELETE]);
    let pair = ["notes.txt", "page 10.md"];
    studio.wait_for("Ctrl chooses one more, even from another window", |_| {
        gone(&pair) && here(&["page 2.md", "song.flac"])
    })?;
    studio.pause(rest)?;
    studio.tap(&[CTRL, Z]);
    studio.wait_for("and Ctrl+Z brings both back", |_| here(&pair))?;
    studio.pause(rest)?;

    studio.click(tile(3))?;
    studio.key(SHIFT, KeyState::Pressed);
    studio.click(tile(5))?;
    studio.key(SHIFT, KeyState::Released);
    studio.tap(&[CTRL, C]);
    studio.pause(rest)?;
    for _ in 0..2 {
        studio.click(tile(2))?;
    }
    studio.pause(Duration::from_millis(900))?;
    studio.tap(&[CTRL, V]);
    let copies = ["red/notes.txt", "red/page 2.md", "red/page 10.md"];
    studio.wait_for("Shift chooses everything between", |_| here(&copies))?;
    studio.pause(rest)?;
    studio.save(&format!("{picture}.pasted.ppm"))?;
    studio.tap(&[CTRL, Z]);
    studio.wait_for("one Ctrl+Z takes every copy back", |_| gone(&copies))?;
    studio.pause(rest)?;
    studio.tap(&[BACKSPACE]);
    studio.pause(Duration::from_millis(900))?;

    let (from, to) = (tile(7), tile(2) - Point::from((0.0, 10.0)));
    studio.state.move_pointer(from, InputTime::now());
    studio.run(3)?;
    let time = InputTime::now();
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Pressed, time);
    for step in 1..=20 {
        let share = f64::from(step) / 20.0;
        let by = Point::from(((to.x - from.x) * share, (to.y - from.y) * share));
        studio.state.move_pointer(from + by, InputTime::now());
        studio.run(2)?;
    }
    studio.pause(rest)?;
    studio.save(&format!("{picture}.band.ppm"))?;
    let time = InputTime::now();
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Released, time);
    studio.pause(rest)?;
    studio.tap(&[DELETE]);
    let touched = ["red", "notes.txt", "song.flac"];
    studio.wait_for("a drag over free space chooses what it touches", |_| {
        gone(&touched) && here(&["Pictures", "page 2.md", "page 10.md"])
    })?;
    studio.pause(rest)?;
    studio.tap(&[CTRL, Z]);
    studio.wait_for("and those come back too", |_| here(&touched))?;
    studio.pause(rest)
}

fn check_guide(studio: &mut Studio, picture: &str, home: &Path) -> Result<(), Box<dyn Error>> {
    let output = studio.output.clone();
    let mut components = Command::new("euphony-ui")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .spawn()?;
    studio.wait_for("the bar appears for other applications", move |state| {
        state.work_area(&output).unwrap().size.h < SIZE.1
    })?;
    let service = "org.freedesktop.FileManager1";
    let song = format!("['file://{}']", home.join("song.flac").display());
    let waited = Command::new("gdbus")
        .args(["wait", "--session", "--timeout", "5", service])
        .status()?;
    let asked = Command::new("gdbus")
        .args(["call", "--session", "--dest", service, "--object-path"])
        .args(["/org/freedesktop/FileManager1", "--method"])
        .arg(format!("{service}.ShowItems"))
        .args([&song, ""])
        .status()?;
    assert!(waited.success() && asked.success());
    studio.wait_for("another application shows a file in Index", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(1200))?;
    studio.save(&format!("{picture}.shown.ppm"))?;
    studio.tap(&[LOGO, Q]);
    studio.wait_for("and Index closes", |state| {
        state.space.elements().count() == 1
    })?;
    components.kill()?;
    components.wait()?;
    Ok(())
}

fn films() -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let folder = lists::locate("Recordings").ok_or("no config folder")?;
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut films: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    films.sort();
    Ok(films)
}

fn ask_about(film: &Path, what: &str) -> Result<String, Box<dyn Error>> {
    let answer = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v", "-count_packets"])
        .args(["-show_entries", what, "-of", "default=nw=1:nk=1"])
        .arg(film)
        .output()?;
    Ok(String::from_utf8(answer.stdout)?.trim().replace('\n', " "))
}

fn last_picture(film: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    let shown = Command::new("ffmpeg")
        .args(["-v", "error", "-sseof", "-1.5", "-i"])
        .arg(film)
        .args(["-update", "1", "-f", "rawvideo", "-pix_fmt", "rgb24"])
        .args(["-vf", "scale=in_color_matrix=bt709:out_range=pc"])
        .arg("pipe:1")
        .output()?;
    let size = ask_about(film, "stream=width,height")?;
    let sides: Vec<usize> = size.split(' ').flat_map(str::parse).collect();
    let length = sides.iter().product::<usize>() * 3;
    let start = shown.stdout.len().checked_sub(length);
    Ok(shown.stdout[start.ok_or("the film shows nothing")?..].to_vec())
}

struct Jukebox {
    playing: bool,
    song: usize,
    art: String,
    place: i64,
    site: &'static str,
}

const STARTED: i64 = 61_000_000;
const SONG_ID: &str = "/org/mpris/MediaPlayer2/song";

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Jukebox {
    #[zbus(signal)]
    async fn seeked(teller: &SignalEmitter<'_>, place: i64) -> zbus::Result<()>;

    async fn set_position(
        &mut self,
        id: zbus::ObjectPath<'_>,
        place: i64,
        #[zbus(signal_emitter)] teller: SignalEmitter<'_>,
    ) {
        assert_eq!(id.as_str(), SONG_ID);
        self.place = place;
        Self::seeked(&teller, place).await.unwrap();
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }

    async fn play_pause(&mut self, #[zbus(signal_emitter)] teller: SignalEmitter<'_>) {
        self.playing = !self.playing;
        self.playback_status_changed(&teller).await.unwrap();
    }

    async fn next(&mut self, #[zbus(signal_emitter)] teller: SignalEmitter<'_>) {
        self.song += 1;
        self.metadata_changed(&teller).await.unwrap();
    }

    #[zbus(property)]
    fn playback_status(&self) -> &'static str {
        if self.playing { "Playing" } else { "Paused" }
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn position(&self) -> i64 {
        self.place
    }

    #[zbus(property)]
    fn metadata(&self) -> Details {
        let owned = |value: zbus::Variant<'_>| zbus::OwnedVariant::try_from(value).unwrap();
        let title = ["Moonlight Sonata in C sharp minor", "Clair de Lune"][self.song % 2];
        HashMap::from([
            ("xesam:title".into(), owned(title.into())),
            ("xesam:artist".into(), owned(vec!["Orchestra"].into())),
            ("xesam:url".into(), owned(self.site.into())),
            (
                "mpris:trackid".into(),
                owned(zbus::ObjectPath::try_from(SONG_ID).unwrap().into()),
            ),
            ("mpris:artUrl".into(), owned(self.art.as_str().into())),
            ("mpris:length".into(), owned(240_000_000_i64.into())),
        ])
    }
}

fn check_formats(studio: &mut Studio, home: &Path) -> Result<(), Box<dyn Error>> {
    let folder = home.join("Formats");
    std::fs::create_dir_all(&folder)?;
    let color = RED.map(|part| format!("{part:02x}")).concat();
    let drawing = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"200\">\
         <rect width=\"200\" height=\"200\" fill=\"#{color}\"/></svg>"
    );
    studio
        .state
        .move_pointer((40.0, 900.0).into(), InputTime::now());
    for ending in ["svg", "ico", "gif", "tif", "webp", "bmp"] {
        let file = folder.join(format!("red.{ending}"));
        if ending == "svg" {
            std::fs::write(&file, &drawing)?;
        } else {
            let made = Command::new("ffmpeg")
                .args(["-loglevel", "error", "-nostdin", "-f", "lavfi", "-i"])
                .arg(format!("color=0x{color}:size=200x200:duration=0.04"))
                .args(["-vf", "split[a][b];[a]palettegen[c];[b][c]paletteuse"])
                .args(["-frames:v", "1"])
                .arg(&file)
                .status()?;
            assert!(made.success(), "no {ending} could be made");
        }
        let mut shown = Command::new("euphony-ui")
            .args([OsStr::new("poetics"), file.as_os_str()])
            .env("WAYLAND_DISPLAY", &studio.state.socket)
            .spawn()?;
        studio.wait_for("a picture opens", |state| {
            state.space.elements().count() == 2
        })?;
        let window = studio.state.active_window().ok_or("no window")?;
        let place = studio.rect(&window);
        let middle = place.loc.to_f64() + Point::from((490.0, 340.0));
        studio.shows(&format!("Poetics shows {ending}"), middle, RED)?;
        shown.kill()?;
        shown.wait()?;
        studio.wait_for("it is gone", |state| state.space.elements().count() == 1)?;
        std::fs::remove_file(&file)?;
    }
    std::fs::remove_dir(&folder)?;
    Ok(())
}

fn check_readers(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let home = lists::locate("home").ok_or("no config folder")?;
    furnish(&home)?;
    let before = inventory(&home)?;
    let open = |studio: &Studio, file: &str| {
        Command::new("euphony-ui")
            .args([OsStr::new("poetics"), home.join(file).as_os_str()])
            .env("WAYLAND_DISPLAY", &studio.state.socket)
            .spawn()
    };
    let alone = |state: &Euphony| state.space.elements().count() == 1;
    let mut photo = open(studio, "Pictures/blue.png")?;
    studio.wait_for("a picture opens", |state| {
        state.space.elements().count() == 2
    })?;
    let window = studio.state.active_window().unwrap();
    let place = studio.rect(&window);
    assert_eq!((place.size.w, place.size.h), (980, 680));
    let at = |x: f64, y: f64| place.loc.to_f64() + Point::from((x, y));
    let (middle, aside) = (at(490.0, 340.0), at(110.0, 340.0));
    studio.shows("the picture shows itself", middle, BLUE)?;
    studio.tap(&[RIGHT]);
    studio.shows("an arrow turns to the next picture", middle, GREEN)?;
    studio.state.move_pointer(middle, InputTime::now());
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.photo.ppm"))?;
    let mut ground = |x: f64, y: f64| studio.pixel(at(x, y).to_i32_round::<i32>().into());
    let clean = ground(60.0, 60.0)?;
    for (x, y) in [
        (796.0, 200.0),
        (184.0, 200.0),
        (796.0, 500.0),
        (490.0, 136.0),
    ] {
        assert_eq!(ground(x, y)?, clean);
    }
    println!("ok: the picture before leaves no trace");
    studio.check_rest(&window)?;
    for _ in 0..2 {
        studio.click(middle)?;
    }
    studio.shows("a double click brings it closer", aside, GREEN)?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.closer.ppm"))?;
    studio.check_rest(&window)?;
    studio.tap(&[ESCAPE]);
    studio.pause(Duration::from_millis(900))?;
    studio.tap(&[ESCAPE]);
    studio.wait_for("Escape closes the picture", alone)?;
    assert!(photo.wait()?.success());
    check_formats(studio, &home)?;

    let mut text = open(studio, "page 10.md")?;
    studio.wait_for("a text opens", |state| state.space.elements().count() == 2)?;
    let window = studio.state.active_window().unwrap();
    let place = studio.rect(&window);
    assert_eq!((place.size.w, place.size.h), (860, 700));
    let letters = place.loc + Point::from((36, 26));
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.text.ppm"))?;
    studio.check_rest(&window)?;
    let plain = studio.pixel((letters.x, letters.y))?;
    studio.tap(&[CTRL, A]);
    studio.pause(Duration::from_millis(300))?;
    assert_ne!(studio.pixel((letters.x, letters.y))?, plain);
    println!("ok: Ctrl+A chooses the words");
    studio.save(&format!("{picture}.chosen.ppm"))?;
    studio.tap(&[ESCAPE]);
    studio.pause(Duration::from_millis(300))?;
    studio.tap(&[ESCAPE]);
    studio.wait_for("Escape closes the text", alone)?;
    assert!(text.wait()?.success());
    assert_eq!(inventory(&home)?, before);
    println!("ok: reading changes nothing");
    check_writing(studio, &home, picture)?;
    check_retouching(studio, &home, picture)
}

fn poetics(studio: &mut Studio, file: &Path) -> Result<(Child, Window), Box<dyn Error>> {
    let opened = Command::new("euphony-ui")
        .args([OsStr::new("poetics"), file.as_os_str()])
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.wait_for("Poetics opens", |state| state.space.elements().count() == 2)?;
    let window = studio.state.active_window().ok_or("no window")?;
    studio.pause(Duration::from_millis(900))?;
    Ok((opened, window))
}

fn check_writing(studio: &mut Studio, home: &Path, picture: &str) -> Result<(), Box<dyn Error>> {
    let alone = |state: &Euphony| state.space.elements().count() == 1;
    let file = home.join("draft.txt");
    std::fs::write(&file, "one two\nthree\n")?;
    let (mut app, window) = poetics(studio, &file)?;
    studio.tap(&[RIGHT]);
    studio.tap(&[O]);
    studio.tap(&[SHIFT, N]);
    studio.tap(&[ENTER]);
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.typed.ppm"))?;
    assert_eq!(std::fs::read_to_string(&file)?, "one two\nthree\n");
    studio.check_rest(&window)?;
    studio.tap(&[CTRL, S]);
    let kept = file.clone();
    studio.wait_for("typed words are saved with Ctrl+S", move |_| {
        std::fs::read_to_string(&kept).is_ok_and(|text| text == "ooN\nne two\nthree\n")
    })?;
    studio.pause(Duration::from_millis(500))?;
    studio.tap(&[CTRL, Z]);
    studio.tap(&[CTRL, F]);
    for key in [T, 35, R] {
        studio.tap(&[key]);
    }
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.found.ppm"))?;
    studio.tap(&[ESCAPE]);
    studio.pause(Duration::from_millis(400))?;
    studio.tap(&[ESCAPE]);
    studio.tap(&[ESCAPE]);
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.asked.ppm"))?;
    assert_eq!(studio.state.space.elements().count(), 2);
    println!("ok: changes that are not saved are asked about");
    studio.tap(&[ENTER]);
    studio.wait_for("saving closes the text", alone)?;
    assert!(app.wait()?.success());
    assert_eq!(std::fs::read_to_string(&file)?, "ooNne two\nthree\n");
    std::fs::remove_file(file)?;
    Ok(())
}

fn check_retouching(studio: &mut Studio, home: &Path, picture: &str) -> Result<(), Box<dyn Error>> {
    const YELLOW: [u8; 3] = [230, 210, 60];
    let alone = |state: &Euphony| state.space.elements().count() == 1;
    let folder = home.join("Retouch");
    std::fs::create_dir_all(&folder)?;
    let mut content = b"P6\n400 200\n255\n".to_vec();
    for at in 0..400 * 200 {
        let (x, y) = (at % 400 / 200, at / 400 / 100);
        content.extend([RED, GREEN, BLUE, YELLOW][y * 2 + x]);
    }
    std::fs::write(home.join("raw.ppm"), content)?;
    let made = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-nostdin", "-i"])
        .args([home.join("raw.ppm"), folder.join("four.png")])
        .status()?;
    assert!(made.success());
    let original = std::fs::read(folder.join("four.png"))?;
    let (mut app, window) = poetics(studio, &folder.join("four.png"))?;
    let place = studio.rect(&window);
    let at = |x: f64, y: f64| place.loc.to_f64() + Point::from((x, y));
    studio.shows(
        "four colours lie as they were painted",
        at(350.0, 290.0),
        RED,
    )?;
    studio.click(at(541.0, 640.0))?;
    studio.shows("a button turns the picture", at(430.0, 180.0), BLUE)?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.turned.ppm"))?;
    studio.check_rest(&window)?;
    studio.click(at(609.0, 640.0))?;
    studio.pause(Duration::from_millis(900))?;
    studio
        .state
        .move_pointer(at(590.0, 309.0), InputTime::now());
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Pressed, InputTime::now());
    for step in 1..=20 {
        let x = 590.0 - 5.0 * f64::from(step);
        studio.state.move_pointer(at(x, 309.0), InputTime::now());
        studio.step()?;
    }
    studio.pause(Duration::from_millis(300))?;
    studio.save(&format!("{picture}.cutting.ppm"))?;
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    studio.click(at(532.0, 640.0))?;
    studio.shows("the chosen part is what stays", at(530.0, 180.0), BLUE)?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.cut.ppm"))?;
    studio.check_rest(&window)?;
    studio.click(at(541.0, 586.0))?;
    let copy = folder.join("four edited.png");
    let kept = copy.clone();
    studio.wait_for("a copy is saved beside it", move |_| kept.exists())?;
    studio.pause(Duration::from_millis(1200))?;
    studio.save(&format!("{picture}.kept.ppm"))?;
    studio.shows("the copy is shown", at(530.0, 480.0), YELLOW)?;
    assert_eq!(std::fs::read(folder.join("four.png"))?, original);
    println!("ok: the picture itself stays as it was");
    studio.tap(&[ESCAPE]);
    studio.wait_for("Escape closes the copy", alone)?;
    assert!(app.wait()?.success());
    std::fs::remove_dir_all(folder)?;
    std::fs::remove_file(home.join("raw.ppm"))?;
    Ok(())
}

fn check_live(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let folder = std::env::var("XDG_CONFIG_HOME")?;
    let kept = PathBuf::from(std::env::var("XDG_RUNTIME_DIR")?).join("euphony-timer");
    let output = studio.output.clone();
    let open = |studio: &Studio| {
        Command::new("euphony-ui")
            .env("WAYLAND_DISPLAY", &studio.state.socket)
            .spawn()
    };
    let mut components = open(studio)?;
    studio.wait_for("the bar appears for the music", move |state| {
        state.work_area(&output).unwrap().size.h < SIZE.1
    })?;
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    studio.pause(Duration::from_millis(900))?;
    let rest = share_of(components.id());
    let checked = check_music(studio, picture, &folder, components.id())
        .and_then(|jukebox| check_errands(studio, picture, &jukebox).map(|()| jukebox))
        .and_then(|jukebox| check_timer(studio, picture, &kept).map(|()| jukebox))
        .and_then(|jukebox| check_silence(studio, picture, jukebox));
    println!(
        "ok: the components use {rest} at rest and {} after",
        share_of(components.id())
    );
    components.kill()?;
    components.wait()?;
    checked?;

    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    std::fs::write(&kept, format!("until {} 60\n", now.as_millis() + 3000))?;
    let mut components = open(studio)?;
    let checked = check_the_end(studio, picture, &folder, &kept);
    components.kill()?;
    components.wait()?;
    checked
}

fn share_of(program: u32) -> String {
    let rollup = std::fs::read_to_string(format!("/proc/{program}/smaps_rollup"));
    let rollup = rollup.unwrap_or_default();
    let share = rollup.lines().find_map(|line| line.strip_prefix("Pss:"));
    share.unwrap_or("nothing").trim().to_owned()
}

const IDLE: (f64, f64) = (600.0, 700.0);
const MUSIC_ART: (i32, i32) = (864, 16);
const TILE_ART: (i32, i32) = (960 - 192 + 48, 30);
const POD: (i32, i32) = (960 + 74 + 78 + 26, 16);

fn is_art(seen: [u8; 4]) -> bool {
    seen[0] > 180 && seen[1] < 120 && seen[2] < 90
}

fn work_of(program: &str) -> Result<u64, Box<dyn Error>> {
    let stat = std::fs::read_to_string(format!("/proc/{program}/stat"))?;
    let fields: Vec<&str> = stat.rsplit(')').next().unwrap_or("").split(' ').collect();
    Ok(fields[12].parse::<u64>()? + fields[13].parse::<u64>()?)
}

fn work_during(studio: &mut Studio, program: u32) -> Result<(f64, f64), Box<dyn Error>> {
    let program = program.to_string();
    let before = (work_of(&program)?, work_of("self")?);
    studio.pause_paced(Duration::from_secs(2))?;
    let notch = (work_of(&program)? - before.0) as f64 / 2.0;
    let manager = (work_of("self")? - before.1) as f64 / 2.0;
    Ok((notch, manager))
}

fn check_music(
    studio: &mut Studio,
    picture: &str,
    folder: &str,
    program: u32,
) -> Result<zbus::Connection, Box<dyn Error>> {
    let art = format!("{folder}/cover art.ppm");
    let mut pixels = b"P6\n64 64\n255\n".to_vec();
    pixels.extend([220, 70, 40].repeat(64 * 64));
    std::fs::write(&art, pixels)?;
    let jukebox = Jukebox {
        playing: true,
        song: 0,
        art: format!("file://{}", art.replace(' ', "%20")),
        place: STARTED,
        site: "https://www.youtube.com/watch",
    };
    assert!(!is_art(studio.pixel(MUSIC_ART)?));
    let (notch, manager) = work_during(studio, program)?;
    println!("ok: without music the notch uses {notch}% of a core, all drawing {manager}%");
    let connection = zbus::block_on(
        zbus::connection::Builder::session()
            .serve_at("/org/mpris/MediaPlayer2", jukebox)
            .name("org.mpris.MediaPlayer2.test")
            .build(),
    )?;
    studio.pause(Duration::from_millis(1500))?;
    studio.save(&format!("{picture}.music.ppm"))?;
    assert!(is_art(studio.pixel(MUSIC_ART)?), "no music in the notch");
    println!("ok: music that starts shows up in the notch by itself");
    let (notch, manager) = work_during(studio, program)?;
    println!("ok: while it plays the notch uses {notch}% of a core, all drawing {manager}%");

    let wing = (f64::from(MUSIC_ART.0), 16.0);
    studio.state.move_pointer(wing.into(), InputTime::now());
    studio.pause(Duration::from_millis(1100))?;
    studio.save(&format!("{picture}.music-tile.ppm"))?;
    assert!(is_art(studio.pixel(TILE_ART)?), "the music tile is closed");
    println!("ok: pointing at it opens its buttons");

    let jukebox = zbus::block_on(
        connection
            .object_server()
            .interface::<_, Jukebox>("/org/mpris/MediaPlayer2"),
    )?;
    let state = || {
        let jukebox = zbus::block_on(jukebox.get());
        (jukebox.playing, jukebox.song)
    };
    let button = |touch: Touch| {
        let [x, y, across, down] = touch.frame(960.0).map(f64::from);
        Point::from((x + across / 2.0, y + down / 2.0))
    };
    studio.click(button(Touch::Previous))?;
    studio.click(button(Touch::Next))?;
    studio.pause(Duration::from_millis(100))?;
    studio.save(&format!("{picture}.music-turn.ppm"))?;
    studio.pause(Duration::from_millis(600))?;
    assert_eq!(state(), (true, 1));
    studio.click(button(Touch::Toggle))?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.music-paused.ppm"))?;
    assert_eq!(state(), (false, 1));
    studio.click(button(Touch::Toggle))?;
    studio.pause(Duration::from_millis(700))?;
    assert_eq!(state(), (true, 1));
    println!("ok: the buttons reach the music player");

    let [x, y, across, down] = Touch::Line.frame(960.0).map(f64::from);
    let at = |share: f64| Point::from((x + 4.0 + (across - 8.0) * share, y + down / 2.0));
    let lit = |studio: &mut Studio, share: f64| -> Result<bool, Box<dyn Error>> {
        let at = at(share);
        Ok(studio.pixel((at.x as i32, at.y as i32))?[0] > 150)
    };
    let place = || zbus::block_on(jukebox.get()).place;
    studio.state.move_pointer(at(0.1), InputTime::now());
    studio.pause(Duration::from_millis(500))?;
    assert!(lit(studio, 0.1)? && !lit(studio, 0.5)?);
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Pressed, InputTime::now());
    for step in 1..=12 {
        let share = 0.1 + 0.65 * f64::from(step) / 12.0;
        studio.state.move_pointer(at(share), InputTime::now());
        studio.step()?;
    }
    studio.pause(Duration::from_millis(500))?;
    studio.save(&format!("{picture}.music-held.ppm"))?;
    assert!(lit(studio, 0.7)? && !lit(studio, 0.8)?);
    assert_eq!(place(), STARTED, "it jumped before it was let go");
    studio
        .state
        .press_button(LEFT_BUTTON, ButtonState::Released, InputTime::now());
    for _ in 0..40 {
        studio.step()?;
        assert!(lit(studio, 0.7)?, "the line went back");
    }
    assert!((place() - 180_000_000).abs() < 1_500_000, "{}", place());
    println!("ok: the line of a song can be dragged and the player follows");
    zbus::block_on(jukebox.get_mut()).place = STARTED;

    let other = format!("{folder}/other art.ppm");
    let mut pixels = b"P6\n64 64\n255\n".to_vec();
    pixels.extend([40, 90, 200].repeat(64 * 64));
    std::fs::write(&other, pixels)?;
    let film = Jukebox {
        playing: true,
        song: 1,
        art: format!("file://{}", other.replace(' ', "%20")),
        place: STARTED,
        site: "https://www.youtube.com/watch",
    };
    let second = zbus::block_on(
        zbus::connection::Builder::session()
            .serve_at("/org/mpris/MediaPlayer2", film)
            .serve_at("/org/mpris/MediaPlayer2", Named("Films"))
            .name("org.mpris.MediaPlayer2.films")
            .build(),
    )?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.music-two.ppm"))?;
    assert!(is_art(studio.pixel(TILE_ART)?), "a newcomer took the card");
    println!("ok: a second player joins without taking the card");
    studio.click(button(Touch::Player(1, 2)))?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.music-picked.ppm"))?;
    assert!(!is_art(studio.pixel(TILE_ART)?), "the pick is not followed");
    studio.click(button(Touch::Toggle))?;
    studio.pause(Duration::from_millis(700))?;
    assert_eq!(state(), (true, 1));
    assert!(!is_art(studio.pixel(TILE_ART)?), "the pick was forgotten");
    println!("ok: the picked player answers the buttons and stays, even paused");
    studio.click(button(Touch::Player(0, 2)))?;
    studio.pause(Duration::from_millis(900))?;
    assert!(is_art(studio.pixel(TILE_ART)?), "no way back");
    zbus::block_on(second.close())?;
    studio.pause(Duration::from_millis(900))?;
    assert!(is_art(studio.pixel(TILE_ART)?));
    println!("ok: the other can be picked back, and a player that ends leaves");
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    studio.pause(Duration::from_millis(1400))?;
    assert!(!is_art(studio.pixel(TILE_ART)?));
    assert!(is_art(studio.pixel(MUSIC_ART)?));
    println!("ok: leaving closes them again");
    Ok(connection)
}

struct Named(&'static str);

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Named {
    #[zbus(property)]
    fn identity(&self) -> &'static str {
        self.0
    }
}

struct Headphones;

#[zbus::interface(name = "org.bluez.Device1")]
impl Headphones {
    #[zbus(property)]
    fn alias(&self) -> &'static str {
        "Quiet headphones"
    }

    #[zbus(property)]
    fn connected(&self) -> bool {
        true
    }
}

fn check_errands(
    studio: &mut Studio,
    picture: &str,
    music: &zbus::Connection,
) -> Result<(), Box<dyn Error>> {
    let place = PathBuf::from(std::env::var("XDG_RUNTIME_DIR")?);
    let socket = place.join(format!("euphony-{}", studio.state.socket.display()));
    let ask = |request: &str| UnixStream::connect(&socket)?.write_all(request.as_bytes());
    for percent in [10, 42] {
        ask(&format!("copying {percent} Holiday pictures.zip\n"))?;
        studio.pause(Duration::from_millis(900))?;
    }
    studio.save(&format!("{picture}.copy.ppm"))?;
    let pod = (960 + 74 + 62 + 26, 16);
    assert!(is_art(studio.pixel(pod)?), "the copy is not shown");
    let wing = Point::from((960.0 - 74.0 - 40.0, 16.0));
    studio.state.move_pointer(wing, InputTime::now());
    studio.pause(Duration::from_millis(1100))?;
    studio.save(&format!("{picture}.copy-tile.ppm"))?;
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    ask("copied\n")?;
    studio.pause(Duration::from_millis(1500))?;
    assert!(is_art(studio.pixel(MUSIC_ART)?), "the copy never ends");
    println!("ok: a long copy is followed until its end");

    let path = "/org/bluez/hci0/dev_00";
    zbus::block_on(music.object_server().at(path, Headphones))?;
    let headphones = zbus::block_on(music.object_server().interface::<_, Headphones>(path))?;
    zbus::block_on(async {
        let headphones_now = headphones.get().await;
        headphones_now
            .connected_changed(headphones.signal_emitter())
            .await
    })?;
    studio.pause(Duration::from_millis(1100))?;
    studio.save(&format!("{picture}.joined.ppm"))?;
    assert!(!is_art(studio.pixel(MUSIC_ART)?), "nothing was connected");
    studio.pause(Duration::from_millis(3600))?;
    assert!(is_art(studio.pixel(MUSIC_ART)?), "the message stays");
    println!("ok: a Bluetooth device that connects is told by its name");
    Ok(())
}

fn check_timer(studio: &mut Studio, picture: &str, kept: &Path) -> Result<(), Box<dyn Error>> {
    let button = |touch: Touch| {
        let [x, y, across, down] = touch.frame(960.0).map(f64::from);
        Point::from((x + across / 2.0, y + down / 2.0))
    };
    let written = || std::fs::read_to_string(kept).unwrap_or_default();
    let clock = Point::from((960.0, 16.0));
    studio.state.move_pointer(clock, InputTime::now());
    studio.pause(Duration::from_millis(1100))?;
    studio.save(&format!("{picture}.day.ppm"))?;
    studio
        .state
        .move_pointer((960.0, 300.0).into(), InputTime::now());
    studio.roll(&[1.0])?;
    assert!(is_art(studio.pixel(TILE_ART)?), "scrolling shows no music");
    println!("ok: scrolling the notch moves on to what is active");
    studio.state.handle_input(InputEvent::<Mouse>::PointerAxis {
        event: Notch(AxisSource::Wheel, 1.0),
    });
    for step in 0..6 {
        studio.pause(Duration::from_millis(40))?;
        studio.save(&format!("{picture}.page-{step}.ppm"))?;
    }
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.timer-set.ppm"))?;
    studio.roll(&[1.0, 1.0])?;
    studio.save(&format!("{picture}.film-tile.ppm"))?;
    studio.roll(&[-1.0, -1.0])?;
    assert!(
        is_art(studio.pixel(TILE_ART)?),
        "scrolling back shows no music"
    );
    studio.roll(&[-1.0, -1.0])?;
    studio.save(&format!("{picture}.day-again.ppm"))?;
    studio.roll(&[1.0])?;
    studio
        .state
        .move_pointer((960.0, 260.0).into(), InputTime::now());
    studio.pause(Duration::from_millis(100))?;
    studio
        .state
        .move_pointer((960.0, 261.0).into(), InputTime::now());
    studio.pause(Duration::from_millis(1400))?;
    assert!(!is_art(studio.pixel(TILE_ART)?), "the notch stays open");
    println!("ok: and back again, and leaving closes it");
    studio.state.move_pointer(clock, InputTime::now());
    studio.roll(&[1.0, 1.0])?;
    studio.click(button(Touch::Preset(1)))?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.timer-tile.ppm"))?;
    assert!(written().starts_with("until ") && written().ends_with(" 600\n"));
    println!("ok: one click in the notch starts a timer");
    studio.click(button(Touch::Extend))?;
    studio.click(button(Touch::Pause))?;
    studio.pause(Duration::from_millis(500))?;
    assert!(written().starts_with("paused ") && written().ends_with(" 660\n"));
    studio.click(button(Touch::Pause))?;
    studio.pause(Duration::from_millis(500))?;
    assert!(written().starts_with("until "));
    println!("ok: it can be paused and made longer");
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    studio.pause(Duration::from_millis(520))?;
    for step in 0..6 {
        studio.save(&format!("{picture}.drop-{step}.ppm"))?;
        studio.pause(Duration::from_millis(40))?;
    }
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.both.ppm"))?;
    assert!(is_art(studio.pixel(POD)?), "the music has no bubble");
    println!("ok: with a timer the music moves into a bubble of its own");
    let pod = (f64::from(POD.0), 16.0);
    studio.state.move_pointer(pod.into(), InputTime::now());
    studio.pause(Duration::from_millis(1300))?;
    assert!(is_art(studio.pixel(TILE_ART)?), "the bubble does not open");
    println!("ok: the bubble opens too and stays open under the pointer");
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    studio.pause(Duration::from_millis(1200))?;
    Ok(())
}

fn check_silence(
    studio: &mut Studio,
    picture: &str,
    jukebox: zbus::Connection,
) -> Result<(), Box<dyn Error>> {
    zbus::block_on(jukebox.close())?;
    studio.pause(Duration::from_millis(1200))?;
    assert!(!is_art(studio.pixel(POD)?), "the music outlives its player");
    let is_open = |studio: &mut Studio| -> Result<bool, Box<dyn Error>> {
        for x in 800..1120 {
            if studio.pixel((x, 134))?[..3].iter().all(|part| *part > 150) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    assert!(!is_open(studio)?);
    studio
        .state
        .move_pointer((960.0, 16.0).into(), InputTime::now());
    studio.pause(Duration::from_millis(1100))?;
    for (page, turn) in [1.0, 1.0, 1.0, -1.0, -1.0, 1.0].into_iter().enumerate() {
        studio.roll(&[turn])?;
        studio.pause(Duration::from_millis(500))?;
        studio.save(&format!("{picture}.silent-{page}.ppm"))?;
        assert!(is_open(studio)?, "turn {page} closed the notch");
        assert!(!is_art(studio.pixel(TILE_ART)?), "a song without a player");
    }
    println!("ok: when the player is gone the notch still turns through the rest");
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    studio.pause(Duration::from_millis(1400))?;
    assert!(!is_open(studio)?);
    Ok(())
}

fn check_the_end(
    studio: &mut Studio,
    picture: &str,
    folder: &str,
    kept: &Path,
) -> Result<(), Box<dyn Error>> {
    let rang = || {
        let calls = std::fs::read_to_string(format!("{folder}/calls")).unwrap_or_default();
        calls.matches("pw-play").count()
    };
    studio.pause(Duration::from_millis(1800))?;
    studio.save(&format!("{picture}.again.ppm"))?;
    assert_eq!(rang(), 0);
    studio.pause(Duration::from_millis(3200))?;
    studio.save(&format!("{picture}.over.ppm"))?;
    assert_eq!(rang(), 1);
    assert!(!kept.exists());
    println!("ok: a timer survives a restart of the notch and rings once");
    Ok(())
}

fn check_film(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let home = lists::locate("home").ok_or("no config folder")?;
    furnish(&home)?;
    let output = studio.output.clone();
    let mut components = Command::new("euphony-ui")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.wait_for("the bar appears for the film", move |state| {
        state.work_area(&output).unwrap().size.h < SIZE.1
    })?;
    let mut index = open_index(&studio.state, &home, Some(&home.join("Pictures")))?;
    studio.wait_for("a colorful window opens", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(1500))?;
    let checked = check_notch_film(studio, picture)
        .and_then(|()| check_whole_film(studio, picture))
        .and_then(|()| check_covered_film(studio, picture))
        .and_then(|()| check_part_film(studio, picture))
        .and_then(|()| check_lost_film(studio, picture));
    for child in [&mut index, &mut components] {
        child.kill()?;
        child.wait()?;
    }
    checked
}

fn start_film(state: &Euphony, area: &str) -> std::io::Result<Child> {
    Command::new("euphony-ui")
        .args(["film", "offscreen"])
        .args(area.split(' '))
        .arg("quiet")
        .env("WAYLAND_DISPLAY", &state.socket)
        .spawn()
}

const QUIET_SOUNDS: &str = "wireplumber.profiles = { main = {
    hardware.audio = disabled
    hardware.bluetooth = disabled
    hardware.video-capture = disabled
} }";

fn check_share(studio: &mut Studio, picture: &str, both: bool) -> Result<(), Box<dyn Error>> {
    let home = lists::locate("home").ok_or("no config folder")?;
    furnish(&home)?;
    let config = home.ancestors().nth(2).ok_or("no config folder")?;
    let own = config.join("wireplumber/wireplumber.conf.d");
    std::fs::create_dir_all(&own)?;
    std::fs::write(own.join("quiet.conf"), QUIET_SOUNDS)?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("portal");
    let portals = config.join("portals");
    std::fs::create_dir_all(&portals)?;
    for name in ["euphony.portal", "euphony-portals.conf"] {
        std::fs::copy(source.join(name), portals.join(name))?;
    }
    let mut started = Vec::new();
    let mut start = |studio: &mut Studio, program: &str| -> Result<(), Box<dyn Error>> {
        let child = Command::new(program)
            .env("WAYLAND_DISPLAY", &studio.state.socket)
            .env("XDG_CURRENT_DESKTOP", "Euphony")
            .env("XDG_DESKTOP_PORTAL_DIR", &portals)
            .env("XDG_STATE_HOME", config.join("state"))
            .stdin(Stdio::null())
            .spawn()?;
        started.push(child);
        studio.pause(Duration::from_millis(700))
    };
    let checked = ["pipewire", "wireplumber", "euphony-ui"]
        .into_iter()
        .chain(["/usr/libexec/xdg-desktop-portal"])
        .try_for_each(|program| start(studio, program))
        .and_then(|()| {
            if both {
                return check_both_screens(studio, &home, picture);
            }
            check_shared_screen(studio, &home, picture)?;
            check_shared_window(studio, &home, picture)?;
            check_refused_share(studio, &home)
        });
    for mut child in started.into_iter().rev() {
        child.kill()?;
        child.wait()?;
    }
    checked
}

struct Watcher {
    child: Child,
    lines: mpsc::Receiver<String>,
    file: PathBuf,
}

impl Watcher {
    fn new(kinds: u32, home: &Path) -> Result<Self, Box<dyn Error>> {
        let file = home.join(format!("seen-{kinds}"));
        let program = std::env::current_exe()?.with_file_name("share-viewer");
        let mut child = Command::new(program)
            .arg(kinds.to_string())
            .arg(&file)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = BufReader::new(child.stdout.take().ok_or("no answers")?);
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        Ok(Self { child, lines, file })
    }

    fn told(&self, studio: &mut Studio, start: &str) -> Result<String, Box<dyn Error>> {
        let begun = Instant::now();
        while begun.elapsed() < PATIENCE {
            studio.step()?;
            while let Ok(line) = self.lines.try_recv() {
                println!("    the viewer says: {line}");
                if let Some(rest) = line.strip_prefix(start) {
                    return Ok(rest.trim().to_owned());
                }
            }
        }
        Err(format!("the viewer never told: {start}").into())
    }

    fn picture(&self) -> Result<Vec<u8>, Box<dyn Error>> {
        Ok(std::fs::read(&self.file)?)
    }
}

fn answer_share(
    studio: &mut Studio,
    row: Option<usize>,
    picture: &str,
) -> Result<(), Box<dyn Error>> {
    let asking = |state: &Euphony| {
        let window = state.active_window()?;
        (state.app_id_of(&window) == "euphony-sharing").then_some(window)
    };
    studio.wait_for("a window asks what to share", move |state| {
        asking(state).is_some()
    })?;
    studio.pause(Duration::from_millis(700))?;
    let window = asking(&studio.state).ok_or("nothing asks")?;
    let place = studio.rect(&window);
    let at = |x: i32, y: i32| (place.loc + Point::from((x, y))).to_f64();
    if let Some(row) = row {
        studio.click(at(200, 84 + 54 * row as i32 + 25))?;
        studio.pause(Duration::from_millis(500))?;
        studio.save(picture)?;
        studio.click(at(place.size.w - 24 - 46, place.size.h - 34))?;
    } else {
        studio.tap(&[ESCAPE]);
    }
    studio.wait_for("the question goes away", move |state| {
        asking(state).is_none()
    })
}

fn apart(one: &[u8], other: &[u8]) -> (u8, f64) {
    let (mut most, mut all) = (0, 0_u64);
    for (one, other) in one.iter().zip(other) {
        let gap = one.abs_diff(*other);
        most = most.max(gap);
        all += u64::from(gap);
    }
    (most, all as f64 / one.len().max(1) as f64)
}

fn cost_of(name: &str) -> Result<(u64, f64), Box<dyn Error>> {
    for entry in std::fs::read_dir("/proc")? {
        let folder = entry?.path();
        let known = std::fs::read_to_string(folder.join("comm"));
        if !known.is_ok_and(|known| known.trim() == name) {
            continue;
        }
        let rollup = std::fs::read_to_string(folder.join("smaps_rollup"))?;
        let share = rollup.lines().find_map(|line| line.strip_prefix("Pss:"));
        let size = share.and_then(|share| share.trim().strip_suffix(" kB"));
        let mut time = 0.0;
        for task in std::fs::read_dir(folder.join("task"))? {
            let spent = std::fs::read_to_string(task?.path().join("schedstat"))?;
            time += spent.split(' ').next().unwrap_or_default().parse::<f64>()? / 1e6;
        }
        return Ok((size.ok_or("no size")?.trim().parse()?, time));
    }
    Err(format!("{name} is not running").into())
}

fn check_shared_screen(
    studio: &mut Studio,
    home: &Path,
    picture: &str,
) -> Result<(), Box<dyn Error>> {
    let mut watcher = Watcher::new(3, home)?;
    assert_eq!(watcher.told(studio, "offers")?, "3 2");
    println!("ok: applications see that screens and windows can be shared");
    answer_share(studio, Some(0), &format!("{picture}.asked.ppm"))?;
    let node = watcher.told(studio, "node")?;
    assert!(node.ends_with(" 1920 1080"), "{node}");
    watcher.told(studio, "first after")?;
    println!("ok: a shared screen arrives in another application");
    let before = cost_of("euphony-share")?.1;
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_secs(2) {
        let turn = begun.elapsed().as_secs_f64() * 4.0;
        let at = (960.0 + 500.0 * turn.cos(), 540.0 + 300.0 * turn.sin());
        studio.state.move_pointer(at.into(), InputTime::now());
        studio.step()?;
    }
    let (size, after) = cost_of("euphony-share")?;
    let busy = (after - before) / 20.0;
    println!("ok: euphony-share holds {size} kB and works {busy:.1}% while things move");
    studio.pause(Duration::from_millis(500))?;
    let before = cost_of("euphony-share")?.1;
    studio.pause(Duration::from_millis(1000))?;
    let idle = cost_of("euphony-share")?.1 - before;
    println!("ok: it works {idle:.2} ms in a second when nothing moves");
    let meant = studio.colors()?;
    let seen = watcher.picture()?;
    assert_eq!(seen.len(), SIZE.0 as usize * SIZE.1 as usize * 4);
    let seen: Vec<u8> = seen
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();
    let bar = 44 * SIZE.0 as usize * 3;
    let (most, mean) = apart(&seen[bar..], &meant[bar..]);
    println!("ok: the shared screen differs by {mean:.3} of 255 on average, {most} at most");
    assert!(mean < 0.5, "the shared screen looks different");
    studio.save(&format!("{picture}.sign.ppm"))?;
    let dot = studio.pixel((SIZE.0 / 2 - 74 - 78 + 20, 16))?;
    assert!(dot[0] > 200 && dot[1] < 120, "the notch shows no sign");
    println!("ok: the notch shows that the screen is shared");
    studio.tap(&[LOGO, CTRL, R]);
    let ended = watcher.told(studio, "ended")?;
    let mut numbers = ended.split(' ').map(str::parse::<f64>);
    let (count, time) = (
        numbers.next().ok_or("no count")??,
        numbers.next().ok_or("no time")??,
    );
    println!("ok: {count} pictures arrived in {time} ms, and stopping ends the sharing");
    assert!(count > 20.0, "the shared screen stands still");
    watcher.child.wait()?;
    studio.wait_for("nothing is shared any more", |state| state.film.is_none())
}

fn check_shared_window(
    studio: &mut Studio,
    home: &Path,
    picture: &str,
) -> Result<(), Box<dyn Error>> {
    let mut shown = Command::new("euphony-ui")
        .args([
            OsStr::new("poetics"),
            home.join("Pictures/blue.png").as_os_str(),
        ])
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.wait_for("a picture opens", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(900))?;
    let mut watcher = Watcher::new(2, home)?;
    answer_share(studio, Some(1), &format!("{picture}.windows.ppm"))?;
    let node = watcher.told(studio, "node")?;
    watcher.told(studio, "first after")?;
    studio.pause(Duration::from_millis(900))?;
    let mut size = node.split(' ').skip(1).map(str::parse::<usize>);
    let (width, height) = (
        size.next().ok_or("no width")??,
        size.next().ok_or("no height")??,
    );
    let seen = watcher.picture()?;
    assert_eq!(seen.len(), width * height * 4);
    if studio.pictures {
        let mut file = File::create(format!("{picture}.window.ppm"))?;
        writeln!(file, "P6 {width} {height} 255")?;
        for pixel in seen.as_chunks::<4>().0 {
            file.write_all(&pixel[..3])?;
        }
    }
    let blue = seen.as_chunks::<4>().0.iter();
    let blue = blue
        .filter(|pixel| apart(&pixel[..3], &BLUE).0 < 12)
        .count();
    println!("ok: one window is shared at {width} by {height}, {blue} pixels of it are blue");
    assert!(blue > 1000, "the shared window is not the picture");
    shown.kill()?;
    shown.wait()?;
    watcher.told(studio, "ended")?;
    watcher.child.wait()?;
    println!("ok: closing a shared window ends the sharing");
    studio.wait_for("nothing is shared any more", |state| state.film.is_none())
}

fn part_of(wide: &[u8], across: usize, corner: (usize, usize)) -> Vec<u8> {
    let rows = wide.chunks_exact(across * 3).skip(corner.1);
    rows.take(SIZE.1 as usize)
        .flat_map(|row| &row[corner.0 * 3..(corner.0 + SIZE.0 as usize) * 3])
        .copied()
        .collect()
}

fn check_both_screens(
    studio: &mut Studio,
    home: &Path,
    picture: &str,
) -> Result<(), Box<dyn Error>> {
    const LOWER: i32 = 100;
    let across = SIZE.0 as usize * 2;
    let down = (SIZE.1 + LOWER) as usize;
    let other = screen("beside");
    let global = other.create_global::<Euphony>(&studio.state.display);
    other.change_current_state(None, None, None, Some((SIZE.0, LOWER).into()));
    studio.state.space.map_output(&other, (SIZE.0, LOWER));
    let there = other.clone();
    studio.wait_for("the second screen gets a bar", move |state| {
        state.work_area(&there).unwrap().size.h < SIZE.1
    })?;
    let mut shown = Command::new("euphony-ui")
        .args([
            OsStr::new("poetics"),
            home.join("Pictures/blue.png").as_os_str(),
        ])
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.wait_for("a picture opens", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(900))?;
    let window = studio.state.active_window().ok_or("no picture")?;
    let place = Point::from((SIZE.0 + 300, LOWER + 200));
    studio.state.space.relocate_element(&window, place);
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    studio.pause(Duration::from_millis(500))?;
    let here = studio.output.clone();
    let mut meant = Vec::new();
    for output in [&other, &here] {
        studio.output = output.clone();
        studio.tracker = OutputDamageTracker::from_output(output);
        studio.pause(Duration::from_millis(600))?;
        meant.push(studio.colors()?);
    }
    let bar = 44 * SIZE.0 as usize * 3;
    let compare = |wide: &[u8], meant: &[Vec<u8>], most: f64| {
        assert_eq!(wide.len(), across * down * 3);
        let corners = [(SIZE.0 as usize, LOWER as usize), (0, 0)];
        for (meant, corner) in meant.iter().zip(corners) {
            let seen = part_of(wide, across, corner);
            let (_, mean) = apart(&seen[bar..], &meant[bar..]);
            println!("ok: the screen at {corner:?} differs by {mean:.3} of 255 on average");
            assert!(mean < most, "one of the screens looks different");
        }
        let gap = &wide[across * 3 - 300..across * 3];
        assert!(gap.iter().all(|color| *color < 6), "the gap is not black");
    };
    let blue = |wide: &[u8]| {
        let pixels = wide.as_chunks::<3>().0.iter();
        pixels.filter(|pixel| apart(*pixel, &BLUE).0 < 16).count()
    };

    let mut watcher = Watcher::new(3, home)?;
    answer_share(studio, Some(2), &format!("{picture}.asked.ppm"))?;
    let node = watcher.told(studio, "node")?;
    assert!(node.ends_with(&format!(" {across} {down}")), "{node}");
    watcher.told(studio, "first after")?;
    studio.pause(Duration::from_millis(900))?;
    let seen = watcher.picture()?;
    let pixels = seen.as_chunks::<4>().0.iter();
    let seen: Vec<u8> = pixels
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();
    compare(&seen, &meant, 0.5);
    assert!(blue(&seen) > 1000, "the window on the other screen is lost");
    println!("ok: both screens are shared in one picture");
    studio.tap(&[LOGO, CTRL, R]);
    watcher.told(studio, "ended")?;
    watcher.child.wait()?;

    let clock = Point::from((960.0, 16.0));
    studio.state.move_pointer(clock, InputTime::now());
    studio.roll(&[1.0, 1.0])?;
    studio.save(&format!("{picture}.notch.ppm"))?;
    let [x, y, wide, tall] = Touch::Film(Reach::Everywhere, 2)
        .frame(960.0)
        .map(f64::from);
    studio.click((x + wide / 2.0, y + tall / 2.0).into())?;
    studio.wait_for("the notch records both screens", |state| {
        state.film.is_some()
    })?;
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    studio.pause(Duration::from_millis(2500))?;
    let dot = (SIZE.0 / 2 - 74 - 78 + 20, 16);
    meant.clear();
    for output in [&other, &here] {
        studio.output = output.clone();
        studio.tracker = OutputDamageTracker::from_output(output);
        studio.pause(Duration::from_millis(900))?;
        let seen = studio.pixel(dot)?;
        assert!(seen[0] > 200 && seen[1] < 120, "a screen shows no sign");
        meant.push(studio.colors()?);
    }
    println!("ok: both notches show that they are recorded");
    studio.tap(&[LOGO, CTRL, R]);
    let ready = |films: &[PathBuf]| {
        films.len() == 1 && films[0].extension().is_some_and(|kind| kind == "mp4")
    };
    let begun = Instant::now();
    while !ready(&films()?) {
        studio.step()?;
        assert!(begun.elapsed() < PATIENCE, "no film was saved");
    }
    studio.pause(Duration::from_millis(500))?;
    let film = films()?.remove(0);
    let size = ask_about(&film, "stream=width,height")?;
    assert_eq!(size, format!("{across} {down}"));
    let seen = last_picture(&film)?;
    if studio.pictures {
        let mut file = File::create(format!("{picture}.wide.ppm"))?;
        writeln!(file, "P6 {across} {down} 255")?;
        file.write_all(&seen)?;
    }
    compare(&seen, &meant, 2.0);
    println!("ok: both screens are in one film");

    let mut recorder = Command::new("euphony-ui")
        .args(["film", "screens", "quiet"])
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.wait_for("both are recorded again", |state| state.film.is_some())?;
    studio.pause(Duration::from_millis(600))?;
    studio.state.remove_output(&other);
    assert!(studio.state.film.is_none());
    println!("ok: unplugging one of them ends the film");
    while recorder.try_wait()?.is_none() {
        studio.step()?;
    }
    studio.state.display.remove_global::<Euphony>(global);
    shown.kill()?;
    shown.wait()?;
    Ok(())
}

fn check_refused_share(studio: &mut Studio, home: &Path) -> Result<(), Box<dyn Error>> {
    let mut watcher = Watcher::new(1, home)?;
    answer_share(studio, None, "")?;
    while watcher.told(studio, "response")? != "1" {}
    assert!(!watcher.child.wait()?.success() && studio.state.film.is_none());
    println!("ok: saying no shares nothing");
    Ok(())
}

fn check_notch_film(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let middle = |touch: Touch| {
        let [x, y, across, down] = touch.frame(960.0).map(f64::from);
        Point::from((x + across / 2.0, y + down / 2.0))
    };
    let clock = Point::from((960.0, 16.0));
    studio.state.move_pointer(clock, InputTime::now());
    studio.roll(&[1.0, 1.0])?;
    studio.save(&format!("{picture}.notch.ppm"))?;
    studio.click(middle(Touch::Film(Reach::Area, 1)))?;
    studio.wait_for("the notch lets an area be chosen", |state| {
        state.commanding_panel().is_some()
    })?;
    studio.pause(Duration::from_millis(900))?;
    studio.save(&format!("{picture}.notch-area.ppm"))?;
    studio.tap(&[ESCAPE]);
    studio.wait_for("and it can be left", |state| {
        state.commanding_panel().is_none()
    })?;
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    studio.pause(Duration::from_millis(600))?;
    studio.state.move_pointer(clock, InputTime::now());
    studio.roll(&[1.0, 1.0])?;
    studio.click(middle(Touch::Film(Reach::Here, 1)))?;
    studio.wait_for("the notch records the whole screen", |state| {
        state.film.is_some()
    })?;
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    studio.pause(Duration::from_millis(1500))?;
    studio.state.move_pointer(clock, InputTime::now());
    studio.roll(&[1.0])?;
    studio.save(&format!("{picture}.notch-rolling.ppm"))?;
    studio.click(middle(Touch::Cut))?;
    studio.wait_for("and stops it", |state| state.film.is_none())?;
    studio.state.move_pointer(IDLE.into(), InputTime::now());
    let begun = Instant::now();
    while films()?.is_empty() {
        studio.step()?;
        assert!(begun.elapsed() < PATIENCE, "no film was saved");
    }
    studio.pause(NOTE_SECONDS + Duration::from_millis(1500))?;
    for film in films()? {
        std::fs::remove_file(film)?;
    }
    Ok(())
}

fn check_whole_film(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let filming = |state: &Euphony| state.film.is_some();
    let over = |state: &Euphony| state.film.is_none();
    let dot = (SIZE.0 / 2 - 74 - 78 + 20, 16);
    let red = |seen: [u8; 4]| seen[0] > 200 && seen[1] < 120;
    assert!(!red(studio.pixel(dot)?));
    let bare = wings(&studio.colors()?);
    let begun = Instant::now();
    let mut recorder = start_film(&studio.state, "0 0 1920 1080")?;
    studio.wait_for("the whole screen is being recorded", filming)?;
    println!("ok: the recorder was ready in {:?}", begun.elapsed());
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(1600) {
        let turn = begun.elapsed().as_secs_f64() * 4.0;
        let at = (960.0 + 500.0 * turn.cos(), 540.0 + 300.0 * turn.sin());
        studio.state.move_pointer(at.into(), InputTime::now());
        studio.pause(Duration::from_millis(8))?;
    }
    let moved = begun.elapsed();
    studio.save(&format!("{picture}.sign.ppm"))?;
    assert!(red(studio.pixel(dot)?), "Horizon shows no sign");
    println!("ok: Horizon shows that something is recorded");
    studio
        .state
        .darken_when_idle(Some(Duration::from_millis(300)));
    studio.pause(Duration::from_millis(1500))?;
    assert!(!studio.state.night.is_on(), "the screens went dark");
    studio.state.darken_when_idle(None);
    println!("ok: the screens stay on while recording");
    let meant = studio.colors()?;
    studio.save(&format!("{picture}.meant.ppm"))?;
    studio.tap(&[LOGO, CTRL, R]);
    assert!(over(&studio.state));
    let lasted = begun.elapsed();
    println!("ok: Super+Ctrl+R stops the recording");
    let begun = Instant::now();
    while recorder.try_wait()?.is_none() {
        studio.step()?;
        assert!(begun.elapsed() < PATIENCE, "the recorder never finished");
    }
    println!("ok: the film was ready in {:?}", begun.elapsed());
    studio.pause(Duration::from_millis(900))?;
    assert!(!red(studio.pixel(dot)?), "the sign stays");
    studio.save(&format!("{picture}.saved.ppm"))?;

    let films = films()?;
    assert_eq!(films.len(), 1);
    assert_eq!(films[0].extension().unwrap(), "mp4");
    let facts = "stream=codec_name,width,height,color_range,color_space";
    assert_eq!(ask_about(&films[0], facts)?, "h264 1920 1080 tv bt709");
    let length: f64 = ask_about(&films[0], "format=duration")?.parse()?;
    let gap = (length - lasted.as_secs_f64()).abs();
    assert!(
        gap < 0.35,
        "{length} s in the film, {lasted:?} on the clock"
    );
    let pictures: f64 = ask_about(&films[0], "stream=nb_read_packets")?.parse()?;
    let rate = pictures / moved.as_secs_f64();
    println!("ok: {pictures} pictures in {length:.2} s, about {rate:.0} each second");
    if studio.pictures {
        std::fs::copy(&films[0], format!("{picture}.whole.mp4"))?;
    }
    let shown = last_picture(&films[0])?;
    assert_ne!(wings(&meant), bare);
    let (_, mean) = apart(&wings(&shown), &bare);
    assert!(mean < 2.0, "the sign is in the film: {mean:.2}");
    println!("ok: the film shows Horizon as if nothing was recorded");
    let start = 44 * SIZE.0 as usize * 3;
    let (mut most, mut all) = (0, 0_u64);
    for (shown, meant) in shown[start..].iter().zip(&meant[start..]) {
        let gap = shown.abs_diff(*meant);
        most = most.max(gap);
        all += u64::from(gap);
    }
    let mean = all as f64 / (shown.len() - start) as f64;
    println!("ok: the film differs by {mean:.2} of 255 on average, {most} at most");
    assert!(mean < 2.0, "the film looks different");
    Ok(())
}

fn wings(colors: &[u8]) -> Vec<u8> {
    let middle = SIZE.0 as usize / 2;
    let rows = colors
        .as_chunks::<{ SIZE.0 as usize * 3 }>()
        .0
        .iter()
        .take(44);
    rows.flat_map(|row| {
        let side = |from: usize| &row[from * 3..(from + 90) * 3];
        [side(middle - 164), side(middle + 74)].concat()
    })
    .collect()
}

fn check_covered_film(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let dot = (SIZE.0 / 2 - 74 - 78 + 20, 16);
    let red = |seen: [u8; 4]| seen[0] > 200 && seen[1] < 120;
    studio.pause(NOTE_SECONDS + Duration::from_millis(900))?;
    studio.tap(&[LOGO, F11]);
    studio.pause(Duration::from_millis(1500))?;
    let bare = studio.colors()?;
    studio.save(&format!("{picture}.covered-before.ppm"))?;
    let mut recorder = start_film(&studio.state, "0 0 1920 1080")?;
    studio.wait_for("a fullscreen window is being recorded", |state| {
        state.film.is_some()
    })?;
    studio.pause(Duration::from_millis(1800))?;
    studio.save(&format!("{picture}.covered-sign.ppm"))?;
    assert!(red(studio.pixel(dot)?), "no sign above a fullscreen window");
    println!("ok: a recording is told above a fullscreen window");
    studio.tap(&[LOGO, CTRL, R]);
    let begun = Instant::now();
    while recorder.try_wait()?.is_none() {
        studio.step()?;
        assert!(begun.elapsed() < PATIENCE, "the recorder never finished");
    }
    studio.pause(Duration::from_millis(900))?;
    assert!(!red(studio.pixel(dot)?), "the sign stays");
    let film = films()?.pop().ok_or("no film was saved")?;
    let (_, mean) = apart(&last_picture(&film)?, &bare);
    assert!(mean < 2.0, "the film shows more than the window: {mean:.2}");
    println!("ok: and the film shows only the window");
    std::fs::remove_file(film)?;
    studio.tap(&[LOGO, F11]);
    studio.pause(NOTE_SECONDS + Duration::from_millis(900))?;
    Ok(())
}

fn check_part_film(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let open = |state: &Euphony| state.commanding_panel().is_some();
    let filming = |state: &Euphony| state.film.is_some();
    let over = |state: &Euphony| state.film.is_none();
    let drag = |studio: &mut Studio, to: (f64, f64)| -> Result<(), Box<dyn Error>> {
        studio
            .state
            .move_pointer((401.0, 301.0).into(), InputTime::now());
        let press = |studio: &mut Studio, how| {
            studio
                .state
                .press_button(LEFT_BUTTON, how, InputTime::now());
        };
        press(studio, ButtonState::Pressed);
        for step in 1..=10 {
            let share = f64::from(step) / 10.0;
            let at = (
                401.0 + (to.0 - 401.0) * share,
                301.0 + (to.1 - 301.0) * share,
            );
            studio.state.move_pointer(at.into(), InputTime::now());
            studio.pause(Duration::from_millis(16))?;
        }
        press(studio, ButtonState::Released);
        Ok(())
    };
    studio.tap(&[LOGO, CTRL, R]);
    studio.wait_for("Super+Ctrl+R asks what to record", open)?;
    studio.pause(Duration::from_millis(500))?;
    let loud = studio.colors()?;
    studio.save(&format!("{picture}.choosing.ppm"))?;
    for key in [CAPS, S, CAPS] {
        studio.tap(&[key]);
    }
    studio.pause(Duration::from_millis(200))?;
    assert!(studio.colors()? != loud, "S changes nothing");
    println!("ok: S leaves out the sound, even with Caps Lock on");
    studio.save(&format!("{picture}.quiet.ppm"))?;
    drag(studio, (480.0, 330.0))?;
    studio.pause(Duration::from_millis(400))?;
    assert!(open(&studio.state) && over(&studio.state));
    println!("ok: an area too small for a film is not accepted");
    drag(studio, (1003.4, 703.0))?;
    studio.wait_for("the chosen area is being recorded", filming)?;
    assert!(!open(&studio.state));
    studio
        .state
        .move_pointer((1500.0, 900.0).into(), InputTime::now());
    studio.pause(Duration::from_millis(3500))?;
    let stop = Point::from((f64::from(SIZE.0) / 2.0 + 74.0 + 78.0 - 20.0, 16.0));
    studio.click(stop)?;
    studio.wait_for("the sign in Horizon stops it", over)?;
    let begun = Instant::now();
    while films()?
        .iter()
        .filter(|film| film.extension().unwrap() == "mp4")
        .count()
        < 2
        || films()?.len() > 2
    {
        studio.step()?;
        assert!(begun.elapsed() < PATIENCE, "the second film never appeared");
    }
    let films = films()?;
    if studio.pictures {
        std::fs::copy(&films[1], format!("{picture}.part.mp4"))?;
    }
    let size = ask_about(&films[1], "stream=width,height")?;
    assert_eq!(size, "600 402");
    let times = ask_about(&films[1], "packet=pts_time")?;
    let times = times.split(' ').filter_map(|time| time.parse::<f32>().ok());
    let resting = times.filter(|time| *time > 1.0).count();
    assert!(
        (2..6).contains(&resting),
        "{resting} pictures of a still area"
    );
    println!("ok: a resting area needs only {resting} pictures in 2.5 s");
    Ok(())
}

fn check_lost_film(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let filming = |state: &Euphony| state.film.is_some();
    let over = |state: &Euphony| state.film.is_none();
    let address = format!(
        "{}/euphony-{}",
        std::env::var("XDG_RUNTIME_DIR")?,
        studio.state.socket.display()
    );
    let mut stranger = Command::new(std::env::current_exe()?)
        .env("OFFSCREEN_SAY", &address)
        .args(["film", "offscreen", "0", "0", "640", "480"])
        .spawn()?;
    studio.pause(Duration::from_millis(500))?;
    assert!(
        stranger.try_wait()?.is_some(),
        "the program was not answered"
    );
    assert!(over(&studio.state));
    println!("ok: another program may not record the screen");

    let count = films()?.len();
    let mut ear = UnixStream::connect(&address)?;
    ear.write_all(b"watch\n")?;
    ear.set_nonblocking(true)?;
    let mut heard = Vec::new();
    let blind =
        "program=$(command -v euphony-ui); PATH=/nowhere exec $program film offscreen 0 0 640 480";
    let mut recorder = Command::new("sh")
        .args(["-c", blind])
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    let begun = Instant::now();
    while !String::from_utf8_lossy(&heard).contains("unfilmed\t") {
        studio.step()?;
        let _ = ear.read_to_end(&mut heard);
        assert!(begun.elapsed() < PATIENCE, "nobody hears of the failure");
    }
    while recorder.try_wait()?.is_none() {
        studio.step()?;
        assert!(begun.elapsed() < PATIENCE, "the recorder never ends");
    }
    assert_eq!(films()?.len(), count);
    println!("ok: without an encoder it says so and leaves nothing behind");
    studio.pause(Duration::from_millis(1200))?;
    studio.save(&format!("{picture}.unfilmed.ppm"))?;

    let mut recorder = start_film(&studio.state, "100 100 640 480")?;
    studio.wait_for("a film starts", filming)?;
    studio.pause(Duration::from_millis(1300))?;
    recorder.kill()?;
    recorder.wait()?;
    studio.wait_for("a recorder that dies ends its film", over)?;
    studio.pause(Duration::from_millis(500))?;
    let kept = films()?;
    assert_eq!(kept.len(), count + 1);
    let draft = kept
        .iter()
        .find(|film| film.extension().unwrap() == "mkv")
        .ok_or("nothing was kept")?;
    let pictures: u32 = ask_about(draft, "stream=nb_read_packets")?.parse()?;
    assert!(pictures >= 1);
    println!("ok: what it had recorded can still be watched");

    let mut recorder = start_film(&studio.state, "0 0 1920 1080")?;
    studio.wait_for("one more film starts", filming)?;
    studio.pause(Duration::from_millis(400))?;
    studio.state.lock_screen();
    assert!(over(&studio.state));
    println!("ok: locking the screen ends the film first");
    let begun = Instant::now();
    while recorder.try_wait()?.is_none() {
        studio.step()?;
        assert!(begun.elapsed() < PATIENCE, "the recorder never finished");
    }
    let left = std::fs::read_dir(std::env::var("XDG_RUNTIME_DIR")?)?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains("film"))
        .count();
    assert_eq!(left, 0);
    println!("ok: nothing is left in memory");
    Ok(())
}

fn process_of(state: &Euphony, window: &Window) -> Result<i32, Box<dyn Error>> {
    let surface = window
        .toplevel()
        .ok_or("not a Wayland window")?
        .wl_surface();
    let client = surface.client().ok_or("the window has no program")?;
    Ok(client.get_credentials(&state.display)?.pid)
}

struct Mouse;

struct Notch(AxisSource, f64);

impl PartialEq for Mouse {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Mouse {}

impl std::hash::Hash for Mouse {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}

impl Device for Mouse {
    fn id(&self) -> String {
        "mouse".into()
    }

    fn name(&self) -> String {
        "mouse".into()
    }

    fn has_capability(&self, capability: DeviceCapability) -> bool {
        capability == DeviceCapability::Pointer
    }

    fn usb_id(&self) -> Option<(u32, u32)> {
        None
    }

    fn syspath(&self) -> Option<PathBuf> {
        None
    }
}

impl Happening<Mouse> for Notch {
    fn time(&self) -> InputTime {
        InputTime::now()
    }

    fn device(&self) -> Mouse {
        Mouse
    }
}

impl PointerAxisEvent<Mouse> for Notch {
    fn amount(&self, axis: Axis) -> Option<f64> {
        (self.0 == AxisSource::Finger).then_some(if axis == Axis::Vertical {
            15.0 * self.1
        } else {
            0.0
        })
    }

    fn amount_v120(&self, axis: Axis) -> Option<f64> {
        (self.0 == AxisSource::Wheel).then_some(if axis == Axis::Vertical {
            120.0 * self.1
        } else {
            0.0
        })
    }

    fn source(&self) -> AxisSource {
        self.0
    }

    fn relative_direction(&self, _: Axis) -> AxisRelativeDirection {
        AxisRelativeDirection::Identical
    }
}

impl InputBackend for Mouse {
    type Device = Mouse;
    type KeyboardKeyEvent = UnusedEvent;
    type PointerAxisEvent = Notch;
    type PointerButtonEvent = UnusedEvent;
    type PointerMotionEvent = UnusedEvent;
    type PointerMotionAbsoluteEvent = UnusedEvent;
    type GestureSwipeBeginEvent = UnusedEvent;
    type GestureSwipeUpdateEvent = UnusedEvent;
    type GestureSwipeEndEvent = UnusedEvent;
    type GesturePinchBeginEvent = UnusedEvent;
    type GesturePinchUpdateEvent = UnusedEvent;
    type GesturePinchEndEvent = UnusedEvent;
    type GestureHoldBeginEvent = UnusedEvent;
    type GestureHoldEndEvent = UnusedEvent;
    type TouchDownEvent = UnusedEvent;
    type TouchUpEvent = UnusedEvent;
    type TouchMotionEvent = UnusedEvent;
    type TouchCancelEvent = UnusedEvent;
    type TouchFrameEvent = UnusedEvent;
    type TabletToolAxisEvent = UnusedEvent;
    type TabletToolProximityEvent = UnusedEvent;
    type TabletToolTipEvent = UnusedEvent;
    type TabletToolButtonEvent = UnusedEvent;
    type TabletPadButtonEvent = UnusedEvent;
    type TabletPadRingEvent = UnusedEvent;
    type TabletPadStripEvent = UnusedEvent;
    type SwitchToggleEvent = UnusedEvent;
    type SpecialEvent = ();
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

fn check_busy(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let desk = studio.state.space.elements().next().unwrap().clone();
    let formats = studio.renderer.dmabuf_formats();
    let feedback = DmabufFeedbackBuilder::new(studio.gpu.dev_id(), formats).build()?;
    let display = studio.state.display.clone();
    studio
        .state
        .dmabuf_state
        .create_global_with_default_feedback::<Euphony>(&display, &feedback);
    let script = format!("{}/heavy.py", std::env::var("XDG_CONFIG_HOME")?);
    std::fs::write(&script, include_str!("pretend_heavy.py"))?;
    studio.state.launch(&format!(
        "env DBUS_SESSION_BUS_ADDRESS=disabled: SDL_VIDEODRIVER=wayland python3 {script} {HEAVY_ROUNDS}"
    ));
    studio.wait_for("a program that keeps the GPU busy opens", |state| {
        state.space.elements().count() == 2
    })?;
    let window = studio.state.active_window().unwrap();
    assert_ne!(window, desk);
    let surface = surface_of(&window).unwrap();
    let picture = || {
        with_renderer_surface_state(&surface, |state| {
            let buffer = state.buffer()?;
            Some((state.current_commit(), get_dmabuf(buffer).cloned().ok()?))
        })
        .flatten()
    };
    let (mut last, mut pictures, mut unfinished) = (None, 0, 0);
    let begun = Instant::now();
    let middle = studio.rect(&window).to_f64().loc + Point::from((300.0, 300.0));
    while begun.elapsed() < PATIENCE {
        let along = f64::from(pictures % 100);
        let at = middle + Point::from((along, 0.0));
        studio.state.move_pointer(at, InputTime::now());
        studio.step()?;
        if let Some((commit, picture)) = picture()
            && last != Some(commit)
        {
            last = Some(commit);
            pictures += 1;
            unfinished += u32::from(picture.generate_blocker(Interest::READ).is_ok());
        }
    }
    println!("{pictures} pictures from the busy program, {unfinished} taken too early");
    assert!(pictures > 10);
    assert_eq!(unfinished, 0);
    println!("ok: a picture is only used once the GPU has finished it");
    Ok(())
}

fn check_steady(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    studio.state.launch(STEADY_WRITER);
    studio.wait_for("a terminal that never stops writing opens", |state| {
        state.space.elements().count() == 2
    })?;
    let mut draw = |pictures: u64| -> Result<(), Box<dyn Error>> {
        let (mut drawn, mut along) = (0, 0_u32);
        while drawn < pictures {
            along = (along + 1) % 400;
            let at = (700.0 + f64::from(along), 500.0).into();
            studio.state.move_pointer(at, InputTime::now());
            if let Some(work) = studio.draw(Duration::ZERO)? {
                work.wait()?;
                drawn += 1;
            }
        }
        Ok(())
    };
    draw(STEADY_WARMTH)?;
    let before = own_memory()?;
    draw(STEADY_FRAMES)?;
    let grown = own_memory()?.saturating_sub(before);
    println!("{STEADY_FRAMES} pictures made memory grow by {grown} bytes");
    assert!(grown < STEADY_FRAMES * STEADY_LIMIT, "{grown} bytes");
    println!("ok: drawing for a long time does not eat memory");
    let window = studio.state.active_window().unwrap();
    let program = process_of(&studio.state, &window)?;
    let given = std::fs::read(format!("/proc/{program}/environ"))?;
    assert!(!String::from_utf8_lossy(&given).contains(DRIVER_RECORD));
    println!("ok: applications do not get the driver setting of the window manager");
    Ok(())
}

fn check_wear(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let output = studio.output.clone();
    studio.state.start(Ward::Components);
    studio.wait_for("Horizon opens", |state| {
        state.work_area(&output).unwrap().size.h < SIZE.1
    })?;
    studio.pause(Duration::from_millis(1500))?;
    let horizon = studio.state.guard.process(Ward::Components).unwrap();
    let count = |place: String| Ok::<_, std::io::Error>(std::fs::read_dir(place)?.count());
    let held = |studio: &mut Studio| -> Result<[usize; 4], Box<dyn Error>> {
        studio.wait_for_stillness()?;
        studio.pause(Duration::from_millis(1500))?;
        Ok([
            count("/proc/self/fd".into())?,
            count("/proc/self/task".into())?,
            count(format!("/proc/{horizon}/fd"))?,
            count(format!("/proc/{horizon}/task"))?,
        ])
    };
    let until = |studio: &mut Studio, reached: &dyn Fn(&Euphony) -> bool| {
        let begun = Instant::now();
        while !reached(&studio.state) {
            studio.step()?;
            assert!(begun.elapsed() < PATIENCE, "it took too long");
        }
        Ok::<_, Box<dyn Error>>(())
    };
    let wear = |studio: &mut Studio, rounds: usize| -> Result<(), Box<dyn Error>> {
        for _ in 0..rounds {
            studio.tap(&[LOGO, T]);
            until(studio, &|state| state.space.elements().count() == 2)?;
            studio.pause(Duration::from_millis(120))?;
            studio.tap(&[LOGO, Q]);
            until(studio, &|state| state.space.elements().count() == 1)?;
            studio.tap(&[LOGO]);
            until(studio, &|state| state.commanding_panel().is_some())?;
            studio.pause(Duration::from_millis(120))?;
            studio.tap(&[LOGO]);
            until(studio, &|state| state.commanding_panel().is_none())?;
        }
        Ok(())
    };
    wear(studio, WEAR_WARMTH)?;
    let (before, memory) = (held(studio)?, own_memory()?);
    wear(studio, WEAR_ROUNDS)?;
    let (after, grown) = (held(studio)?, own_memory()?.saturating_sub(memory));
    println!("{WEAR_ROUNDS} rounds: files and threads {before:?} to {after:?}, {grown} bytes");
    assert_eq!(after, before);
    assert!(grown < WEAR_ROUNDS as u64 * WEAR_LIMIT, "{grown} bytes");
    println!("ok: opening and closing windows leaves nothing behind");
    Ok(())
}

fn own_memory() -> Result<u64, Box<dyn Error>> {
    let sums = std::fs::read_to_string("/proc/self/smaps_rollup")?;
    let held = sums
        .lines()
        .find_map(|line| line.strip_prefix("Anonymous:"))
        .and_then(|held| held.split_whitespace().next())
        .ok_or("the system does not tell how much memory is used")?;
    Ok(held.parse::<u64>()? * 1024)
}

fn panes(studio: &mut Studio) -> Vec<CommitCounter> {
    let scene = studio.state.scene();
    let elements: Vec<Element<GlesRenderer>> = scene.elements(&mut studio.renderer, &studio.output);
    let glass = elements
        .iter()
        .filter(|element| matches!(element, Element::Glass(_)));
    glass.map(|element| element.current_commit()).collect()
}

fn check_lock_panes(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME")?);
    let half = SIZE.0 as usize / 2;
    let image = Image {
        pixels: (0..SIZE.0 as usize * SIZE.1 as usize)
            .map(|index| match (index % half) / 24 % 2 {
                0 => [BLUE[2], BLUE[1], BLUE[0], 255],
                _ => [GREEN[2], GREEN[1], GREEN[0], 255],
            })
            .collect(),
        width: SIZE.0 as usize,
        height: SIZE.1 as usize,
    };
    let wall = folder.join("stripes.png");
    pngs::write(File::create(&wall)?, &image, &[])?;
    let file = wallpaper::place().ok_or("no config folder")?;
    wallpaper::hang(&wall, (SIZE.0 as u32, SIZE.1 as u32), &file)?;
    let shut = |state: &Euphony| state.lock.is_confirmed() && state.lock_target().is_some();
    let open = |state: &Euphony| !state.lock.is_on() && !state.lock.moving();
    let clock = |studio: &mut Studio| -> Result<Vec<[u8; 4]>, Box<dyn Error>> {
        (600..1320).map(|x| studio.pixel((x, 330))).collect()
    };
    let now = || std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    while !(1..30).contains(&(now() % 60)) {
        studio.step()?;
    }
    let mut looks = Vec::new();
    let mut times = Vec::new();
    for (name, settings, wanted) in [
        ("solid", "material = solid", 0),
        ("off", "material = liquid\nglass-lock = no", 1),
        ("blur", "material = blur", 3),
        (
            "liquid",
            "material = liquid\nglass-windows = no\nglass-horizon = no",
            2,
        ),
    ] {
        write_settings(settings)?;
        studio.pause(Duration::from_millis(900))?;
        studio.state.lock_screen();
        studio.wait_for(&format!("it locks with {name}"), shut)?;
        studio.save(&format!("{picture}.{name}-soon.ppm"))?;
        studio.pause(Duration::from_millis(2600))?;
        studio.save(&format!("{picture}.{name}.ppm"))?;
        assert_eq!(panes(studio).len(), wanted, "{name}");
        studio.wait_for_stillness()?;
        assert!(!studio.state.animating());
        looks.push(clock(studio)?);
        times.push(now() % 3600);
        let still = panes(studio);
        studio.run(20)?;
        assert_eq!(panes(studio), still);
        studio.tap(&[LEFT]);
        studio.pause(Duration::from_millis(250))?;
        studio.save(&format!("{picture}.{name}-waking.ppm"))?;
        studio.pause(Duration::from_millis(1500))?;
        studio.save(&format!("{picture}.{name}-awake.ppm"))?;
        let cards = panes(studio).len();
        let more = wanted > 0 && name != "off";
        assert_eq!(cards > wanted, more, "{name} {cards}");
        force_open(studio)?;
        studio.wait_for("it opens", open)?;
        studio.pause(Duration::from_millis(300))?;
    }
    let pairs = looks[0].iter().zip(&looks[1]).enumerate();
    let apart = pairs.filter(|(_, (a, b))| {
        let far = a.iter().zip(*b).map(|(a, b)| a.abs_diff(*b)).max();
        far >= Some(40)
    });
    let apart: Vec<_> = apart.collect();
    assert!(apart.len() < 20, "seen at {times:?}, apart: {apart:?}");
    println!("ok: the lock stays as it was when glass is off there");
    assert!(looks[2] != looks[0] && looks[3] != looks[0] && looks[2] != looks[3]);
    println!("ok: the clock, the date, the calendar and the cards of the lock are glass");
    Ok(())
}

fn check_glass(studio: &mut Studio, picture: &str) -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(std::env::var("XDG_CONFIG_HOME")?);
    let (wall, half) = (folder.join("wall.png"), SIZE.0 as usize / 2);
    let image = Image {
        pixels: (0..SIZE.0 as usize * SIZE.1 as usize)
            .map(|index| match index % (SIZE.0 as usize) < half {
                true => [BLUE[2], BLUE[1], BLUE[0], 255],
                false => [RED[2], RED[1], RED[0], 255],
            })
            .collect(),
        width: SIZE.0 as usize,
        height: SIZE.1 as usize,
    };
    pngs::write(File::create(&wall)?, &image, &[])?;
    let file = wallpaper::place().ok_or("no config folder")?;
    wallpaper::hang(&wall, (SIZE.0 as u32, SIZE.1 as u32), &file)?;
    let terminal = studio.state.space.elements().next().unwrap().clone();
    let mut horizon = Command::new("euphony-ui")
        .env("WAYLAND_DISPLAY", &studio.state.socket)
        .spawn()?;
    studio.state.launch("euphony-ui canvas material");
    studio.wait_for("Canvas opens on the page about glass", |state| {
        state.space.elements().count() == 2
    })?;
    studio.pause(Duration::from_millis(1500))?;
    let window = studio.state.active_window().unwrap();
    assert_ne!(window, terminal);
    let place = studio.rect(&window);
    assert!(place.loc.x < half as i32 && place.loc.x + place.size.w > half as i32);
    let floor = place.loc.y + place.size.h - 12;
    let left = (half as i32 - 60, floor);
    let right = (half as i32 + 60, floor);
    let apart =
        |[a, b]: [[u8; 4]; 2]| i32::from(b[0].abs_diff(a[0])) + i32::from(b[2].abs_diff(a[2]));
    studio.state.minimize(&terminal);
    studio.pause(Duration::from_millis(900))?;
    studio.state.focus(Some(window.clone()));
    studio.wait_for_stillness()?;
    assert_eq!(panes(studio), []);
    let solid = [studio.pixel(left)?, studio.pixel(right)?];
    assert!(apart(solid) < 4, "{solid:?}");
    println!("ok: nothing is made of glass until someone asks for it");
    studio.save(&format!("{picture}.solid.ppm"))?;

    let mut sides = Vec::new();
    for material in ["blur", "liquid"] {
        write_settings(&format!("material = {material}"))?;
        studio.pause(Duration::from_millis(90))?;
        studio.save(&format!("{picture}.{material}-soon.ppm"))?;
        studio.pause(Duration::from_millis(1200))?;
        assert!(panes(studio).len() >= 2);
        let seen = [studio.pixel(left)?, studio.pixel(right)?];
        assert!(apart(seen) > 40, "{seen:?}");
        studio.save(&format!("{picture}.{material}.ppm"))?;
        println!("ok: {material} lets the wallpaper through");
        let middle = studio.pixel((half as i32 + 3, floor))?;
        sides.push(apart([middle, seen[1]]));
        assert!(!studio.state.animating());
        studio.check_rest(&window)?;
    }
    assert!(sides[0] > sides[1] + 10, "{sides:?}");
    println!("ok: blur softens an edge that liquid keeps");

    let still = panes(studio);
    studio.run(20)?;
    assert_eq!(panes(studio), still);
    println!("ok: glass at rest is not drawn again");

    let title = place.loc.to_f64() + Point::from((400.0, -16.0));
    studio.drag(LEFT_BUTTON, title, (260.0, 120.0).into())?;
    studio.pause(Duration::from_millis(700))?;
    studio.save(&format!("{picture}.dragged.ppm"))?;

    write_settings("material = liquid\nsee-through = no")?;
    studio.pause(Duration::from_millis(1200))?;
    let place = studio.rect(&window);
    let inside = (
        place.loc.x + place.size.w - 30,
        place.loc.y + place.size.h - 30,
    );
    let kept = studio.pixel(inside)?;
    assert!(apart([kept, solid[0]]) < 6, "{kept:?} {solid:?}");
    studio.save(&format!("{picture}.kept.ppm"))?;
    println!("ok: the inside of a window can stay solid");

    for (place, wanted) in [("windows", 1), ("horizon", 1)] {
        write_settings(&format!("material = liquid\nglass-{place} = no"))?;
        studio.pause(Duration::from_millis(1200))?;
        studio.save(&format!("{picture}.no-{place}.ppm"))?;
        assert_eq!(panes(studio).len(), wanted, "{place}");
        let kept = studio.pixel(inside)?;
        assert_eq!(apart([kept, solid[0]]) < 6, place == "windows", "{kept:?}");
    }
    println!("ok: Horizon and windows are chosen apart");
    write_settings("material = liquid")?;
    studio.pause(Duration::from_millis(1200))?;
    assert_eq!(panes(studio).len(), 2);
    println!("ok: Horizon turns back to glass on its own");

    let notch = Point::from((f64::from(SIZE.0) / 2.0, 16.0));
    studio.state.move_pointer(notch, InputTime::now());
    studio.pause(Duration::from_millis(140))?;
    studio.save(&format!("{picture}.opening.ppm"))?;
    studio.pause(Duration::from_millis(1100))?;
    studio.save(&format!("{picture}.open.ppm"))?;
    let mut across = |reach: i32| -> Result<i32, Box<dyn Error>> {
        let middle = half as i32;
        Ok(apart([
            studio.pixel((middle - reach, 200))?,
            studio.pixel((middle + reach, 200))?,
        ]))
    };
    let (near, far) = (across(5)?, across(59)?);
    assert!(far > 100 && near * 2 < far, "{near} {far}");
    println!("ok: an open notch hides the edges behind it");
    studio.state.toggle_fill(
        smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Maximized,
    );
    studio.pause(Duration::from_millis(1200))?;
    studio.save(&format!("{picture}.open-large.ppm"))?;
    let side = half as i32 - OPEN_NOTCH / 2;
    let mut steps = Vec::new();
    for y in [4, 10, 16, 22, 27] {
        let mut row = Vec::new();
        for x in side - 24..side + 28 {
            row.push(studio.pixel((x, y))?);
        }
        steps.extend(row.windows(2).map(|pair| apart([pair[0], pair[1]])));
    }
    let crease = steps.into_iter().max().unwrap_or_default();
    assert!(crease < 12, "a crease of {crease}");
    println!("ok: the open notch and the bar are one piece of glass, {crease} at most");
    for material in ["solid", "blur", "liquid"] {
        write_settings(&format!("material = {material}"))?;
        studio.pause(Duration::from_millis(1200))?;
        studio.save(&format!("{picture}.corner-{material}.ppm"))?;
        for way in [-1, 1] {
            let edge = half as i32 + way * OPEN_NOTCH / 2;
            let edge = if way > 0 { edge } else { edge - 1 };
            let window = studio.pixel((edge + way * 12, 44))?;
            let flow = studio.pixel((edge + way * 2, 34))?;
            let beside = studio.pixel((edge + way * 2, 44))?;
            let (flow, beside) = (apart([flow, window]), apart([beside, window]));
            assert!(flow > 14 && beside < 6, "{material} {way}: {flow} {beside}");
        }
    }
    println!("ok: the notch flows out of the bar in every material");

    horizon.kill()?;
    horizon.wait()?;
    Ok(())
}

fn check_inlays(studio: &mut Studio) -> Result<(), Box<dyn Error>> {
    let desk = studio.state.space.elements().next().unwrap().clone();
    let folder = std::env::var("XDG_CONFIG_HOME")?;
    let (script, notes) = (format!("{folder}/inlay.py"), format!("{folder}/inlay"));
    std::fs::write(&script, include_str!("pretend_inlay.py"))?;
    let said = |who: &str| -> (i32, i32) {
        let text = std::fs::read_to_string(format!("{notes}{who}")).unwrap_or_default();
        let mut numbers = text.split(' ').map(|number| number.parse().unwrap_or(-1));
        (numbers.next().unwrap_or(-1), numbers.next().unwrap_or(-1))
    };
    let turn = |studio: &mut Studio, by: f64| -> Result<(), Box<dyn Error>> {
        for _ in 0..60 {
            let by = Point::from((by, 0.0));
            studio.state.nudge_pointer(by, by, InputTime::now());
            studio.step()?;
        }
        studio.pause(Duration::from_millis(200))
    };
    let press = |studio: &mut Studio, at: Point<i32, Logical>| -> Result<(), Box<dyn Error>> {
        studio.state.move_pointer(at.to_f64(), InputTime::now());
        studio.pause(Duration::from_millis(200))?;
        for state in [ButtonState::Pressed, ButtonState::Released] {
            studio
                .state
                .press_button(LEFT_BUTTON, state, InputTime::now());
        }
        studio.pause(Duration::from_millis(300))
    };
    studio.state.launch(&format!(
        "env DBUS_SESSION_BUS_ADDRESS=disabled: SDL_VIDEODRIVER=x11 python3 {script} {notes}"
    ));
    studio.wait_for("a game opens inside an editor", |state| {
        state
            .space
            .elements()
            .any(|window| inlay::typing(window).is_some())
    })?;
    studio.pause(Duration::from_millis(800))?;
    let editor = studio.state.active_window().unwrap();
    assert!(studio.state.x11.menus.is_empty());
    assert_eq!(studio.state.space.elements().count(), 2);
    let game_color = [48, 80, 112];
    let editor_color = [112, 32, 32];
    let color = |studio: &mut Studio, at: Point<i32, Logical>| -> Result<[u8; 3], Box<dyn Error>> {
        let [r, g, b, _] = studio.pixel((at.x, at.y))?;
        Ok([r, g, b])
    };
    let spots = |studio: &Studio| {
        let corner = studio.rect(&editor).loc;
        let (game, outside) = (Point::from((300, 230)), Point::from((40, 40)));
        (corner + game, corner + outside)
    };
    let (inside, outside) = spots(studio);
    assert_eq!(color(studio, inside)?, game_color);
    assert_eq!(color(studio, outside)?, editor_color);

    studio.tap(&[S]);
    studio.pause(Duration::from_millis(200))?;
    assert_eq!((said("").0, said(".game").0), (0, 1));
    println!("ok: a game inside an editor hears the keyboard when it opens");
    press(studio, outside)?;
    studio.tap(&[S]);
    studio.pause(Duration::from_millis(200))?;
    assert_eq!((said("").0, said(".game").0), (1, 1));
    turn(studio, 1.0)?;
    assert_ne!(studio.state.pointer_location(), outside.to_f64());
    press(studio, inside)?;
    studio.tap(&[S]);
    studio.pause(Duration::from_millis(200))?;
    assert_eq!((said("").0, said(".game").0), (1, 2));
    println!("ok: a click chooses between the editor and its game");

    let before = said(".game").1;
    turn(studio, 40.0)?;
    assert_eq!(studio.state.pointer_location(), inside.to_f64());
    let turned = said(".game").1 - before;
    assert!((2300..=2500).contains(&turned), "{turned}");
    println!("ok: a game inside an editor holds the pointer");

    let corner = studio.state.space.element_location(&editor).unwrap();
    let aside = corner + Point::from((-160, 70));
    studio.state.space.map_element(editor.clone(), aside, true);
    studio.state.redraw_all();
    studio.pause(Duration::from_millis(400))?;
    let (inside, outside) = spots(studio);
    assert_eq!(color(studio, inside)?, game_color);
    assert_eq!(color(studio, outside)?, editor_color);
    let game = inlay::typing(&editor).unwrap().0;
    let host = editor.x11_surface().unwrap().last_configure();
    assert_eq!(game.last_configure().loc - host.loc, Point::from((100, 80)));
    println!("ok: the game moves together with its editor");

    let place = studio.rect(&desk);
    studio.state.space.map_element(
        desk.clone(),
        inside - Point::from((place.size.w / 2, place.size.h / 2)),
        true,
    );
    studio.state.focus(Some(desk.clone()));
    studio.pause(Duration::from_millis(400))?;
    assert_ne!(color(studio, inside)?, game_color);
    println!("ok: another window covers the editor and its game");
    studio
        .state
        .space
        .map_element(desk.clone(), place.loc, false);

    studio.state.focus(Some(editor.clone()));
    studio.pause(Duration::from_millis(300))?;
    studio.tap(&[S]);
    studio.pause(Duration::from_millis(200))?;
    assert_eq!(said(".game").0, 3);
    studio.tap(&[LOGO, Q]);
    studio.wait_for("Super+Q closes the game", |_| {
        inlay::typing(&editor).is_none()
    })?;
    studio.pause(Duration::from_millis(400))?;
    assert_eq!(color(studio, inside)?, editor_color);
    assert_eq!(studio.state.active_window(), Some(editor.clone()));
    studio.tap(&[S]);
    studio.pause(Duration::from_millis(200))?;
    assert_eq!(said("").0, 2);
    println!("ok: the editor stays and gets the keyboard back");
    studio.tap(&[LOGO, Q]);
    studio.wait_for("the editor closes", |state| {
        state.space.elements().count() == 1
    })?;
    studio.state.focus(Some(desk));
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

fn open_signals() -> Result<usize, Box<dyn Error>> {
    let links = std::fs::read_dir("/proc/self/fd")?.flatten();
    let links = links.filter_map(|entry| std::fs::read_link(entry.path()).ok());
    Ok(links
        .filter(|link| link.to_string_lossy().contains("eventfd"))
        .count())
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
        state
            .arriving
            .iter()
            .chain(state.space.elements())
            .any(Window::is_x11)
    })?;
    let events = studio.state.x11.events.ok_or("nobody manages X11")?;
    studio.state.handle.disable(&events)?;
    studio.pause(Duration::from_millis(500))?;
    studio.state.handle.enable(&events)?;
    studio.wait_for("a window shows even if its picture came first", |state| {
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
        Self::open_for(gpu, Purpose::Desktop)
    }

    fn open_for(gpu: &str, purpose: Purpose) -> Result<Self, Box<dyn Error>> {
        let event_loop = EventLoop::try_new()?;
        let mut state = Euphony::new(&event_loop, "offscreen", purpose)?;
        let node = DrmNode::from_path(gpu)?;
        let device = File::options().read(true).write(true).open(gpu)?;
        let display = unsafe { EGLDisplay::new(GbmDevice::new(device)?)? };
        let mut renderer = unsafe { GlesRenderer::new(EGLContext::new(&display)?)? };
        let target = renderer.create_buffer(Fourcc::Abgr8888, Size::from(SIZE))?;
        let output = screen("offscreen");
        let global = output.create_global::<Euphony>(&state.display);
        state.space.map_output(&output, (0, 0));
        Ok(Self {
            event_loop,
            state,
            renderer,
            target,
            tracker: OutputDamageTracker::from_output(&output),
            output,
            global,
            gpu: node,
            photos: 0,
            pictures: false,
        })
    }

    fn watch(&mut self, output: &Output) {
        self.output = output.clone();
        self.tracker = OutputDamageTracker::from_output(output);
    }

    fn step(&mut self) -> Result<(), Box<dyn Error>> {
        self.draw(STEP).map(drop)
    }

    fn draw(&mut self, patience: Duration) -> Result<Option<SyncPoint>, Box<dyn Error>> {
        self.event_loop.dispatch(patience, &mut self.state)?;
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
        let drawn =
            self.tracker
                .render_output(&mut self.renderer, &mut frame, 1, &elements, backdrop())?;
        let work = drawn.damage.is_some().then_some(drawn.sync);
        self.state.notice_login(&self.output);
        if work.is_some() {
            self.state.screen_painted(&self.output);
        }
        self.state.send_frames(&self.output);
        self.state.roll_film(&mut self.renderer);
        self.state.after_events();
        Ok(work)
    }

    fn drawn(&mut self, window: &Window) -> Option<CommitCounter> {
        let id = Id::from_wayland_resource(&surface_of(window)?);
        let scene = self.state.scene();
        let elements: Vec<Element<GlesRenderer>> = scene.elements(&mut self.renderer, &self.output);
        let element = elements.iter().find(|element| *element.id() == id)?;
        Some(element.current_commit())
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

    fn go_through(&mut self, gate: Gate, picture: &str) -> Result<(), Box<dyn Error>> {
        let width = SIZE.0 as f32;
        let notch = Point::from((f64::from(width) / 2.0, 16.0));
        self.state.move_pointer(notch, InputTime::now());
        self.pause(Duration::from_millis(1100))?;
        self.save(picture)?;
        let [x, y, across, down] = gate.frame(width / 2.0).map(f64::from);
        self.click((x + across / 2.0, y + down / 2.0).into())
    }

    fn roll(&mut self, turns: &[f64]) -> Result<(), Box<dyn Error>> {
        for way in turns {
            self.state.handle_input(InputEvent::<Mouse>::PointerAxis {
                event: Notch(AxisSource::Wheel, *way),
            });
            self.pause(Duration::from_millis(700))?;
        }
        Ok(())
    }

    fn check_rest(&mut self, window: &Window) -> Result<(), Box<dyn Error>> {
        let program = process_of(&self.state, window)?;
        let worked = || -> Result<String, Box<dyn Error>> {
            let stat = std::fs::read_to_string(format!("/proc/{program}/schedstat"))?;
            Ok(stat.split(' ').next().unwrap_or_default().to_owned())
        };
        self.pause(Duration::from_millis(1500))?;
        let before = worked()?;
        self.pause(Duration::from_millis(1500))?;
        assert_eq!(worked()?, before);
        let rollup = std::fs::read_to_string(format!("/proc/{program}/smaps_rollup"))?;
        let share = rollup.lines().find(|line| line.starts_with("Pss:"));
        println!(
            "ok: at rest it uses no processor time, {}",
            share.unwrap_or_default()
        );
        Ok(())
    }

    fn lift(&mut self, at: Point<f64, Logical>) -> Result<(), Box<dyn Error>> {
        self.state.move_pointer(at, InputTime::now());
        self.run(3)?;
        let now = InputTime::now();
        self.state
            .press_button(LEFT_BUTTON, ButtonState::Pressed, now);
        self.run(4)
    }

    fn carry(
        &mut self,
        from: Point<f64, Logical>,
        to: Point<f64, Logical>,
    ) -> Result<(), Box<dyn Error>> {
        for step in 1..=40 {
            let share = f64::from(step) / 40.0;
            let at = from + (to - from).upscale(share);
            self.state.move_pointer(at, InputTime::now());
            self.pause_paced(Duration::from_millis(7))?;
        }
        Ok(())
    }

    fn let_go(&mut self) {
        let now = InputTime::now();
        self.state
            .press_button(LEFT_BUTTON, ButtonState::Released, now);
    }

    fn click(&mut self, at: Point<f64, Logical>) -> Result<(), Box<dyn Error>> {
        self.press(at, LEFT_BUTTON)
    }

    fn press(&mut self, at: Point<f64, Logical>, button: u32) -> Result<(), Box<dyn Error>> {
        self.state.move_pointer(at, InputTime::now());
        self.run(3)?;
        for state in [ButtonState::Pressed, ButtonState::Released] {
            self.state.press_button(button, state, InputTime::now());
        }
        self.run(4)
    }

    fn key(&mut self, key: u32, state: KeyState) {
        self.state
            .press_key((key + 8).into(), state, InputTime::now());
    }

    fn scroll(&mut self, turned: i32) {
        let pointer = self.state.seat.get_pointer().unwrap();
        let frame = smithay::input::pointer::AxisFrame::new(InputTime::now())
            .source(AxisSource::Wheel)
            .v120(Axis::Vertical, turned)
            .value(Axis::Vertical, f64::from(turned) / 8.0);
        pointer.axis(&mut self.state, frame);
        pointer.frame(&mut self.state);
    }

    fn pause_paced(&mut self, time: Duration) -> Result<(), Box<dyn Error>> {
        let begun = Instant::now();
        while begun.elapsed() < time {
            let started = Instant::now();
            self.step()?;
            std::thread::sleep(Duration::from_micros(6944).saturating_sub(started.elapsed()));
        }
        Ok(())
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

    fn settled_soon(&mut self, spot: (i32, i32)) -> Result<[u8; 4], Box<dyn Error>> {
        self.pause(Duration::from_millis(120))?;
        self.pixel(spot)
    }

    fn settled(&mut self, spot: (i32, i32)) -> Result<[u8; 4], Box<dyn Error>> {
        self.pause(Duration::from_millis(1500))?;
        let begun = Instant::now();
        let mut seen = self.pixel(spot)?;
        while begun.elapsed() < PATIENCE {
            self.pause(Duration::from_millis(300))?;
            let now = self.pixel(spot)?;
            if std::mem::replace(&mut seen, now) == now {
                return Ok(now);
            }
        }
        Err("the blur never ends".into())
    }

    fn wait_for_stillness(&mut self) -> Result<(), Box<dyn Error>> {
        let begun = Instant::now();
        let mut seen = self.colors()?;
        while begun.elapsed() < PATIENCE {
            self.pause(Duration::from_millis(500))?;
            let now = self.colors()?;
            if now == seen {
                return Ok(());
            }
            seen = now;
        }
        Err("the picture never came to rest".into())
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
                let seconds = begun.elapsed().as_secs_f32();
                let late = if seconds > 1.0 {
                    format!(", after {seconds:.1} s")
                } else {
                    String::new()
                };
                println!("ok: {what}{late}");
                return Ok(());
            }
        }
        Err(format!("never happened: {what}").into())
    }

    fn shows(
        &mut self,
        what: &str,
        at: Point<f64, Logical>,
        color: [u8; 3],
    ) -> Result<(), Box<dyn Error>> {
        let at = (at.x as i32, at.y as i32);
        let begun = Instant::now();
        let mut seen = [0; 4];
        while begun.elapsed() < PATIENCE {
            self.step()?;
            seen = self.pixel(at)?;
            if seen
                .iter()
                .zip(color)
                .all(|(is, meant)| is.abs_diff(meant) < 4)
            {
                println!("ok: {what}");
                return Ok(());
            }
        }
        Err(format!("never happened: {what}, the pixel is {seen:?}").into())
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

    fn colors(&mut self) -> Result<Vec<u8>, Box<dyn Error>> {
        let frame = self.renderer.bind(&mut self.target)?;
        let mapping = self.renderer.copy_framebuffer(
            &frame,
            Rectangle::from_size(Size::from(SIZE)),
            Fourcc::Abgr8888,
        )?;
        let pixels = self.renderer.map_texture(&mapping)?.as_chunks::<4>().0;
        Ok(pixels
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect())
    }

    fn save(&mut self, path: &str) -> Result<(), Box<dyn Error>> {
        if !self.pictures {
            return Ok(());
        }
        let colors = self.colors()?;
        let mut file = File::create(path)?;
        writeln!(file, "P6 {} {} 255", SIZE.0, SIZE.1)?;
        file.write_all(&colors)?;
        println!("ok: picture saved to {path}");
        Ok(())
    }
}
