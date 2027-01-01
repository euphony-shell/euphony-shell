use std::time::Duration;

pub const TERMINAL: &str = "euphony-core || foot";
pub const SPARE_TERMINAL: &str = "foot";
pub const BROWSER: &str = concat!(
    "(xdg-settings get default-web-browser | ",
    "grep -qiFf \"${XDG_CONFIG_HOME:-$HOME/.config}/euphony/own-buttons\" ",
    "&& DCONF_PROFILE=$DCONF_PROFILE-own; xdg-open http://)"
);
pub const COMPONENTS: &str = "euphony-ui";
pub const LAUNCHER: &str = "euphony-ui orbit";
pub const CAMERA: &str = "euphony-ui momento";
pub const FILM_CAMERA: &str = "euphony-ui momento film";
pub const FOLLOW_MODE: &str = "euphony-ui mode";
pub const SLEEP: &str = "euphony-ui sleep";
pub const LAUNCHER_PATIENCE: Duration = Duration::from_secs(2);
pub const TRUSTED_PROGRAMS: [&str; 3] = ["euphony-ui", "euphony-share", "euphony-core"];
pub const INSTALLED: &str = "EUPHONY_INSTALLED";
pub const UNTRUSTED_CLIENTS: usize = 256;
pub const UNTRUSTED_CALLERS: usize = 4;
pub const TYPING_PAUSE: Duration = Duration::from_millis(600);
pub const SHORTCUTS: &str = "euphony-ui symmetry shortcuts";
pub const START_APP: &str = "euphony-ui start \"$0\" &";
pub const START_COMMAND: &str = "sh -c \"$0\" &";
pub const LOCK_INPUT: &str = "inputlockctl lock";
pub const SCREENS_LEFT_TO_RIGHT: [&str; 2] = ["HDMI-A-1", "eDP-1"];

pub const LEVEL_REPEAT_RATE: u32 = 12;
pub const KEY_OPTIONS: &str = "lv3:ralt_switch,compose:rctrl";
pub const PLAY: &str = "playerctl play-pause";
pub const PLAY_NEXT: &str = "playerctl next";
pub const PLAY_PREVIOUS: &str = "playerctl previous";
pub const PICTURE_KIND: &str = "image/png";
pub const WHEEL_STEP: f64 = 15.0;

pub const RETRY_FIRST: Duration = Duration::from_millis(50);
pub const RETRY_LIMIT: u32 = 6;
pub const RESET_AFTER: u32 = 2;
pub const STUCK_AFTER: Duration = Duration::from_secs(1);
pub const LOST_AFTER: Duration = Duration::from_secs(5);
pub const LOST_CHECK: Duration = Duration::from_millis(100);
pub const LOST_CHECKS: u32 = 3;
pub const LATE_FRAME: Duration = Duration::from_millis(250);
pub const SLOW_FRAME: Duration = Duration::from_millis(20);
pub const UNSEEN_AT_ONCE: usize = 4;
pub const SHARED_WIDTH_STEP: u32 = 128;
pub const DRIVER_RECORD: &str = "__GL_4718a5";

pub const MOTION_SPEED: f64 = 22.0;
pub const MOTION_PATIENCE: Duration = Duration::from_secs(1);
pub const RESTORED_SHARE: f64 = 0.7;
pub const DRAG_THRESHOLD: f64 = 6.0;
pub const SMALLEST_WINDOW: i32 = 80;

pub const SNAP_GAP: i32 = 8;
pub const SNAP_REACH: f64 = 32.0;
pub const SNAP_TOP_REACH: f64 = 22.0;

pub const FLIGHT_SECONDS: f64 = 0.72;
pub const NOTCH_DEPTH: f64 = 16.0;
pub const STAR_SIZE: f64 = 120.0;
pub const STAR_SPEED: f64 = 1400.0;
pub const LOOP_REACH: f64 = 120.0;
pub const WHIRL_REACH: f64 = 72.0;
pub const WEAVE_REACH: f64 = 130.0;
pub const ROUTE_EDGE: f64 = 24.0;
pub const LOCK_ROUTE: f64 = 1300.0;
pub const LOCK_STAGGER: Duration = Duration::from_millis(45);
pub const LOCK_FLIGHTS: usize = 6;
pub const LOCK_LAUNCHED: f64 = 0.42;
pub const TRAIL_LENGTH: usize = 12;
pub const TRAIL_SPACING: f64 = 0.013;
pub const WAVE_COUNT: usize = 2;
pub const WAVE_DELAY: f64 = 0.1;
pub const WAVE_SECONDS: f64 = 0.75;
pub const WAVE_SIZE: f64 = 760.0;

