use std::{f32::consts::TAU, time::Duration};

use cosmic_text::Weight;
use tiny_skia::PathBuilder;

use crate::{
    canvas::Canvas,
    clock::elapsed_label,
    config::{
        CAMERA_COLOR, COLLAPSED, FILM_COLOR, FILM_SPREAD, MICROPHONE_COLOR, MUSIC_SPREAD, POD_GAP,
        POD_RADIUS, PROGRESS_SPREAD, Rgba, TILE_SIZE, TIMER_MINUTES, TIMER_SPREAD,
    },
    music::Track,
    text::{Align, Style, Text},
    theme::theme,
};

const EDGE: f32 = 20.0;
const ART: f32 = 64.0;
const ART_RADIUS: f32 = 10.0;
const WORDS: f32 = 98.0;
const LINE: f32 = 110.0;
const TRACK: f32 = 4.0;
const TIMES: f32 = 44.0;
const SIGN_LEFT: f32 = 22.0;
const SIGN_RIGHT: f32 = 16.0;
const SIGN_ART: f32 = 20.0;
const RING: f32 = 7.0;
const ROW: f32 = 46.0;
const CHIP: (f32, f32) = (68.0, 30.0);
const ROUND: f32 = 30.0;
const PRESET: (f32, f32) = (90.0, 28.0);
const SPY: f32 = 64.0;
const NECK: f32 = 0.75;
const WISH: (f32, f32) = (82.0, 34.0);
const MARK_STEP: f32 = 16.0;
const MARK_LOW: f32 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Timer,
    Copy,
    Music,
    Film,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Area,
    Here,
    Everywhere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    Previous,
    Toggle,
    Next,
    Less,
    More,
    Start,
    Cancel,
    Pause,
    Extend,
    Preset(u8),
    Film(Reach, usize),
    Cut,
}

pub const ACTS: usize = 4;
pub const TOUCHES: usize = 13 + TIMER_MINUTES.len();

pub struct Tune {
    pub track: Track,
    short: String,
    title: String,
    artist: String,
}

pub struct Live<'a> {
    pub spread: f32,
    pub signs: [f32; ACTS],
    pub pods: [f32; ACTS],
    pub tiles: [f32; ACTS],
    pub slides: [f32; ACTS],
    pub pages: &'a [Page],
    pub page: f32,
    pub film: &'a str,
    pub filmed: f32,
    pub screens: usize,
    pub awake: [f32; ACTS],
    pub going: f32,
    pub left: &'a str,
    pub share: f32,
    pub minutes: u32,
    pub tunes: [Option<&'a Tune>; 2],
    pub turned: f32,
    pub copy: (f32, &'a str, &'a str),
    pub spies: [f32; 2],
    pub passed: Option<Duration>,
    pub warm: [f32; TOUCHES],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub act: Option<Act>,
    pub busy: bool,
}

pub fn pages(busy: &[Act], ready: &[Act]) -> Vec<Page> {
    let day = Page {
        act: None,
        busy: false,
    };
    let page = |act: &Act, busy| Page {
        act: Some(*act),
        busy,
    };
    let idle = ready.iter().filter(|act| !busy.contains(act));
    [day]
        .into_iter()
        .chain(busy.iter().map(|act| page(act, true)))
        .chain(idle.map(|act| page(act, false)))
        .collect()
}

impl Act {
    pub const ALL: [Self; ACTS] = [Self::Timer, Self::Copy, Self::Music, Self::Film];

    pub fn spread(self) -> f32 {
        match self {
            Self::Timer => TIMER_SPREAD,
            Self::Copy => PROGRESS_SPREAD,
            Self::Music => MUSIC_SPREAD,
            Self::Film => FILM_SPREAD,
        }
    }
}

pub fn copy_name(text: &mut Text, name: &str) -> String {
    let room = TILE_SIZE.0 - EDGE * 2.0;
    let words = format!("Copying {name}");
    text.wrap(&words, style(13.0, theme().muted), room, 1)
        .concat()
}

