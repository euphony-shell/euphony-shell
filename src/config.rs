use std::time::Duration;

pub const SURFACE_HEIGHT: u32 = 332;

pub struct Shape {
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub ear: f32,
}

pub const COLLAPSED: Shape = Shape {
    width: 148.0,
    height: 32.0,
    radius: 14.0,
    ear: 8.0,
};

pub const EXPANDED: Shape = Shape {
    width: 560.0,
    height: 312.0,
    radius: 30.0,
    ear: 14.0,
};

pub const SPRING_STIFFNESS: f32 = 380.0;
pub const SPRING_DAMPING: f32 = 33.0;
pub const MAX_FRAME_STEP: f32 = 1.0 / 30.0;
pub const SWELL: (f32, f32) = (30.0, 10.0);
pub const SWELL_PUSH: f32 = 42.0;
pub const CHOOSING_WIDTH: f32 = 520.0;
pub const DOT_STEP: f32 = 9.0;
pub const DOTS_AWAY: f32 = 32.0;
pub const DESKS_VISIBLE: usize = 5;
pub const DOT_RADIUS: f32 = 2.5;
pub const DOTS_VISIBLE: usize = 3;
pub const LEAVE_DELAY: Duration = Duration::from_millis(350);

pub type Rgba = [u8; 4];

pub const USER_FONTS: [&str; 2] = [
    ".local/share/fonts/Inter/Inter_18pt-Medium.ttf",
    ".local/share/fonts/Inter/Inter_18pt-SemiBold.ttf",
];
pub const FALLBACK_FONT: &str = "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf";

pub const FAVORITES_FILE: &str = "euphony/favorites";
pub const THEME_FILE: &str = "euphony/theme";
pub const OWN_BUTTONS_FILE: &str = "euphony/own-buttons";
pub const DEFAULT_FAVORITES: [&str; 12] = [
    "firefox",
    "com.system76.CosmicTerm",
    "com.system76.CosmicFiles",
    "com.microsoft.VSCode",
    "godot",
    "Aseprite",
    "krita",
    "blender",
    "discord",
    "org.telegram.desktop",
    "steam",
    "com.obsproject.Studio",
];

pub const PLANETS: [Rgba; 6] = [
    [214, 160, 235, 255],
    [150, 180, 250, 255],
    [140, 215, 205, 255],
    [245, 190, 150, 255],
    [240, 150, 175, 255],
    [225, 215, 150, 255],
];

pub struct Ring {
    pub width: f32,
    pub height: f32,
    pub capacity: usize,
    pub seconds: f32,
}

pub const RINGS: [Ring; 3] = [
    Ring {
        width: 0.15,
        height: 0.175,
        capacity: 6,
        seconds: 95.0,
    },
    Ring {
        width: 0.265,
        height: 0.295,
        capacity: 12,
        seconds: 140.0,
    },
    Ring {
        width: 0.38,
        height: 0.41,
        capacity: 16,
        seconds: 200.0,
    },
];
pub const OPEN_SECONDS: f32 = 1.3;
pub const CLOSE_SECONDS: f32 = 0.5;
pub const VEIL_SECONDS: f32 = 0.3;
pub const SWIRL: f32 = 1.1;
pub const DRIFT_FRAME: f32 = 1.0 / 75.0;
pub const RUNNING_RADIUS: f32 = 33.0;
pub const IDLE_RADIUS: f32 = 28.0;
pub const STARS: u32 = 90;
pub const TRACK_GAP: f32 = 17.0;
pub const TRACK_OPACITY: f32 = 0.16;
pub const ICON_PIXELS: u32 = 96;
pub const ICON_SHARE: f32 = 0.96;
pub const ICON_FADE: f32 = 0.25;
pub const IDLE_STRENGTH: f32 = 0.82;
pub const RESULT_ICON: f32 = 22.0;

pub const SEARCH_WIDTH: f32 = 340.0;
pub const SEARCH_HEIGHT: f32 = 46.0;
pub const RESULT_HEIGHT: f32 = 38.0;
pub const MAX_RESULTS: usize = 6;
pub const SEARCH_MARGIN: f32 = 24.0;

pub const PREVIEW_LIMIT: (f32, f32) = (400.0, 250.0);
pub const PREVIEW_PADDING: f32 = 6.0;
pub const PREVIEW_RADIUS: f32 = 10.0;
pub const PREVIEW_GAP: f32 = 26.0;
pub const CARD_STEP: f32 = 15.0;
pub const CARD_SHRINK: f32 = 0.05;
pub const CARD_PACE: f32 = 0.45;
pub const CARD_TUG: f32 = 0.16;
pub const CARD_HOLD: f32 = 0.18;
pub const CARDS_VISIBLE: f32 = 3.0;
pub const SCROLL_STEP: f32 = 45.0;

pub const TITLE_LEFT: f32 = 18.0;
pub const BUTTON_RADIUS: f32 = 6.5;
pub const BUTTON_EDGE: f32 = 20.0;
pub const BUTTON_GAP: f32 = 24.0;
pub const BUTTON_SHADES: [f32; 3] = [0.62, 0.34, 0.0];
pub const BUTTON_ASLEEP: f32 = 0.7;

pub const KNOB_TOP: f32 = 214.0;
pub const KNOB_WIDTH: f32 = 238.0;
pub const KNOB_HEIGHT: f32 = 34.0;
pub const DIMMEST: u32 = 5;
