use std::time::Duration;

pub const TERMINAL: &str = "foot";
pub const BROWSER: &str = "xdg-open http://";
pub const COMPONENTS: &str = "euphony-ui";
pub const LAUNCHER: &str = "euphony-ui orbit";
pub const LAUNCHER_PATIENCE: Duration = Duration::from_secs(2);
pub const TRUSTED_PROGRAM: &str = "euphony-ui";
pub const LOCK_INPUT: &str = "inputlockctl lock";
pub const SCREENS_LEFT_TO_RIGHT: [&str; 2] = ["HDMI-A-1", "eDP-1"];

pub const BACKGROUND: [f32; 4] = [0.055, 0.05, 0.075, 1.0];

pub const KEY_REPEAT_DELAY: i32 = 600;
pub const KEY_REPEAT_RATE: i32 = 25;
pub const KEY_OPTIONS: &str = "lv3:ralt_switch,compose:rctrl";
pub const POINTER_SPEED: f64 = -0.103;
pub const WHEEL_STEP: f64 = 15.0;

pub const RETRY_FIRST: Duration = Duration::from_millis(50);
pub const RETRY_LIMIT: u32 = 6;
pub const RESET_AFTER: u32 = 2;
pub const STUCK_AFTER: Duration = Duration::from_secs(1);
pub const SLOW_FRAME: Duration = Duration::from_millis(20);
pub const SHARED_WIDTH_STEP: u32 = 128;

pub const MOTION_SPEED: f64 = 22.0;
pub const MOTION_PATIENCE: Duration = Duration::from_secs(1);
pub const RESTORED_SHARE: f64 = 0.7;
pub const DRAG_THRESHOLD: f64 = 6.0;
pub const SMALLEST_WINDOW: i32 = 80;

pub const SNAP_GAP: i32 = 8;
pub const SNAP_REACH: f64 = 32.0;
pub const SNAP_TOP_REACH: f64 = 22.0;
pub const SNAP_TINT: [f32; 4] = [0.185, 0.139, 0.2, 0.22];

pub const FLIGHT_SECONDS: f64 = 0.72;
pub const NOTCH_DEPTH: f64 = 16.0;
pub const STAR_SIZE: f64 = 120.0;
pub const STAR_COLOR: [f32; 3] = [0.84, 0.63, 0.92];
pub const TRAIL_LENGTH: usize = 12;
pub const TRAIL_SPACING: f64 = 0.013;
pub const WAVE_COUNT: usize = 2;
pub const WAVE_DELAY: f64 = 0.1;
pub const WAVE_SECONDS: f64 = 0.75;
pub const WAVE_SIZE: f64 = 760.0;