impl Tune {
    pub fn new(text: &mut Text, track: Track) -> Self {
        let mut fit = |words: &str, style: Style, room: f32| text.wrap(words, style, room, 1);
        let ink = theme().text;
        let room = TILE_SIZE.0 - WORDS - EDGE;
        let small = MUSIC_SPREAD - SIGN_RIGHT;
        Self {
            short: fit(&track.song.title, sign_style(ink), small).concat(),
            title: fit(&track.song.title, style(14.0, ink), room).concat(),
            artist: fit(&track.song.artist, style(13.0, ink), room).concat(),
            track,
        }
    }
}

impl Reach {
    pub fn all(screens: usize) -> &'static [Self] {
        if screens > 1 {
            &[Self::Area, Self::Here, Self::Everywhere]
        } else {
            &[Self::Area, Self::Here]
        }
    }

    fn words(self, screens: usize) -> &'static str {
        match self {
            Self::Area => "Choose area",
            Self::Here if screens > 1 => "This screen",
            Self::Here => "Whole screen",
            Self::Everywhere => every_screen(screens),
        }
    }
}

pub fn every_screen(screens: usize) -> &'static str {
    if screens > 2 {
        "All screens"
    } else {
        "Both screens"
    }
}

impl Touch {
    pub fn all(act: Act, going: bool, screens: usize) -> Vec<Self> {
        match (act, going) {
            (Act::Music, _) => vec![Self::Previous, Self::Toggle, Self::Next],
            (Act::Copy, _) => Vec::new(),
            (Act::Film, true) => vec![Self::Cut],
            (Act::Film, false) => Reach::all(screens)
                .iter()
                .map(|reach| Self::Film(*reach, screens))
                .collect(),
            (Act::Timer, true) => vec![Self::Cancel, Self::Pause, Self::Extend],
            (Act::Timer, false) => [Self::Less, Self::More, Self::Start]
                .into_iter()
                .chain((0..TIMER_MINUTES.len() as u8).map(Self::Preset))
                .collect(),
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Previous => 0,
            Self::Toggle => 1,
            Self::Next => 2,
            Self::Less => 3,
            Self::More => 4,
            Self::Start => 5,
            Self::Cancel => 6,
            Self::Pause => 7,
            Self::Extend => 8,
            Self::Film(reach, _) => 9 + reach as usize,
            Self::Cut => 12,
            Self::Preset(index) => 13 + usize::from(index),
        }
    }

    pub fn frame(self, center: f32) -> [f32; 4] {
        let (left, right) = (center - TILE_SIZE.0 / 2.0, center + TILE_SIZE.0 / 2.0);
        let round = |x: f32, y: f32| [x - ROUND / 2.0, y - ROUND / 2.0, ROUND, ROUND];
        let chip = right - EDGE - CHIP.0;
        let button = |place: f32| round(chip - 24.0 - 38.0 * place, ROW);
        match self {
            Self::Previous => round(left + WORDS + 15.0, 78.0),
            Self::Toggle => round(left + WORDS + 55.0, 78.0),
            Self::Next => round(left + WORDS + 95.0, 78.0),
            Self::Start | Self::Extend | Self::Cut => [chip, ROW - CHIP.1 / 2.0, CHIP.0, CHIP.1],
            Self::More | Self::Pause => button(0.0),
            Self::Less | Self::Cancel => button(1.0),
            Self::Film(reach, screens) => {
                let count = Reach::all(screens).len() as f32;
                let across = (TILE_SIZE.0 - EDGE * 2.0 - 8.0 * (count - 1.0)) / count;
                let place = f32::from(reach as u8);
                let x = left + EDGE + place * (across + 8.0);
                [x, WISH.0, across, WISH.1]
            }
            Self::Preset(index) => {
                let (count, gap) = (TIMER_MINUTES.len() as f32, 8.0);
                let across = (TILE_SIZE.0 - EDGE * 2.0 - gap * (count - 1.0)) / count;
                let x = left + EDGE + f32::from(index) * (across + gap);
                [x, PRESET.0, across, PRESET.1]
            }
        }
    }
}

