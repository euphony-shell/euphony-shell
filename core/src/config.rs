use std::time::Duration;

pub const HISTORY_LINES: usize = 10_000;
pub const READ_ROOM: usize = 256 << 10;
pub const MOST_PASTED: usize = 16 << 20;

pub const FONT_SIZE: f32 = 13.0;
pub const FONT_SIZES: (f32, f32) = (7.0, 40.0);
pub const MARGIN: f32 = 10.0;
pub const WHEEL_ROWS: f32 = 3.0;
pub const PULL_SPEED: f32 = 12.0;

pub const HELD_AT_MOST: f32 = 0.2;
pub const SIZE_TOLD_AFTER: f32 = 0.06;
pub const TWICE_WITHIN: Duration = Duration::from_millis(400);
pub const BELL_SECONDS: (f32, f32) = (0.07, 0.22);
pub const BELL_SHARE: f32 = 0.09;

pub const BAR_WIDTH: f32 = 4.0;
pub const BAR_LEAST: f32 = 28.0;
pub const FIND_CARD: (f32, f32) = (330.0, 44.0);
pub const FIND_AT_ONCE: Duration = Duration::from_millis(2);
pub const FIND_GAP: f32 = 10.0;

pub const LONG_COMMAND: Duration = Duration::from_secs(10);

pub const LEAST_CONTRAST: f32 = 4.5;
pub const FAINT_SHARE: f32 = 0.45;
pub const CHOSEN_SHARE: f32 = 0.34;
pub const FOUND_SHARE: f32 = 0.24;
pub const GREYS: [f32; 4] = [0.16, 0.8, 0.45, 1.0];
pub const HUES: [[u8; 3]; 6] = [
    [237, 119, 121],
    [138, 197, 134],
    [223, 185, 108],
    [123, 166, 233],
    [194, 146, 223],
    [113, 192, 200],
];
pub const BRIGHTER: f32 = 0.06;
pub const LIVELY: (f32, f32) = (0.4, 1.6);
pub const USUAL_LIVELY: u8 = 50;

pub const SETTINGS_FILE: &str = "euphony/core";
pub const WINDOW: (u32, u32) = (980, 620);
pub const LEAST_WINDOW: (u32, u32) = (240, 120);
pub const LARGEST_WINDOW: (u32, u32) = (7680, 4320);
pub const PANEL_WIDTH: f32 = 340.0;

pub const DELIMITERS: &str = ",│`|:\"'()[]{}<>";
