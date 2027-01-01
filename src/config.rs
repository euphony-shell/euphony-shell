use std::{ops::RangeInclusive, time::Duration};

pub const SURFACE_HEIGHT: u32 = 370;
pub const NOTCH: &str = "euphony-notch";
pub const NOTCH_IN_FILMS: &str = "euphony-notch-in-films";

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
    height: 350.0,
    radius: 30.0,
    ear: 14.0,
};

pub const SPRING_STIFFNESS: f32 = 380.0;
pub const SPRING_DAMPING: f32 = 33.0;
pub const SWAY_GLIDE: (f32, f32) = (0.9, 1.0);
pub const SWAY_REACH: (f32, f32) = (10.0, 7.0);
pub const SWAY_ZOOM: f32 = 1.02;
pub const MAX_FRAME_STEP: f32 = 1.0 / 30.0;
pub const SWELL: (f32, f32) = (30.0, 10.0);
pub const SWELL_PUSH: f32 = 42.0;
pub const CHOOSING_WIDTH: f32 = 520.0;
pub const DOT_STEP: f32 = 9.0;
pub const DOTS_AWAY: f32 = 32.0;
pub const DOTS_AWAY_FROM_HALF: f32 = 44.0;
pub const DESKS_VISIBLE: usize = 5;
pub const DOT_RADIUS: f32 = 2.5;
pub const DOTS_VISIBLE: usize = 3;
pub const HOVER_DELAY: Duration = Duration::from_millis(200);
pub const HOVER_GRACE: Duration = Duration::from_millis(600);
pub const LEAVE_DELAY: Duration = Duration::from_millis(350);

pub type Rgba = [u8; 4];

pub const USER_FONTS: [&str; 2] = [
    ".local/share/fonts/Inter/Inter_18pt-Medium.ttf",
    ".local/share/fonts/Inter/Inter_18pt-SemiBold.ttf",
];
pub const FALLBACK_FONT: &str = "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf";

pub type SpareFont = (&'static str, &'static [(char, char)]);

pub const MONO_FONTS: [&[&str]; 2] = [
    &[
        ".local/share/fonts/JetBrainsMonoNerdFontMono-Regular.ttf",
        ".local/share/fonts/JetBrainsMonoNerdFontMono-Bold.ttf",
        ".local/share/fonts/JetBrainsMonoNerdFontMono-Italic.ttf",
        ".local/share/fonts/JetBrainsMonoNerdFontMono-BoldItalic.ttf",
    ],
    &[
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Oblique.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-BoldOblique.ttf",
    ],
];
pub const SPARE_FONTS: [SpareFont; 11] = [
    (
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        &[
            ('\u{1100}', '\u{11ff}'),
            ('\u{2e80}', '\u{9fff}'),
            ('\u{ac00}', '\u{d7ff}'),
            ('\u{f900}', '\u{faff}'),
            ('\u{ff00}', '\u{ffef}'),
            ('\u{20000}', '\u{3ffff}'),
        ],
    ),
    (
        "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
        &[('\u{2600}', '\u{27bf}'), ('\u{1f000}', '\u{1faff}')],
    ),
    (
        "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
        &[('\u{2190}', '\u{2bff}'), ('\u{1f000}', '\u{1fbff}')],
    ),
    (
        "/usr/share/fonts/truetype/noto/NotoSansSymbols-Regular.ttf",
        &[('\u{2100}', '\u{2bff}'), ('\u{1f100}', '\u{1f1ff}')],
    ),
    (
        "/usr/share/fonts/truetype/noto/NotoSansMath-Regular.ttf",
        &[('\u{2100}', '\u{2bff}'), ('\u{1d400}', '\u{1d7ff}')],
    ),
    (
        "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
        &[('\u{600}', '\u{8ff}'), ('\u{fb50}', '\u{feff}')],
    ),
    (
        "/usr/share/fonts/truetype/noto/NotoSansHebrew-Regular.ttf",
        &[('\u{590}', '\u{5ff}'), ('\u{fb1d}', '\u{fb4f}')],
    ),
    (
        "/usr/share/fonts/truetype/noto/NotoSansThai-Regular.ttf",
        &[('\u{e00}', '\u{e7f}')],
    ),
    (
        "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
        &[('\u{900}', '\u{97f}')],
    ),
    (
        "/usr/share/fonts/truetype/noto/NotoSansJavanese-Regular.ttf",
        &[('\u{a980}', '\u{a9df}')],
    ),
    (
        FALLBACK_FONT,
        &[('\u{80}', '\u{2fff}'), ('\u{a640}', '\u{ab6f}')],
    ),
];