pub fn touch_at(
    (x, y): (f32, f32),
    center: f32,
    (act, going, screens): (Act, bool, usize),
) -> Option<Touch> {
    Touch::all(act, going, screens).into_iter().find(|touch| {
        let [left, top, across, down] = touch.frame(center);
        (left..left + across).contains(&x) && (top..top + down).contains(&y)
    })
}

pub fn on_wing((x, y): (f32, f32), center: f32, spread: f32) -> bool {
    let away = (x - center).abs() - COLLAPSED.width / 2.0;
    (0.0..spread).contains(&away) && y < COLLAPSED.height
}

pub fn pod_side(lean: f32) -> f32 {
    (1.0 - lean * 2.0).clamp(-1.0, 1.0)
}

pub fn pod_center(center: f32, width: f32, lean: f32, shown: f32) -> f32 {
    let out = -POD_RADIUS + (POD_GAP + POD_RADIUS * 2.0) * shown;
    center + pod_side(lean) * (width / 2.0 + out)
}

pub fn on_pod((x, y): (f32, f32), pod: f32) -> bool {
    (x - pod).abs() <= POD_RADIUS + 4.0 && y < COLLAPSED.height
}

fn style(size: f32, color: Rgba) -> Style {
    Style {
        size,
        weight: Weight::SEMIBOLD,
        color,
        align: Align::Start,
        floating: false,
    }
}

fn sign_style(color: Rgba) -> Style {
    style(13.0, color)
}

