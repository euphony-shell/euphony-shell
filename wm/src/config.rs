use std::time::Duration;

pub const TERMINAL: &str = "foot";
pub const SCREENS_LEFT_TO_RIGHT: [&str; 2] = ["HDMI-A-1", "eDP-1"];

pub const BACKGROUND: [f32; 4] = [0.055, 0.05, 0.075, 1.0];

pub const KEY_REPEAT_DELAY: i32 = 300;
pub const KEY_REPEAT_RATE: i32 = 35;
pub const WHEEL_STEP: f64 = 15.0;

pub const RETRY_FIRST: Duration = Duration::from_millis(50);
pub const RETRY_LIMIT: u32 = 6;
pub const RESET_AFTER: u32 = 2;
pub const STUCK_AFTER: Duration = Duration::from_secs(1);
pub const SLOW_FRAME: Duration = Duration::from_millis(20);
pub const SHARED_WIDTH_STEP: u32 = 128;