pub const FAVORITES_FILE: &str = "euphony/favorites";
pub const THEME_FILE: &str = "euphony/theme";
pub const WALL_TILE: (u32, u32) = (320, 192);
pub const STYLE_FILE: &str = "euphony/style";
pub const NOTCH_EDGE: f32 = 28.0;
pub const PACES: RangeInclusive<u8> = 50..=200;
pub const USUAL_PACE: u8 = 100;
pub const WALLPAPER_FILE: &str = "euphony/wallpaper";
pub const LOCK_WALLPAPER_FILE: &str = "euphony/wallpaper-lock";
pub const PROFILE_FOLDER: &str = "euphony/profile";
pub const FACE_SIDE: u32 = 256;
pub const LONGEST_NAME: usize = 64;
pub const WALLS_KEPT: &str = "wallpapers";
pub const WALLPAPER_LEAST: (u32, u32) = (1920, 1080);
pub const WALLPAPER_LARGEST: (u32, u32) = (3840, 2160);
pub const LOOKS_FOLDER: &str = "euphony/themes";
pub const OPACITIES: RangeInclusive<u8> = 30..=100;
pub const CORNERS: RangeInclusive<u8> = 0..=24;
pub const SHARES: RangeInclusive<u8> = 0..=100;
pub const LEAST_CONTRAST: f32 = 2.0;
pub const OWN_BUTTONS_FILE: &str = "euphony/own-buttons";
pub const SETTINGS_FILE: &str = "euphony/settings";
pub const SHORTCUTS_FILE: &str = "euphony/shortcuts";
pub const SHARER: &str = "euphony-share";
pub const HOLD_PROGRAM: &str = "inputlockctl";
pub const SHORTCUTS_EACH: usize = 2;
pub const OWN_SHORTCUTS: usize = 40;
pub const DEFAULT_FAVORITES: [&str; 12] = [
    "firefox",
    "com.system76.CosmicTerm",
    "euphony-index",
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

pub const GUESTS_FILE: &str = "euphony-session/guests";
pub const FOUND_MODE_FILE: &str = "euphony-session/mode";
pub const REPLACED: [(&str, &str); 2] = [
    ("COSMIC", "com.system76.CosmicFiles"),
    ("COSMIC", "com.system76.CosmicScreenshot"),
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
pub const ICON_SETS: [&str; 2] = [
    "icons/WhiteSur/apps/scalable",
    "icons/MacTahoe/apps/scalable",
];
pub const OWN_ICONS: &str = "euphony-";
pub const ICON_CONTRAST: f32 = 3.0;
pub const NO_ICON: &str = "application-default-icon";
pub const ICON_PIXELS: u32 = 96;
pub const ICON_FILE_BYTES: u64 = 8 << 20;
pub const ICON_SOURCE_SIDE: u32 = 4096;
pub const ICON_SHARE: f32 = 0.96;
pub const ICON_FADE: f32 = 0.25;
pub const IDLE_STRENGTH: f32 = 0.82;
pub const RESULT_ICON: f32 = 22.0;
pub const RESULT_CHOSEN: f32 = 0.13;
pub const VEIL_STRENGTH: f32 = 0.9;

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

pub const GATES: [(f32, f32, f32); 2] = [(32.0, 16.0, 98.0), (138.0, 16.0, 84.0)];
pub const GATE_HEIGHT: f32 = 26.0;
pub const KNOB_TOP: f32 = 214.0;
pub const KNOB_WIDTH: f32 = 238.0;
pub const KNOB_HEIGHT: f32 = 34.0;
pub const POWER_TOP: f32 = 302.0;
pub const POWER_HEIGHT: f32 = 30.0;
pub const SURE_SECONDS: Duration = Duration::from_secs(3);
pub const DIMMEST: u32 = 5;

pub const NOTE_WIDTH: f32 = 430.0;
pub const NOTE_ICON: f32 = 40.0;
pub const NOTE_LINES: usize = 2;
pub const NOTE_RADIUS: f32 = 24.0;
pub const NOTE_SECONDS: Duration = Duration::from_secs(5);
pub const NOTE_SHORTEST: Duration = Duration::from_secs(3);
pub const NOTE_LONGEST: Duration = Duration::from_secs(12);
pub const NOTE_LINGER: Duration = Duration::from_secs(2);
pub const NOTES_KEPT: usize = 5;
pub const NOTE_LETTERS: usize = 1000;
pub const NOTE_RAW_LETTERS: usize = 8192;
pub const SONG_LETTERS: usize = 300;
pub const NOTE_PICTURE_SIDE: usize = 2048;
pub const NOTE_FLOOD: usize = 20;
pub const NOTE_FLOOD_WINDOW: Duration = Duration::from_secs(1);

pub const WRONG: Rgba = [232, 92, 92, 255];

pub const HELPER: &str = "/usr/lib/polkit-1/polkit-agent-helper-1";
pub const SECRET_LIMIT: usize = 256;
pub const PASSWORD_TRIES: u32 = 3;
pub const PROMPT_TITLE: &str = "Administrator permission";
pub const PROMPT_WIDTH: f32 = 430.0;
pub const PROMPT_LINES: usize = 4;
pub const PROMPT_FIELD: f32 = 38.0;
pub const PROMPT_DOTS: usize = 24;

pub const LEVEL_SIZE: (f32, f32) = (340.0, 46.0);
pub const LEVEL_STEP: i32 = 5;
pub const LEVEL_SECONDS: Duration = Duration::from_millis(1500);

pub const SAVED_NOTE: u32 = u32::MAX;
pub const SHADE: f32 = 0.45;
pub const FRAME_LINE: f32 = 2.0;
pub const SMALLEST_CUT: f32 = 6.0;
pub const SMALLEST_FILM: (u32, u32) = (160, 64);
pub const FILM_COLOR: Rgba = [255, 84, 84, 255];
pub const FILM_SPREAD: f32 = 78.0;
pub const WIDEST_SCREEN: u32 = 16384;
pub const FILM_RATE: u32 = 60;
pub const FILM_QUALITY: &str = "23";
pub const FILM_KEY_SECONDS: u32 = 4;
pub const FILM_SOUND_RATE: &str = "160k";
pub const FILM_CHUNK: usize = 256 * 1024;
pub const FILM_ROOM: u64 = 1 << 30;
pub const FILM_PULSE: Duration = Duration::from_secs(1);
pub const FILM_PATIENCE: Duration = Duration::from_secs(5);

pub const NVIDIA_DRIVER: &str = "/proc/driver/nvidia/version";
pub const NVIDIA_OFFLOAD: [(&str, &str); 3] = [
    ("__NV_PRIME_RENDER_OFFLOAD", "1"),
    ("__GLX_VENDOR_LIBRARY_NAME", "nvidia"),
    ("__VK_LAYER_NV_optimus", "NVIDIA_only"),
];

pub const CARET_GAP: f32 = 3.0;
pub const CARET_WIDTH: f32 = 2.0;
pub const CARET_FADE: f32 = 0.16;
pub const CARET_TURN: Duration = Duration::from_millis(560);
pub const CARET_BLINKS: u32 = 10;

pub const IDLE_MINUTES: RangeInclusive<u32> = 1..=240;
pub const POINTER_SPEEDS: RangeInclusive<f64> = -1.0..=1.0;
pub const WHEEL_SPEEDS: RangeInclusive<f64> = 0.25..=4.0;
pub const REPEAT_DELAYS: RangeInclusive<u32> = 150..=1500;
pub const REPEAT_RATES: RangeInclusive<u32> = 5..=60;
pub const FARTHEST_SCREEN: i32 = 60_000;

pub const FRONT_DARK: [f32; 2] = [0.018, 0.045];
pub const FRONT_LIGHT: [f32; 2] = [0.45, 0.8];

pub const INK_STRIPE: f32 = 0.028;
pub const INK_REST: f32 = 0.05;
pub const INK_HEAT: f32 = 0.06;
pub const INK_LINE: f32 = 0.09;
pub const INK_CHOSEN: f32 = 0.13;

pub const INDEX_FILE: &str = "euphony/index";
pub const SLOW: Duration = Duration::from_millis(600);
pub const SETTLE: Duration = Duration::from_millis(120);
pub const COPY_PIECE: u64 = 8 << 20;
pub const COPY_FLUSH: u64 = 64 << 20;
pub const COPY_QUIET: Duration = Duration::from_millis(300);
pub const COPY_NEWS: Duration = Duration::from_millis(50);
pub const THUMB_BIG: f32 = 72.0;
pub const THUMB_SMALL: f32 = 22.0;
pub const TWICE_WITHIN: u32 = 400;
pub const TWICE_REACH: f32 = 6.0;
pub const SYMBOL_SIDE: f32 = 112.0;
pub const LOOK: (f32, f32) = (228.0, 148.0);
pub const LOOK_SIDE: u32 = 512;
pub const PEEK_SIDE: u32 = 1000;
pub const PEEK_BYTES: u64 = 16 << 10;
pub const PEEK_LINES: usize = 40;
pub const ART_PIXELS: u32 = 144;
pub const PLAYER_PATIENCE: Duration = Duration::from_secs(2);
pub const SEEK_PATIENCE: Duration = Duration::from_secs(1);
pub const TILE_SIZE: (f32, f32) = (360.0, 146.0);
pub const MUSIC_SIZE: (f32, f32) = (384.0, 180.0);
pub const BEAT_PACE: Duration = Duration::from_millis(20);
pub const WING_REACH: f32 = 78.0;
pub const GREETING_WIDTH: f32 = 176.0;
pub const GREETING_LASTS: Duration = Duration::from_millis(1050);
pub const PAGE_SLIDE: f32 = 56.0;
pub const PAGE_PAUSE: u32 = 220;
pub const PAGE_REACH: f64 = 32.0;
pub const TIMER_SPREAD: f32 = 78.0;
pub const PLAYERS_VISIBLE: usize = 3;
pub const PLAYER_FILE: &str = "euphony-player";
pub const MUSIC_SPREAD: f32 = 44.0;
pub const POD_RADIUS: f32 = 13.0;
pub const POD_GAP: f32 = 13.0;
pub const PAUSED_SECONDS: Duration = Duration::from_secs(30);
pub const TIMER_MINUTES: [u32; 6] = [5, 10, 15, 25, 45, 60];
pub const TIMER_LONGEST: u32 = 180;
pub const TIMER_USUAL: u32 = 25;
pub const TIMER_FILE: &str = "euphony-timer";
pub const TIMER_NOTE: u32 = u32::MAX - 1;
pub const TIMER_SOUND: &str = "/usr/share/sounds/freedesktop/stereo/alarm-clock-elapsed.oga";
pub const BATTERY_LOW: [u32; 3] = [20, 10, 5];
pub const PROGRESS_PATIENCE: Duration = Duration::from_secs(1);
pub const PROGRESS_PULSE: Duration = Duration::from_secs(2);
pub const PROGRESS_SILENCE: Duration = Duration::from_secs(8);
pub const PROGRESS_SPREAD: f32 = 62.0;
pub const SENSE_PATIENCE: Duration = Duration::from_millis(700);
pub const MICROPHONE_COLOR: Rgba = [232, 168, 72, 255];
pub const CAMERA_COLOR: Rgba = [104, 196, 128, 255];
pub const DEVICE_NOTE: u32 = u32::MAX - 2;
pub const PHOTO_ROOM: (u32, u32) = (1920, 1200);
pub const PHOTO_WORKERS: usize = 3;
pub const BOX_ROOTS: [&str; 5] = ["/bin", "/sbin", "/lib", "/lib32", "/lib64"];
pub const BOX_READS: [&str; 5] = [
    "/etc/alternatives",
    "/etc/fonts",
    "/etc/ld.so.cache",
    "/etc/ld.so.conf.d",
    "/var/cache/fontconfig",
];
pub const BOX_PLUGINS: &str = ".cache/gstreamer-1.0";
pub const BOX_ROOM: &str = "268435456";
pub const PHOTO_KEPT: usize = 5;
pub const PHOTO_DETAIL: (u32, u32) = (5000, 5000);
pub const PHOTO_LARGEST: u32 = 8192;
pub const PHOTO_ZOOM: f32 = 8.0;
pub const PHOTO_STEP: (f32, f32) = (1.25, 60.0);
pub const PHOTO_SAVING: [&str; 7] = [
    "nice",
    "-n",
    "5",
    "timeout",
    "90",
    "prlimit",
    "--data=2147483648",
];
pub const READER_BYTES: u64 = 16 << 20;
pub const READER_SIZE: f32 = 14.0;
pub const READER_COLUMNS: usize = 110;
pub const READER_FOUND: usize = 100_000;
pub const RADIO_PATIENCE: Duration = Duration::from_secs(60);
pub const RADIO_SETTLES: Duration = Duration::from_millis(150);
pub const WIFI_SCAN: Duration = Duration::from_secs(15);

pub const NOTED_LETTERS: usize = 60;
pub const LOGIN_ACCOUNT: &str = "EUPHONY_LOGIN_ACCOUNT";
pub const LOGIN_LOOK: &str = "EUPHONY_LOGIN_LOOK";
pub const LOGIN_LOOK_FOLDER: &str = "/var/lib/euphony-login/euphony";
pub const LOGIN_FONTS: &str = "fonts";
pub const LOGIN_SESSION_FILE: &str = "state/session";
pub const LOGIN_SESSIONS: usize = 4;
pub const SESSIONS_FOLDER: &str = "/usr/share/wayland-sessions";
pub const GREETER_PATIENCE: Duration = Duration::from_secs(60);
pub const LOCK_REST: Duration = Duration::from_secs(30);
pub const LOCK_FREE_MISSES: usize = 4;
pub const LOCK_PAUSES: [Duration; 3] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
];
pub const LOCK_ART: u32 = 360;
pub const LOCK_HAZE: usize = 12;
pub const LOCK_HAZE_REACH: usize = 2;
pub const LOCK_ART_HAZE: usize = 96;
pub const LOCK_ART_REACH: usize = 6;
pub const LOCK_ART_LIGHT: f32 = 0.72;
pub const LOCK_SHADE: f32 = 0.34;
pub const LOCK_ALERTS: usize = 4;
pub const LOCK_STARS: usize = 12;
pub const LOCK_BLINK: Duration = Duration::from_millis(530);
pub const LOCK_FAREWELL: f32 = 0.2;
pub const LOCK_PULL: f32 = 0.45;
pub const LOCK_PULL_REST: f32 = 0.17;
pub const LOCK_PULL_PIXELS: f32 = 40.0;

pub mod lock_motion {
    pub type Pace = (f32, f32);
    pub type Row = (f32, f32, f32);

    pub const DIGITS_IN: Row = (0.55, 0.09, 0.8);
    pub const DIGITS_AWAY: Row = (0.44, 0.05, 0.82);
    pub const DIGITS_ROLL: Row = (0.6, 0.05, 0.78);
    pub const DIGITS_ROOM: Pace = (0.45, 0.9);
    pub const DATE_IN: Pace = (0.5, 0.9);
    pub const DATE_AWAY: Pace = (0.46, 0.86);
    pub const LINES: Row = (0.5, 0.05, 0.88);
    pub const ALERT: Pace = (0.55, 0.84);
    pub const CHARGE: Pace = (1.1, 1.0);
    pub const CARD_IN: Pace = (0.7, 0.82);
    pub const CARD_AWAY: Pace = (0.52, 0.8);
    pub const COVER_AWAY: Pace = (0.44, 0.8);
    pub const COVER_BIG: Pace = (0.5, 0.82);
    pub const PICK: Pace = (0.42, 0.84);
    pub const CHIPS: Pace = (0.45, 0.85);
    pub const SURE: Pace = (0.25, 1.0);
    pub const FACE: Pace = (0.42, 0.66);
    pub const NAME: Pace = (0.5, 0.86);
    pub const FIELD: Pace = (0.52, 0.74);
    pub const HINT: Pace = (0.35, 1.0);
    pub const COUNT: Pace = (0.3, 1.0);
    pub const COUNT_ROOM: Pace = (0.4, 1.0);
    pub const CARET: Pace = (0.2, 1.0);
    pub const CARET_MOVES: Pace = (0.18, 0.9);
    pub const BUMP: Pace = (0.28, 0.42);
    pub const SHAKE: Pace = (0.17, 0.2);
    pub const CHECK: Pace = (0.42, 0.8);
    pub const DONE: Pace = (0.5, 0.8);
    pub const HOT: Pace = (0.3, 1.0);
    pub const STAR_MOVES: Pace = (0.3, 0.72);
    pub const STAR_POPS: Pace = (0.34, 0.5);
    pub const STAR_TURNS: Pace = (0.4, 0.6);
    pub const STAR_SHOWS: Pace = (0.2, 1.0);
    pub const SHACKLE: Pace = (0.35, 0.55);
    pub const NOTCH: Pace = (0.42, 0.72);
    pub const PULL: Pace = (0.3, 1.0);
    pub const HAZE: Pace = (0.55, 1.0);
    pub const LEAVING: Pace = (0.32, 1.0);
}