impl Live<'_> {
    fn arts(&self) -> impl Iterator<Item = (&Tune, f32)> {
        let turned = self.turned.clamp(0.0, 1.0);
        self.tunes_at([f32::from(turned < 1.0), turned])
    }

    fn names(&self) -> impl Iterator<Item = (&Tune, f32)> {
        let turned = self.turned.clamp(0.0, 1.0) * 2.0;
        self.tunes_at([1.0 - turned, turned - 1.0])
    }

    fn tunes_at(&self, shown: [f32; 2]) -> impl Iterator<Item = (&Tune, f32)> {
        self.tunes
            .into_iter()
            .zip(shown)
            .filter_map(|(tune, shown)| Some((tune?, shown)))
            .filter(|(_, shown)| *shown > 0.0)
    }

    pub fn draw_ground(
        &self,
        canvas: &mut Canvas,
        (center, width, top): (f32, f32, f32),
        lean: f32,
        room: f32,
    ) {
        let y = top + COLLAPSED.height / 2.0;
        for pod in self.pods {
            let shown = pod * room;
            if shown <= 0.01 {
                continue;
            }
            let x = pod_center(center, width, lean, shown);
            let radius = POD_RADIUS * (0.6 + 0.4 * shown);
            canvas.circle((x, y), radius, theme().panel, 1.0);
            let thin = 1.0 - (shown / NECK).min(1.0);
            let edge = center + pod_side(lean) * (width / 2.0 - 1.0);
            if thin <= 0.0 {
                continue;
            }
            let (thick, waist) = (POD_RADIUS * 0.9 * thin, POD_RADIUS * 0.5 * thin * thin);
            let middle = (edge + x) / 2.0;
            let mut path = PathBuilder::new();
            path.move_to(edge, y - thick);
            path.quad_to(middle, y - waist, x, y - thick);
            path.line_to(x, y + thick);
            path.quad_to(middle, y + waist, edge, y + thick);
            path.close();
            if let Some(path) = path.finish() {
                canvas.fill(&path, theme().panel, 1.0);
            }
        }
    }

    pub fn draw_pods(
        &self,
        canvas: &mut Canvas,
        (center, width, top): (f32, f32, f32),
        lean: f32,
        room: f32,
    ) {
        let y = top + COLLAPSED.height / 2.0;
        for (act, pod) in Act::ALL.into_iter().zip(self.pods) {
            let shown = pod * room;
            let opacity = ((shown - 0.5) / 0.5).clamp(0.0, 1.0);
            if opacity > 0.0 {
                let place = (pod_center(center, width, lean, shown), y);
                match act {
                    Act::Timer => self.draw_time(canvas, place, opacity),
                    Act::Film => {}
                    Act::Copy => draw_ring(canvas, place, (self.copy.0, 1.0), opacity),
                    Act::Music => {
                        for (tune, shown) in self.arts() {
                            self.draw_art(canvas, tune, place, 18.0, 9.0, opacity * shown);
                        }
                    }
                }
            }
        }
    }

    pub fn draw_signs(
        &self,
        canvas: &mut Canvas,
        text: &mut Text,
        (center, left, y): (f32, f32, f32),
        opacity: f32,
    ) {
        let right = center + COLLAPSED.width / 2.0;
        let shown = self
            .signs
            .map(|sign| ((sign - 0.4) / 0.6).clamp(0.0, 1.0) * opacity);
        let [timer, copy, music, _] = shown;
        if timer > 0.0 {
            self.draw_time(canvas, (left + SIGN_LEFT, y), timer);
            let shown = timer * (0.6 + 0.4 * self.awake[Act::Timer as usize].clamp(0.0, 1.0));
            text.draw(
                canvas,
                self.left,
                (right + 4.0, y),
                sign_style(theme().text),
                shown,
            );
        }
        if copy > 0.0 {
            draw_ring(canvas, (left + SIGN_LEFT, y), (self.copy.0, 1.0), copy);
            let ink = sign_style(theme().text);
            text.draw(canvas, self.copy.1, (right + 4.0, y), ink, copy);
        }
        if music > 0.0 {
            for (tune, shown) in self.arts() {
                let place = (left + SIGN_LEFT, y);
                self.draw_art(canvas, tune, place, SIGN_ART, 5.0, music * shown);
            }
            for (tune, shown) in self.names() {
                let ink = sign_style(theme().text);
                text.draw(canvas, &tune.short, (right, y), ink, music * shown);
            }
        }
    }

    pub fn draw_spies(&self, canvas: &mut Canvas, center: f32, y: f32, opacity: f32) {
        for (spy, color) in self.spies.into_iter().zip([MICROPHONE_COLOR, CAMERA_COLOR]) {
            let shown = spy.clamp(0.0, 1.0);
            if shown > 0.0 {
                canvas.circle((center + SPY, y), 2.8 * shown, color, opacity * shown);
            }
        }
    }

    pub fn draw_tiles(
        &self,
        canvas: &mut Canvas,
        text: &mut Text,
        (center, top): (f32, f32),
        opacity: f32,
    ) {
        for act in Act::ALL {
            let index = act as usize;
            let shown = ((self.tiles[index] - 0.45) / 0.5).clamp(0.0, 1.0) * opacity;
            if shown <= 0.0 {
                continue;
            }
            let place = (center + self.slides[index], top);
            match act {
                Act::Timer => self.draw_timer(canvas, text, place, shown),
                Act::Copy => self.draw_copy(canvas, text, place, shown),
                Act::Music => self.draw_music(canvas, text, place, shown),
                Act::Film => self.draw_filming(canvas, text, place, shown),
            }
        }
    }

    pub fn draw_marks(&self, canvas: &mut Canvas, (center, bottom): (f32, f32), opacity: f32) {
        if opacity <= 0.0 {
            return;
        }
        let first = center - MARK_STEP * (self.pages.len() as f32 - 1.0) / 2.0;
        for (index, page) in self.pages.iter().enumerate() {
            let index = index as f32;
            let near = (1.0 - (self.page - index).abs()).clamp(0.0, 1.0);
            let color = if page.busy {
                theme().accent
            } else {
                theme().text
            };
            let place = (first + index * MARK_STEP, bottom - MARK_LOW);
            let shown = (0.35 + 0.65 * near) * opacity;
            canvas.star(place, 2.6 + 1.8 * near, true, color, shown);
        }
    }

    fn draw_filming(
        &self,
        canvas: &mut Canvas,
        text: &mut Text,
        (center, top): (f32, f32),
        opacity: f32,
    ) {
        let left = center - TILE_SIZE.0 / 2.0 + EDGE;
        let filmed = self.filmed.clamp(0.0, 1.0);
        let now = ((filmed - 0.5) * 2.0).max(0.0) * opacity;
        let before = (1.0 - filmed * 2.0).max(0.0) * opacity;
        let (bold, plain) = (style(14.0, theme().text), style(13.0, theme().muted));
        if now > 0.0 {
            canvas.circle((left + 6.0, top + ROW), 5.0, FILM_COLOR, now);
            let place = (left + 22.0, top + ROW);
            text.draw(canvas, self.film, place, style(32.0, theme().text), now);
            self.draw_round(canvas, Touch::Cut, (center, top), now);
            let stop = (Touch::Cut, "Stop");
            self.draw_label(canvas, text, stop, (center, top), theme().text, now);
            let words = "It is saved in your Videos folder.";
            text.draw(canvas, words, (left, top + 94.0), plain, now);
        }
        if before > 0.0 {
            let words = "Record the screen";
            text.draw(canvas, words, (left, top + 32.0), bold, before);
            let words = "With sound, saved in your Videos folder.";
            text.draw(canvas, words, (left, top + 54.0), plain, before);
            for reach in Reach::all(self.screens) {
                let touch = Touch::Film(*reach, self.screens);
                let words = reach.words(self.screens);
                self.draw_round(canvas, touch, (center, top), before);
                let ink = theme().text;
                self.draw_label(canvas, text, (touch, words), (center, top), ink, before);
            }
        }
    }

    fn draw_time(&self, canvas: &mut Canvas, place: (f32, f32), opacity: f32) {
        let awake = 0.45 + 0.55 * self.awake[Act::Timer as usize].clamp(0.0, 1.0);
        draw_ring(canvas, place, (self.share, -1.0), opacity * awake);
    }

    fn draw_copy(
        &self,
        canvas: &mut Canvas,
        text: &mut Text,
        (center, top): (f32, f32),
        opacity: f32,
    ) {
        let left = center - TILE_SIZE.0 / 2.0 + EDGE;
        let (share, percent, name) = self.copy;
        let mut draw = |words: &str, y: f32, style: Style| {
            text.draw(canvas, words, (left, top + y), style, opacity);
        };
        draw(percent, 38.0, style(32.0, theme().text));
        draw(name, 74.0, style(13.0, theme().muted));
        let line = (left, TILE_SIZE.0 - EDGE * 2.0);
        draw_line(canvas, line, top + 104.0, share, opacity);
    }

    fn draw_art(
        &self,
        canvas: &mut Canvas,
        tune: &Tune,
        (x, y): (f32, f32),
        side: f32,
        radius: f32,
        opacity: f32,
    ) {
        let opacity = opacity * (0.5 + 0.5 * self.awake[Act::Music as usize].clamp(0.0, 1.0));
        let frame = [x - side / 2.0, y - side / 2.0, side, side];
        if let Some(art) = &tune.track.art {
            canvas.image(art, frame, radius, opacity);
            return;
        }
        canvas.panel(frame, radius, theme().text, 0.1 * opacity);
        let part = side / 20.0;
        let head = (x - 2.0 * part, y + 4.0 * part);
        canvas.circle(head, 2.8 * part, theme().accent, opacity);
        let mut path = PathBuilder::new();
        path.move_to(head.0 + 2.1 * part, head.1);
        path.line_to(head.0 + 2.1 * part, y - 6.0 * part);
        path.quad_to(
            x + 3.0 * part,
            y - 4.0 * part,
            x + 4.6 * part,
            y - 1.6 * part,
        );
        if let Some(path) = path.finish() {
            canvas.stroke(&path, 1.5 * part, theme().accent, opacity);
        }
    }

    fn warmth(&self, touch: Touch) -> f32 {
        self.warm[touch.index()].clamp(0.0, 1.0)
    }

    fn draw_round(&self, canvas: &mut Canvas, touch: Touch, place: (f32, f32), opacity: f32) {
        let [x, y, across, down] = touch.frame(place.0);
        let frame = [x, y + place.1, across, down];
        let shown = 0.07 + 0.1 * self.warmth(touch);
        canvas.panel(frame, down / 2.0, theme().text, shown * opacity);
    }

    fn draw_music(
        &self,
        canvas: &mut Canvas,
        text: &mut Text,
        (center, top): (f32, f32),
        opacity: f32,
    ) {
        let left = center - TILE_SIZE.0 / 2.0;
        let middle = EDGE + ART / 2.0;
        for (tune, shown) in self.arts() {
            let place = (left + middle, top + middle);
            self.draw_art(canvas, tune, place, ART, ART_RADIUS, opacity * shown);
        }
        for (tune, shown) in self.names() {
            let x = left + WORDS;
            let (bold, plain) = (style(14.0, theme().text), style(13.0, theme().muted));
            text.draw(canvas, &tune.title, (x, top + 30.0), bold, opacity * shown);
            text.draw(
                canvas,
                &tune.artist,
                (x, top + 50.0),
                plain,
                opacity * shown,
            );
        }
        let Some(tune) = self.tunes[1] else {
            return;
        };
        for (touch, usable) in [
            (Touch::Previous, tune.track.goes_back),
            (Touch::Toggle, true),
            (Touch::Next, tune.track.goes_on),
        ] {
            let opacity = opacity * if usable { 1.0 } else { 0.35 };
            self.draw_round(canvas, touch, (center, top), opacity);
            let [x, y, across, down] = touch.frame(center);
            let middle = (x + across / 2.0, top + y + down / 2.0);
            match touch {
                Touch::Previous => draw_skip(canvas, middle, -1.0, opacity),
                Touch::Next => draw_skip(canvas, middle, 1.0, opacity),
                _ => draw_state(canvas, middle, self.awake[Act::Music as usize], opacity),
            }
        }
        if let (Some(passed), Some(length)) = (self.passed, tune.track.length) {
            let share = passed.as_secs_f32() / length.as_secs_f32();
            let line = (left + EDGE + TIMES, TILE_SIZE.0 - (EDGE + TIMES) * 2.0);
            draw_line(canvas, line, top + LINE, share, opacity);
            let small = style(11.0, theme().muted);
            let right = Style {
                align: Align::Center,
                ..small
            };
            let start = (left + EDGE + TIMES / 2.0 - 6.0, top + LINE);
            let end = (left + TILE_SIZE.0 - EDGE - TIMES / 2.0 + 6.0, top + LINE);
            text.draw(canvas, &elapsed_label(passed), start, right, opacity);
            text.draw(canvas, &elapsed_label(length), end, right, opacity);
        }
    }

    fn draw_timer(
        &self,
        canvas: &mut Canvas,
        text: &mut Text,
        (center, top): (f32, f32),
        opacity: f32,
    ) {
        let left = center - TILE_SIZE.0 / 2.0;
        let going = self.going.clamp(0.0, 1.0);
        let big = style(32.0, theme().text);
        let place = (left + EDGE, top + ROW);
        let going_now = ((going - 0.5) * 2.0).max(0.0) * opacity;
        let setting = (1.0 - going * 2.0).max(0.0) * opacity;
        if going_now > 0.0 {
            text.draw(canvas, self.left, place, big, going_now);
            for touch in Touch::all(Act::Timer, true, self.screens) {
                self.draw_round(canvas, touch, (center, top), going_now);
            }
            let (x, y) = middle_of(Touch::Cancel, center);
            draw_cross(canvas, (x, top + y), going_now);
            let (x, y) = middle_of(Touch::Pause, center);
            draw_state(
                canvas,
                (x, top + y),
                self.awake[Act::Timer as usize],
                going_now,
            );
            self.draw_label(
                canvas,
                text,
                (Touch::Extend, "+1 min"),
                (center, top),
                theme().text,
                going_now,
            );
            let line = (left + EDGE, TILE_SIZE.0 - EDGE * 2.0);
            draw_line(canvas, line, top + 104.0, self.share, going_now);
        }
        if setting > 0.0 {
            let words = format!("{} min", self.minutes);
            text.draw(canvas, &words, place, big, setting);
            for (touch, tall) in [(Touch::Less, false), (Touch::More, true)] {
                self.draw_round(canvas, touch, (center, top), setting);
                let (x, y) = middle_of(touch, center);
                let y = top + y;
                let bar = [x - 5.5, y - 1.0, 11.0, 2.0];
                canvas.panel(bar, 1.0, theme().text, setting);
                if tall {
                    let bar = [x - 1.0, y - 5.5, 2.0, 11.0];
                    canvas.panel(bar, 1.0, theme().text, setting);
                }
            }
            let [x, y, across, down] = Touch::Start.frame(center);
            let shown = 0.88 + 0.12 * self.warmth(Touch::Start);
            let frame = [x, top + y, across, down];
            canvas.panel(frame, down / 2.0, theme().accent, shown * setting);
            let ink = theme().on_accent;
            let start = (Touch::Start, "Start");
            self.draw_label(canvas, text, start, (center, top), ink, setting);
            for (index, minutes) in TIMER_MINUTES.iter().enumerate() {
                let touch = Touch::Preset(index as u8);
                self.draw_round(canvas, touch, (center, top), setting);
                let words = minutes.to_string();
                let ink = theme().text;
                self.draw_label(canvas, text, (touch, &words), (center, top), ink, setting);
            }
        }
    }

    fn draw_label(
        &self,
        canvas: &mut Canvas,
        text: &mut Text,
        (touch, words): (Touch, &str),
        (center, top): (f32, f32),
        ink: Rgba,
        opacity: f32,
    ) {
        let (x, y) = middle_of(touch, center);
        let style = Style {
            align: Align::Center,
            ..style(12.0, ink)
        };
        text.draw(canvas, words, (x, top + y), style, opacity);
    }
}