pub const TITLE_HEIGHT: i32 = 32;
pub const TITLE_LEFT: f32 = 14.0;
pub const LABEL_WIDTH: i32 = 560;
pub const TITLE_TWICE: Duration = Duration::from_millis(400);
pub const GRIP: f64 = 7.0;

pub const PARALLAX_DELAY: Duration = Duration::from_millis(90);
pub const PARALLAX_DIM: f64 = 0.72;
pub const PARALLAX_FRONT: f64 = 0.56;
pub const PARALLAX_SMALLEST: f64 = 0.2;
pub const PARALLAX_MARGIN: f64 = 24.0;
pub const PARALLAX_NEAR: f64 = 1.6;
pub const PARALLAX_REACH: (f64, f64) = (0.34, 0.3);

pub const LINE_WIDTH: f64 = 1.0;
pub const LINE_ACTIVE: f32 = 0.3;
pub const LINE_IDLE: f32 = 0.14;
pub const GLASS_LEVELS: usize = 4;
pub const GLASS_SHAPES: usize = 4;
pub const GLASS_PANES: usize = 16;
pub const GLASS_STEP: i32 = 64;
pub const GLASS_EDGE: f64 = 24.0;
pub const GLASS_REACH: (f32, f32) = (0.35, 1.5);
pub const GLASS_FROST: (f64, f64) = (60.0, 180.0);
pub const DOOR_SCALE: f64 = 0.93;
pub const SNAP_STRENGTH: f32 = 0.22;

pub const INLAY_TRAIL: usize = 32;
pub const X11_REST: Duration = Duration::from_secs(5);
pub const X11_START: Duration = Duration::from_secs(20);
pub const X11_SHORT_LIFE: Duration = Duration::from_secs(3);
pub const X11_FAILURES: u32 = 3;

pub const LOGIN_CRASHES: usize = 2;
pub const DRESS_LOGIN: &str = "euphony-ui login dress";
pub const DRESS_DELAY: Duration = Duration::from_secs(2);
pub const RETURN_DELAY: Duration = Duration::from_millis(250);
pub const CRASHES_ALLOWED: usize = 3;
pub const LONGEST_LOG: u64 = 20_000_000;
pub const CRASH_MEMORY: Duration = Duration::from_secs(60);
pub const CLOSE_PATIENCE: Duration = Duration::from_secs(2);
pub const PANEL_PATIENCE: Duration = Duration::from_secs(1);

pub const LOG_PATIENCE: Duration = Duration::from_millis(500);
pub const APPLICATION_RANK: i32 = 0;
pub const APPLICATION_SACRIFICE: &[u8] = b"300";
pub const ANCHOR_EVERY: Duration = Duration::from_secs(30);

pub const HEALTHY_AFTER: Duration = Duration::from_secs(5 * 60);
pub const HEALTH_MARK: &str = "EUPHONY_HEALTH_MARK";

pub const CURTAIN: Duration = Duration::from_millis(500);
pub const NIGHT_FALL: Duration = Duration::from_millis(1500);
pub const NIGHT_LIFT: Duration = Duration::from_millis(400);
pub const NIGHT_STEP: Duration = Duration::from_millis(34);
pub const SWAY_MEMORY: Duration = Duration::from_secs(1);
pub const SWAY_STEP: Duration = Duration::from_millis(34);
pub const LOCK_SINK: (f64, f64) = (0.06, 26.0);
pub const WALLPAPER_SECONDS: f32 = 0.6;
pub const LOCK_STATE: &str = "EUPHONY_LOCK_STATE";
pub const LOCKER: &str = "swaylock";
pub const OWN_LOCK_CRASHES: usize = 2;
pub const LOCK_PATIENCE: Duration = Duration::from_millis(2200);
pub const LOCKER_RETRY: Duration = Duration::from_secs(5);
pub const LOCK_FONT: &str = "Inter";
pub const SHARE_SESSION: &str = "systemctl --user import-environment \
    WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE DCONF_PROFILE \
    XDG_DESKTOP_PORTAL_DIR";