fn middle_of(touch: Touch, center: f32) -> (f32, f32) {
    let [x, y, across, down] = touch.frame(center);
    (x + across / 2.0, y + down / 2.0)
}

fn draw_ring(canvas: &mut Canvas, (x, y): (f32, f32), (share, way): (f32, f32), opacity: f32) {
    canvas.ring((x, y), RING, 2.5, theme().text, 0.18 * opacity);
    let share = share.clamp(0.0, 1.0);
    let steps = (share * 40.0).ceil() as usize;
    let mut path = PathBuilder::new();
    for step in 0..=steps {
        let turn = way * TAU * share * step as f32 / steps.max(1) as f32;
        let place = (x + RING * turn.sin(), y - RING * turn.cos());
        if step == 0 {
            path.move_to(place.0, place.1);
        } else {
            path.line_to(place.0, place.1);
        }
    }
    if let Some(path) = path.finish() {
        canvas.stroke(&path, 2.5, theme().accent, opacity);
    }
}

fn draw_line(canvas: &mut Canvas, (x, across): (f32, f32), y: f32, share: f32, opacity: f32) {
    let frame = [x, y - TRACK / 2.0, across, TRACK];
    canvas.panel(frame, TRACK / 2.0, theme().text, 0.16 * opacity);
    let limits = canvas.clip_area();
    let end = x + across * share.clamp(0.0, 1.0);
    canvas.clip([x, limits[1], end, limits[3]]);
    canvas.panel(frame, TRACK / 2.0, theme().accent, opacity);
    canvas.clip(limits);
}

fn draw_skip(canvas: &mut Canvas, (x, y): (f32, f32), way: f32, opacity: f32) {
    let mut path = PathBuilder::new();
    path.move_to(x - 4.5 * way, y - 5.0);
    path.line_to(x + 3.0 * way, y);
    path.line_to(x - 4.5 * way, y + 5.0);
    path.close();
    if let Some(path) = path.finish() {
        canvas.fill(&path, theme().text, opacity);
    }
    let bar = [x + 4.2 * way - 1.0, y - 5.0, 2.0, 10.0];
    canvas.panel(bar, 1.0, theme().text, opacity);
}

fn draw_state(canvas: &mut Canvas, (x, y): (f32, f32), awake: f32, opacity: f32) {
    let awake = awake.clamp(0.0, 1.0);
    if awake > 0.0 {
        for side in [-1.0, 1.0] {
            let bar = [x + 3.0 * side - 1.5, y - 5.5, 3.0, 11.0];
            canvas.panel(bar, 1.2, theme().text, opacity * awake);
        }
    }
    if awake < 1.0 {
        let mut path = PathBuilder::new();
        path.move_to(x - 3.8, y - 6.0);
        path.line_to(x + 6.0, y);
        path.line_to(x - 3.8, y + 6.0);
        path.close();
        if let Some(path) = path.finish() {
            canvas.fill(&path, theme().text, opacity * (1.0 - awake));
        }
    }
}

fn draw_cross(canvas: &mut Canvas, (x, y): (f32, f32), opacity: f32) {
    for way in [-1.0, 1.0] {
        let mut path = PathBuilder::new();
        path.move_to(x - 4.0, y - 4.0 * way);
        path.line_to(x + 4.0, y + 4.0 * way);
        if let Some(path) = path.finish() {
            canvas.stroke(&path, 2.0, theme().text, opacity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [(Act, bool); 5] = [
        (Act::Music, true),
        (Act::Timer, true),
        (Act::Timer, false),
        (Act::Film, true),
        (Act::Film, false),
    ];

    #[test]
    fn what_is_busy_comes_right_after_the_day_and_only_once() {
        let acts = |pages: Vec<Page>| -> Vec<(Option<Act>, bool)> {
            pages.iter().map(|page| (page.act, page.busy)).collect()
        };
        let ready = [Act::Timer, Act::Film];
        assert_eq!(
            acts(pages(&[Act::Music, Act::Timer], &ready)),
            [
                (None, false),
                (Some(Act::Music), true),
                (Some(Act::Timer), true),
                (Some(Act::Film), false)
            ]
        );
        assert_eq!(acts(pages(&[], &ready)).len(), 3);
    }

    #[test]
    fn every_button_is_inside_its_tile_and_alone_there() {
        let center = 960.0;
        let few = ALL.map(|(act, going)| (act, going, 1));
        let many = ALL.map(|(act, going)| (act, going, 2));
        for (act, going, screens) in few.into_iter().chain(many) {
            for touch in Touch::all(act, going, screens) {
                let [x, y, across, down] = touch.frame(center);
                assert!((x - center).abs() < TILE_SIZE.0 / 2.0 && x + across < center + 180.0);
                assert!(y > 0.0 && y + down < TILE_SIZE.1 - MARK_LOW * 2.0);
                let middle = middle_of(touch, center);
                assert_eq!(touch_at(middle, center, (act, going, screens)), Some(touch));
            }
        }
    }

    #[test]
    fn every_touch_has_its_own_warmth() {
        let mut all: Vec<usize> = ALL
            .into_iter()
            .flat_map(|(act, going)| Touch::all(act, going, 2))
            .map(Touch::index)
            .collect();
        all.sort_unstable();
        assert_eq!(all, (0..TOUCHES).collect::<Vec<_>>());
    }

    #[test]
    fn the_drop_leaves_the_notch_and_turns_around_at_the_right_edge() {
        let (center, width) = (960.0, 300.0);
        assert!(pod_center(center, width, 0.0, 0.0) < center + width / 2.0);
        let out = pod_center(center, width, 0.0, 1.0);
        assert!(out - POD_RADIUS >= center + width / 2.0 + COLLAPSED.ear);
        assert_eq!(pod_center(center, width, -1.0, 1.0), out);
        assert_eq!(pod_center(center, width, 1.0, 1.0), center * 2.0 - out);
        assert!(on_pod((out, 16.0), out) && !on_pod((center, 16.0), out));
    }
}
