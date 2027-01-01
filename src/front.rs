mod dial;
mod field;
mod pause;
mod porch;

use std::{
    f32::consts::FRAC_PI_2,
    time::{Duration, Instant},
};

use cosmic_text::Weight;
use tiny_skia::{Path, PathBuilder, Transform};

use crate::{
    agent::Secret,
    app::Key,
    canvas::{Canvas, star},
    clock::LocalTime,
    config::{
        COLLAPSED, LOCK_ALERTS, LOCK_FAREWELL, LOCK_HAZE, LOCK_HAZE_REACH, LOCK_PULL,
        LOCK_PULL_REST, LOCK_SHADE, PLAYERS_VISIBLE, Rgba, SWAY_GLIDE,
        lock_motion::{
            ALERT, CARD_AWAY, CARD_IN, CHARGE, CHIPS, COVER_AWAY, COVER_BIG, DATE_AWAY, DATE_IN,
            DIGITS_AWAY, DIGITS_IN, FACE, FIELD, HAZE, LEAVING, LINES, NAME, NOTCH, PICK, PULL,
            Pace, Row, SHACKLE,
        },
    },
    digits,
    glass::Cut,
    image::{Image, Picture},
    material::{Glass, PLAIN},
    music::{Track, Wish},
    notch,
    pam::Verdict,
    power::Power,
    sheet::{Frame, Sheet},
    slider::{Slider, share_of},
    soft,
    spring::Spring,
    text::{Align, Style, Text},
    theme::theme,
    wallpaper::Wallpaper,
    widgets::{circle, holds, outline, style},
};

use dial::{Dial, Pose, RISE};
use field::Field;
use pause::Pause;
use porch::Porch;

const INK: Rgba = [245, 245, 250, 255];
const GROUND: Rgba = [12, 12, 16, 255];
const GLASS: Rgba = [20, 20, 26, 255];
const TINT: f32 = 0.46;
const EDGE: f32 = 0.13;
const DATE_INK: (f32, f32) = (0.94, 0.8);
const DIGITS_INK: f32 = 1.25;
const CLOCK_EDGE: f32 = 16.0;
const SCREEN: (f32, f32) = (1920.0, 1080.0);
const UNITS: (f32, f32) = (0.6, 2.0);
const TIME_TALL: f32 = 330.0;
const DATE: (f32, f32) = (27.0, 108.0);
const TIME_TOP: f32 = 148.0;
const CLOCK_TOP: f32 = 92.0;
const CLOCK_RISE: f32 = 26.0;
const DAY: (f32, f32) = (33.7, 26.0);
const ALERT_SIZE: (f32, f32, f32) = (336.0, 62.0, 72.0);
const SONG: f32 = 46.0;
const SOURCE: f32 = 104.0;
const LINE_TALL: f32 = 5.0;
const LINE_WARM: f32 = 3.0;
const LINE_REACH: (f32, f32) = (6.0, 8.0);
const PLAYER_DRIFT: (f32, f32) = (5.0, 3.0);
const CHIP: (f32, f32, f32) = (118.0, 32.0, 24.0);
const SIDE_LINES: usize = 9;
const SIDE: (f32, f32) = (64.0, 84.0);
const SIDE_CARD: (f32, f32) = (20.0, 20.0);
const SIDE_FOOT: (f32, f32) = (28.0, 82.0);
const PULLED: (f32, f32) = (-0.12, 1.12);
const PULL_WAKES: f32 = 0.3;
const PULL_KEEPS: f32 = 0.7;
const CHIPS_FROM: f32 = 0.6;
const LEAN_STEPS: f32 = 8.0;
const WISHES: [Wish; 3] = [Wish::Previous, Wish::Toggle, Wish::Next];
const HINT_WORDS: &str = "Enter password";
const GONE: f32 = 0.004;

pub const CHECKING: &str = "Checking";
pub const REFUSED: &str = "That password is not right";
const CAPS: &str = "Caps Lock is on";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Asking,
    Checking,
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    Cover,
    Button(Wish),
    Player(u32),
    Line,
    Session(usize),
    Power(Power),
    Elsewhere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Music(Wish),
    Power(Power),
}

struct Alert {
    app: String,
    count: usize,
    since: Instant,
    y: Spring,
    shown: Spring,
}

struct Song {
    title: String,
    artist: String,
    app: String,
}

struct Hint {
    now: String,
    before: String,
    turned: Spring,
}

pub struct Front {
    name: String,
    face: Option<Picture>,
    time: LocalTime,
    charge: Option<(u32, bool)>,
    track: Option<Track>,
    cover: Option<Picture>,
    old_cover: Option<Picture>,
    covered: Spring,
    song: Option<Song>,
    old_song: Option<Song>,
    sung: Spring,
    way: f32,
    alerts: Vec<Alert>,
    secret: Secret,
    stage: Stage,
    woken: bool,
    settling: Option<f32>,
    farewell: Option<f32>,
    caps: bool,
    complaint: Option<String>,
    pause: Pause,
    hint: Hint,
    heat: [Spring; 3],
    hovered: Option<Spot>,
    shown: Spring,
    pull: Spring,
    haze: Spring,
    music: Spring,
    big: Spring,
    digits: [Spring; 4],
    digits_away: [Spring; 4],
    date: Spring,
    date_away: Spring,
    lines: [Spring; SIDE_LINES],
    charged: Spring,
    card_away: Spring,
    cover_away: Spring,
    picked: Spring,
    chips: Spring,
    slider: Slider,
    warm: Spring,
    face_in: Spring,
    name_in: Spring,
    field_in: Spring,
    field: Field,
    shackle: Spring,
    notch: Spring,
    porch: Option<Porch>,
    horizon: Glass,
}

pub struct View {
    size: (f32, f32),
    unit: f32,
    pub here: Spring,
    dial: Dial,
    sway: [Spring; 2],
    dates: [Option<Picture>; 2],
    turned: Spring,
    told: String,
    date: String,
    pub haze: Option<Image>,
    player: Option<Picture>,
    plates: Vec<Picture>,
    porch: [Option<Picture>; 2],
}

fn between(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

fn mix(from: Frame, to: Frame, share: f32) -> Frame {
    std::array::from_fn(|index| between(from[index], to[index], share))
}

fn clear(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

fn unit(spring: &Spring) -> f32 {
    clear(spring.value)
}

fn paced((response, damping): Pace) -> Spring {
    Spring::tuned(response, damping)
}

fn staged((first, later, damping): Row, index: usize) -> Spring {
    Spring::tuned(first + later * index as f32, damping)
}

fn shifted(sheet: &mut Sheet, (x, y): (f32, f32), draw: impl FnOnce(&mut Sheet)) {
    let before = sheet.shift;
    sheet.shift = (before.0 + x, before.1 + y);
    draw(sheet);
    sheet.shift = before;
}

fn ink(size: f32, weight: Weight, align: Align) -> Style {
    Style {
        floating: true,
        ..style(size, weight, INK, align)
    }
}

pub fn since(then: Instant) -> String {
    match then.elapsed().as_secs() / 60 {
        0 => "now".into(),
        minutes @ 1..60 => format!("{minutes}m"),
        minutes => format!("{}h", minutes / 60),
    }
}

fn write(text: &mut Text, words: &str, look: Style) -> Option<Picture> {
    let width = (text.width(words, look) + 8.0).ceil().max(1.0) as usize;
    let height = (look.size * 1.6).ceil() as usize;
    let mut pixels = vec![[0; 4]; width * height];
    let mut touched = Vec::new();
    let bytes = pixels.as_flattened_mut();
    let mut canvas = Canvas::new(bytes, width as u32, height as u32, &mut touched)?;
    let middle = (width as f32 / 2.0, height as f32 / 2.0);
    text.draw(&mut canvas, words, middle, look, 1.0);
    drop(canvas);
    Some(Picture::new(Image {
        pixels,
        width,
        height,
    }))
}

fn triangles((x, y): (f32, f32), reach: f32, way: f32) -> Option<Path> {
    let mut path = PathBuilder::new();
    for start in [-13.0, 0.0] {
        let tip = start + 12.5;
        path.move_to(x + way * start * reach, y - 8.0 * reach);
        path.line_to(x + way * tip * reach, y);
        path.line_to(x + way * start * reach, y + 8.0 * reach);
        path.close();
    }
    path.finish()
}

fn play((x, y): (f32, f32), reach: f32) -> Option<Path> {
    let mut path = PathBuilder::new();
    path.move_to(x - 7.0 * reach, y - 10.5 * reach);
    path.line_to(x + 11.0 * reach, y);
    path.line_to(x - 7.0 * reach, y + 10.5 * reach);
    path.close();
    path.finish()
}

impl View {
    pub fn new(size: (u32, u32), paper: Option<&Wallpaper>) -> Self {
        let size = (size.0 as f32, size.1 as f32);
        let scale = (size.0 / SCREEN.0).min(size.1 / SCREEN.1);
        let unit = scale.clamp(UNITS.0, UNITS.1);
        let glide = || paced(SWAY_GLIDE);
        let mut view = Self {
            size,
            unit,
            here: Spring::default(),
            dial: Dial::new(TIME_TALL * unit),
            sway: [glide(), glide()],
            dates: [None, None],
            turned: Spring::default(),
            told: String::new(),
            date: String::new(),
            haze: None,
            player: None,
            plates: Vec::new(),
            porch: [None, None],
        };
        view.turned.jump(1.0);
        if let Some(paper) = paper {
            view.hang(paper);
        }
        view
    }

    fn hang(&mut self, paper: &Wallpaper) {
        let small = |length: f32| (length as usize).div_ceil(LOCK_HAZE).max(1);
        let from = (paper.size.0 as usize, paper.size.1 as usize);
        let pixels = paper.pixels.as_chunks::<4>().0;
        let Some(mut haze) = soft::cover(pixels, from, (small(self.size.0), small(self.size.1)))
        else {
            return;
        };
        soft::blur(&mut haze, LOCK_HAZE_REACH);
        let share = (
            haze.width as f32 / self.size.0,
            haze.height as f32 / self.size.1,
        );
        let plate = |[x, y, width, height]: Frame| {
            let part = [x * share.0, y * share.1, width * share.0, height * share.1];
            soft::crop(&haze, part).map(Picture::new)
        };
        if !theme().glass.is_plain() {
            self.haze = Some(haze);
            return;
        }
        self.player = plate(self.player_frame(0.0, 0.0));
        self.plates = (0..LOCK_ALERTS)
            .filter_map(|index| plate(self.alert_frame(index as f32)))
            .collect();
        self.porch = [false, true].map(|right| plate(self.porch_frame(2, right)));
        self.haze = Some(haze);
    }

    fn middle(&self, [x, y, width, height]: Frame) -> Frame {
        let unit = self.unit;
        [
            self.size.0 / 2.0 + (x - SCREEN.0 / 2.0) * unit,
            self.size.1 - (SCREEN.1 - y) * unit,
            width * unit,
            height * unit,
        ]
    }

    fn player_frame(&self, awake: f32, big: f32) -> Frame {
        let small = [790.0, between(772.0, 622.0, awake), 340.0, 164.0];
        self.middle(mix(small, [780.0, 668.0, 360.0, 150.0], big))
    }

    fn cover_frame(&self, awake: f32, big: f32) -> Frame {
        let small = [810.0, between(792.0, 642.0, awake), 52.0, 52.0];
        self.middle(mix(small, [780.0, 286.0, 360.0, 360.0], big))
    }

    fn button_place(&self, index: usize, awake: f32, big: f32) -> (f32, f32) {
        let [x, y, width, height] = self.player_frame(awake, big);
        let across = (index as f32 - 1.0) * 64.0 * self.unit;
        (x + width / 2.0 + across, y + height - 29.0 * self.unit)
    }

    fn alert_frame(&self, y: f32) -> Frame {
        let unit = self.unit;
        [
            self.size.0 - (28.0 + ALERT_SIZE.0) * unit,
            (64.0 + ALERT_SIZE.2 * y) * unit,
            ALERT_SIZE.0 * unit,
            ALERT_SIZE.1 * unit,
        ]
    }

    fn chip_frame(&self, index: usize, count: usize, awake: f32) -> Frame {
        let unit = self.unit;
        let [x, y, width, _] = self.player_frame(awake, 0.0);
        let left = x + (width - CHIP.0 * count as f32 * unit) / 2.0;
        [
            left + CHIP.0 * index as f32 * unit,
            y - (CHIP.1 + 12.0) * unit,
            CHIP.0 * unit,
            CHIP.1 * unit,
        ]
    }

    pub fn point(&mut self, (x, y): (f32, f32)) {
        let share = |at: f32, length: f32| (at / length.max(1.0) * 2.0 - 1.0).clamp(-1.0, 1.0);
        self.sway[0].set_target(share(x, self.size.0));
        self.sway[1].set_target(share(y, self.size.1));
    }

    pub fn sway(&self) -> (f32, f32) {
        (self.sway[0].value, self.sway[1].value)
    }

    fn drift(&self, across: f32, down: f32) -> (f32, f32) {
        let (x, y) = self.sway();
        let placed = |away: f32| (away * self.unit * LEAN_STEPS).round() / LEAN_STEPS;
        (placed(-x * across), placed(-y * down))
    }

    pub fn tell(&mut self, time: &LocalTime, text: &mut Text) {
        let date = format!(
            "{}, {} {}",
            time.weekday_name(),
            time.month_name(),
            time.day
        );
        let told = format!("{} {date}", time.time_label());
        if told == self.told {
            return;
        }
        let first = std::mem::replace(&mut self.told, told).is_empty();
        let (hours, half) = time.time_parts();
        self.dial.tell(&hours, half, text);
        if self.date != date {
            let look = ink(DATE.0 * self.unit, Weight::SEMIBOLD, Align::Center);
            self.dates[1] = std::mem::replace(&mut self.dates[0], write(text, &date, look));
            self.date = date;
            if !first {
                self.turned.jump(0.0);
                self.turned.set_target(1.0);
            }
        }
    }

    pub fn step(&mut self, elapsed: f32) {
        self.here.step(elapsed);
        self.turned.step(elapsed);
        self.dial.step(elapsed);
        for sway in &mut self.sway {
            sway.step(elapsed);
        }
    }

    pub fn settled(&self) -> bool {
        self.here.settled()
            && self.turned.settled()
            && self.dial.settled()
            && self.sway.iter().all(Spring::settled)
    }
}

impl Front {
    pub fn new(name: String, time: LocalTime) -> Self {
        let mut front = Self {
            name,
            face: None,
            time,
            charge: None,
            track: None,
            cover: None,
            old_cover: None,
            covered: Spring::default(),
            song: None,
            old_song: None,
            sung: paced(PICK),
            way: 1.0,
            alerts: Vec::new(),
            secret: Secret::default(),
            stage: Stage::Asking,
            woken: false,
            settling: None,
            farewell: None,
            caps: false,
            complaint: None,
            pause: Pause::new(),
            hint: Hint {
                now: String::new(),
                before: String::new(),
                turned: Spring::default(),
            },
            heat: Default::default(),
            hovered: None,
            shown: paced(LEAVING),
            pull: paced(PULL),
            haze: paced(HAZE),
            music: paced(CARD_IN),
            big: paced(COVER_BIG),
            digits: std::array::from_fn(|index| staged(DIGITS_IN, index)),
            digits_away: std::array::from_fn(|index| staged(DIGITS_AWAY, index)),
            date: paced(DATE_IN),
            date_away: paced(DATE_AWAY),
            lines: std::array::from_fn(|index| staged(LINES, index)),
            charged: paced(CHARGE),
            card_away: paced(CARD_AWAY),
            cover_away: paced(COVER_AWAY),
            picked: paced(PICK),
            chips: paced(CHIPS),
            slider: Slider::default(),
            warm: Spring::default(),
            face_in: paced(FACE),
            name_in: paced(NAME),
            field_in: paced(FIELD),
            field: Field::new(),
            shackle: paced(SHACKLE),
            notch: paced(NOTCH),
            porch: None,
            horizon: PLAIN,
        };
        front.hint.turned.jump(1.0);
        front.covered.jump(1.0);
        front.sung.jump(1.0);
        front.notch.jump(1.0);
        front.notch.push(-9.0);
        front.arrive(1.0);
        front
    }

    fn arrive(&mut self, here: f32) {
        for spring in [&mut self.shown, &mut self.date, &mut self.charged]
            .into_iter()
            .chain(&mut self.digits)
            .chain(&mut self.lines)
        {
            spring.set_target(here);
        }
    }

    pub fn follow_horizon(&mut self, glass: Glass) {
        self.horizon = glass;
    }

    pub fn stand_guard(&mut self, sessions: Vec<String>, chosen: usize) {
        self.porch = Some(Porch::new(sessions, chosen));
    }

    pub fn session(&self) -> usize {
        self.porch.as_ref().map_or(0, Porch::chosen)
    }

    pub fn choose_next_session(&mut self) {
        if let Some(porch) = self.porch.as_mut().filter(|_| self.stage == Stage::Asking) {
            porch.choose_next();
        }
    }

    pub fn complain(&mut self, words: &str) {
        self.wake();
        self.complaint = Some(words.into());
        self.say();
    }

    pub fn time(&self) -> &LocalTime {
        &self.time
    }

    pub fn set_face(&mut self, face: Option<Picture>) {
        self.face = face;
    }

    pub fn set_time(&mut self, time: LocalTime) {
        self.time = time;
    }

    pub fn set_charge(&mut self, charge: Option<(u32, bool)>) {
        self.charge = charge;
    }

    pub fn set_track(&mut self, track: Option<Track>) {
        self.music.set_target(f32::from(track.is_some()));
        if let Some(track) = &track {
            self.follow_song(track);
        }
        if track.is_none() {
            self.big.set_target(0.0);
        }
        if track.is_some() {
            self.track = track;
        }
    }

    fn follow_song(&mut self, track: &Track) {
        let index = |track: &Track| track.players.iter().position(|it| it.0 == track.key);
        let (now, before) = (index(track), self.track.as_ref().and_then(index));
        self.way = if now < before { -1.0 } else { 1.0 };
        let spot = now.unwrap_or(0).min(PLAYERS_VISIBLE - 1) as f32;
        if self.chips.value <= GONE {
            self.picked.jump(spot);
        }
        self.picked.set_target(spot);
        if let Some(before) = &self.track {
            self.slider.follow(before, track);
        }
        let (title, artist, app) = (&track.song.title, &track.song.artist, track.app());
        let same = |song: &Song| song.title == *title && song.artist == *artist && song.app == app;
        if self.song.as_ref().is_some_and(same) {
            return;
        }
        let song = Song {
            title: title.clone(),
            artist: artist.clone(),
            app: app.to_owned(),
        };
        self.old_song = self.song.replace(song);
        self.sung.jump(f32::from(self.old_song.is_none()));
        self.sung.set_target(1.0);
    }

    fn players(&self) -> &[(u32, String)] {
        let players = self.track.as_ref().map_or(&[][..], |track| &track.players);
        &players[..players.len().min(PLAYERS_VISIBLE)]
    }

    pub fn set_cover(&mut self, cover: Option<Image>) {
        self.old_cover = std::mem::replace(&mut self.cover, cover.map(Picture::new));
        self.covered.jump(0.0);
        self.covered.set_target(1.0);
        if self.cover.is_none() {
            self.big.set_target(0.0);
        }
    }

    pub fn is_playing(&self) -> bool {
        self.track
            .as_ref()
            .is_some_and(|track| track.playing && self.music.target() > 0.0)
    }

    pub fn note(&mut self, app: String) {
        let known = self.alerts.iter().position(|alert| alert.app == app);
        let mut alert = known.map_or_else(
            || Alert {
                app,
                count: 0,
                since: Instant::now(),
                y: Spring::default(),
                shown: paced(ALERT),
            },
            |index| self.alerts.remove(index),
        );
        alert.count += 1;
        alert.since = Instant::now();
        self.alerts.insert(0, alert);
        self.alerts.truncate(LOCK_ALERTS * 2);
        for (index, alert) in self.alerts.iter_mut().enumerate() {
            alert.y.set_target(index as f32);
            alert.shown.set_target(f32::from(index < LOCK_ALERTS));
        }
    }

    pub fn is_awake(&self) -> bool {
        self.woken
    }

    pub fn is_checking(&self) -> bool {
        self.stage == Stage::Checking
    }

    pub fn wake(&mut self) {
        if self.stage != Stage::Open {
            self.woken = true;
            self.settling = None;
            self.pull.set_target(1.0);
            self.field.open(self.stage == Stage::Asking);
        }
    }

    pub fn rest(&mut self) {
        if self.stage == Stage::Asking {
            self.empty();
            self.woken = false;
            self.settling = None;
            self.complaint = None;
            self.pull.set_target(0.0);
            self.big.set_target(0.0);
            self.field.open(false);
            self.say();
        }
    }

    pub fn pull(&mut self, steps: f32) {
        if self.stage == Stage::Asking {
            let pulled = self.pull.target() + steps * LOCK_PULL;
            self.pull.set_target(pulled.clamp(PULLED.0, PULLED.1));
            self.settling = Some(LOCK_PULL_REST);
        }
    }

    pub fn blink(&mut self) {
        self.field.blink();
    }

    fn empty(&mut self) {
        self.secret = Secret::default();
        self.count();
    }

    fn count(&mut self) {
        self.field.count(self.secret.letters());
    }

    pub fn hold(&mut self, caps: bool) {
        self.caps = caps;
        self.say();
    }

    fn say(&mut self) {
        let words = match (&self.stage, &self.complaint) {
            (Stage::Checking, _) => CHECKING,
            (Stage::Asking, _) if self.pause.is_on() => pause::WORDS,
            (_, Some(complaint)) => complaint,
            _ if self.caps => CAPS,
            _ => "",
        };
        if words != self.hint.now {
            let words = words.to_owned();
            self.hint.before = std::mem::replace(&mut self.hint.now, words);
            self.hint.turned.jump(0.0);
            self.hint.turned.set_target(1.0);
        }
    }

    pub fn key(&mut self, key: Key) -> Option<Secret> {
        if self.stage != Stage::Asking {
            return None;
        }
        if key == Key::Close {
            self.rest();
            return None;
        }
        let woken = !self.is_awake();
        self.wake();
        self.count_down(Instant::now());
        match key {
            Key::Press if self.pause.is_on() => return None,
            Key::Letter(letter) => self.secret.push(letter.encode_utf8(&mut [0; 4])),
            Key::Space if !woken => self.secret.push(" "),
            Key::Erase => self.secret.erase(),
            Key::Control('u') => self.empty(),
            Key::Press if !self.secret.is_empty() => {
                self.stage = Stage::Checking;
                self.field.check();
                self.complaint = None;
                self.say();
                return Some(std::mem::take(&mut self.secret));
            }
            _ => return None,
        }
        self.complaint = None;
        self.say();
        self.count();
        None
    }

    pub fn answer(&mut self, verdict: Verdict) {
        match verdict {
            Verdict::Right => {
                self.stage = Stage::Open;
                self.complaint = None;
                self.field.accept();
                self.shackle.set_target(1.0);
                self.notch.push(7.0);
                self.farewell = Some(LOCK_FAREWELL);
            }
            Verdict::Wrong(word) => {
                self.stage = Stage::Asking;
                self.pause.miss(Instant::now());
                let plain = || (!self.pause.is_on()).then(|| REFUSED.into());
                self.complaint = word.or_else(plain);
                self.secret = Secret::default();
                self.field.refuse();
            }
            Verdict::Broken(_) => {
                self.stage = Stage::Asking;
                self.field.calm();
            }
        }
        self.say();
    }

    pub fn next_count(&self) -> Option<Duration> {
        self.pause.next(Instant::now())
    }

    pub fn count_down(&mut self, now: Instant) {
        self.pause.count(now);
        self.say();
    }

    pub fn is_gone(&self) -> bool {
        let gone = |spring: &Spring| spring.value < GONE;
        self.stage == Stage::Open
            && self.farewell.is_none()
            && gone(&self.shown)
            && gone(&self.haze)
    }

    pub fn haze(&self) -> f32 {
        unit(&self.haze)
    }

    pub fn covered(&self) -> f32 {
        self.covered.value.clamp(0.0, 1.0)
    }

    pub fn album(&self) -> f32 {
        unit(&self.big) * unit(&self.haze)
    }

    pub fn shade(&self) -> Rgba {
        let [r, g, b, _] = GROUND;
        [r, g, b, (self.haze() * LOCK_SHADE * 255.0).round() as u8]
    }

    fn player_frame(&self, view: &View) -> Frame {
        view.player_frame(self.card_away.value, self.big.value)
    }

    fn cover_frame(&self, view: &View) -> Frame {
        view.cover_frame(self.cover_away.value, self.big.value)
    }

    fn button_place(&self, view: &View, index: usize) -> (f32, f32) {
        view.button_place(index, self.card_away.value, self.big.value)
    }

    pub fn spot_at(&self, view: &View, at: (f32, f32)) -> Spot {
        if view.here.target() == 0.0 {
            return Spot::Elsewhere;
        }
        if let Some(spot) = self
            .porch
            .as_ref()
            .and_then(|porch| porch.spot_at(view, at))
        {
            return spot;
        }
        if self.music.target() == 0.0 {
            return Spot::Elsewhere;
        }
        if self.cover.is_some() && holds(self.cover_frame(view), at) {
            return Spot::Cover;
        }
        if self.chips.target() > 0.0 {
            let players = self.players();
            for (index, (key, _)) in players.iter().enumerate() {
                let frame = view.chip_frame(index, players.len(), self.card_away.value);
                if holds(frame, at) {
                    return Spot::Player(*key);
                }
            }
        }
        for (index, wish) in WISHES.into_iter().enumerate() {
            let (x, y) = self.button_place(view, index);
            let reach = 24.0 * view.unit;
            if holds([x - reach, y - reach, reach * 2.0, reach * 2.0], at) && self.can(wish) {
                return Spot::Button(wish);
            }
        }
        let track = self.track.as_ref().filter(|track| track.seeks);
        if track.and_then(share_of).is_some() {
            let [x, y, width, height] = self.line_frame(view);
            let (across, down) = (LINE_REACH.0 * view.unit, LINE_REACH.1 * view.unit);
            let whole = [
                x - across,
                y - down,
                width + across * 2.0,
                height + down * 2.0,
            ];
            if holds(whole, at) {
                return Spot::Line;
            }
        }
        Spot::Elsewhere
    }

    fn line_frame(&self, view: &View) -> Frame {
        let [x, y, width, _] = self.player_frame(view);
        let unit = view.unit;
        let down = between(92.0, 76.0, self.big.value) * unit;
        [
            x + 22.0 * unit,
            y + down,
            width - 44.0 * unit,
            LINE_TALL * unit,
        ]
    }

    pub fn holds_line(&self) -> bool {
        self.slider.is_held()
    }

    pub fn hold_line(&mut self, view: &View, x: f32) {
        let [left, _, width, _] = self.line_frame(view);
        let aside = view.drift(PLAYER_DRIFT.0, PLAYER_DRIFT.1).0;
        if let Some(track) = self.track.as_ref().filter(|_| self.stage != Stage::Open) {
            self.slider.hold(track, (x - left - aside) / width);
            self.warm.set_target(1.0);
        }
    }

    pub fn release_line(&mut self) -> Option<Wish> {
        let track = self.track.as_mut()?;
        let place = self.slider.release(track)?;
        track.place = Some((place, Instant::now()));
        Some(Wish::Seek(track.key, place))
    }

    fn can(&self, wish: Wish) -> bool {
        self.track.as_ref().is_some_and(|track| match wish {
            Wish::Previous => track.goes_back,
            Wish::Next => track.goes_on,
            _ => true,
        })
    }

    pub fn point(&mut self, spot: Option<Spot>) -> bool {
        if spot == self.hovered {
            return false;
        }
        self.hovered = spot;
        for (heat, wish) in self.heat.iter_mut().zip(WISHES) {
            heat.set_target(f32::from(spot == Some(Spot::Button(wish))));
        }
        self.warm.set_target(f32::from(spot == Some(Spot::Line)));
        if let Some(porch) = &mut self.porch {
            porch.point(spot);
        }
        true
    }

    pub fn press(&mut self, spot: Spot) -> Option<Order> {
        if self.stage == Stage::Open {
            return None;
        }
        match spot {
            Spot::Elsewhere => self.wake(),
            Spot::Cover => {
                self.wake();
                self.big.set_target(1.0 - self.big.target());
            }
            Spot::Line => {}
            Spot::Button(wish) => return Some(Order::Music(wish)),
            Spot::Player(key) => return Some(Order::Music(Wish::Pick(key))),
            Spot::Session(_) | Spot::Power(_) if self.stage != Stage::Asking => {}
            Spot::Session(index) => {
                if let Some(porch) = &mut self.porch {
                    porch.choose(index);
                }
            }
            Spot::Power(power) => {
                let sure = self.porch.as_mut().is_some_and(|porch| porch.press(power));
                return sure.then_some(Order::Power(power));
            }
        }
        None
    }

    fn settle_pull(&mut self, elapsed: f32) {
        if let Some(left) = &mut self.settling {
            *left -= elapsed;
            if *left <= 0.0 {
                let enough = if self.woken { PULL_KEEPS } else { PULL_WAKES };
                if self.pull.target() > enough {
                    self.wake();
                } else {
                    self.rest();
                }
            }
        }
        if let Some(left) = &mut self.farewell {
            *left -= elapsed;
            if *left <= 0.0 {
                self.farewell = None;
                self.arrive(0.0);
                self.haze.retune(LEAVING.0, LEAVING.1);
                self.pull.set_target(0.0);
                self.music.set_target(0.0);
                self.big.set_target(0.0);
            }
        }
    }

    fn follow_pull(&mut self) {
        let pulled = self.pull.value;
        let leaving = self.stage == Stage::Open && self.farewell.is_none();
        let away = if leaving {
            0.0
        } else {
            pulled.clamp(-0.2, 1.2)
        };
        for spring in self.digits_away.iter_mut().chain([
            &mut self.date_away,
            &mut self.card_away,
            &mut self.cover_away,
        ]) {
            spring.set_target(away);
        }
        let person = ((away - 0.12) / 0.88).clamp(0.0, 1.1);
        for spring in [&mut self.face_in, &mut self.name_in, &mut self.field_in] {
            spring.set_target(person);
        }
        self.haze.set_target(clear(away));
        let crowd = self.players().len() > 1 && self.music.target() > 0.0;
        let chosen = crowd && away > CHIPS_FROM && self.big.target() == 0.0;
        self.chips.set_target(f32::from(chosen));
    }

    pub fn step(&mut self, elapsed: f32) {
        self.settle_pull(elapsed);
        self.pull.step(elapsed);
        self.follow_pull();
        for spring in self.springs_mut() {
            spring.step(elapsed);
        }
        self.field.step(elapsed);
        for alert in &mut self.alerts {
            alert.y.step(elapsed);
            alert.shown.step(elapsed);
        }
        self.alerts
            .retain(|alert| alert.shown.target() > 0.0 || alert.shown.value > GONE);
        if self.music.rests_at(false) && self.stage != Stage::Open {
            self.track = None;
            self.song = None;
            self.old_song = None;
        }
    }

    fn springs_mut(&mut self) -> impl Iterator<Item = &mut Spring> {
        [
            &mut self.covered,
            &mut self.sung,
            &mut self.hint.turned,
            &mut self.shown,
            &mut self.haze,
            &mut self.music,
            &mut self.big,
            &mut self.date,
            &mut self.date_away,
            &mut self.charged,
            &mut self.card_away,
            &mut self.cover_away,
            &mut self.picked,
            &mut self.chips,
            &mut self.slider.slip,
            &mut self.warm,
            &mut self.face_in,
            &mut self.name_in,
            &mut self.field_in,
            &mut self.shackle,
            &mut self.notch,
        ]
        .into_iter()
        .chain(self.pause.springs_mut())
        .chain(&mut self.digits)
        .chain(&mut self.digits_away)
        .chain(&mut self.lines)
        .chain(&mut self.heat)
        .chain(self.porch.iter_mut().flat_map(Porch::springs_mut))
    }

    pub fn settled(&self) -> bool {
        let springs = [
            &self.covered,
            &self.sung,
            &self.hint.turned,
            &self.shown,
            &self.pull,
            &self.haze,
            &self.music,
            &self.big,
            &self.date,
            &self.date_away,
            &self.charged,
            &self.card_away,
            &self.cover_away,
            &self.picked,
            &self.chips,
            &self.slider.slip,
            &self.warm,
            &self.face_in,
            &self.name_in,
            &self.field_in,
            &self.shackle,
            &self.notch,
        ];
        let alerts = self
            .alerts
            .iter()
            .flat_map(|alert| [&alert.y, &alert.shown]);
        self.settling.is_none()
            && self.farewell.is_none()
            && self.field.settled()
            && springs
                .into_iter()
                .chain(self.pause.springs())
                .chain(&self.digits)
                .chain(&self.digits_away)
                .chain(&self.lines)
                .chain(&self.heat)
                .chain(alerts)
                .chain(self.porch.iter().flat_map(Porch::springs))
                .all(Spring::settled)
    }

    pub fn draw(&self, sheet: &mut Sheet, view: &View) {
        let here = unit(&view.here);
        sheet.opacity = unit(&self.shown);
        self.draw_clock(sheet, view);
        self.draw_notch(sheet, view);
        sheet.opacity = unit(&self.shown) * here;
        if here > 0.0 {
            self.draw_side(sheet, view);
            self.draw_alerts(sheet, view);
            self.draw_player(sheet, view);
            self.draw_person(sheet, view);
            self.draw_porch(sheet, view);
        }
        sheet.opacity = 1.0;
    }

    fn draw_clock(&self, sheet: &mut Sheet, view: &View) {
        let unit = view.unit;
        let glass = theme().glass;
        let before = sheet.opacity;
        let (date_ink, digits_ink) = if glass.is_plain() {
            (DATE_INK.0, 1.0)
        } else {
            self.glaze_clock(sheet, view);
            (
                DATE_INK.1,
                (glass.ink() * DIGITS_INK / digits::FAINTEST).min(1.0),
            )
        };
        let away = self.date_away.value;
        let turned = clear(view.turned.value);
        let scale = between(1.0, 0.62, away);
        let middle = (DATE.1 - CLOCK_RISE * away - 34.0 * (1.0 - self.date.value)) * unit;
        let (aside, _) = view.drift(4.0, 0.0);
        for (picture, share) in view.dates.iter().zip([turned, 1.0 - turned]) {
            if let Some(picture) = picture {
                let width = picture.image.width as f32 * scale;
                let height = picture.image.height as f32 * scale;
                let left = (view.size.0 - width) / 2.0 + aside;
                let frame = [left, middle - height / 2.0, width, height];
                let shown = date_ink * share * clear(self.date.value);
                sheet.picture(picture, frame, 0.0, shown);
            }
        }
        let (aside, _) = view.drift(6.0, 0.0);
        let pose = Pose {
            center: view.size.0 / 2.0 + aside,
            top: (CLOCK_TOP - CLOCK_RISE * away) * unit,
            gap: (TIME_TOP - CLOCK_TOP) * unit,
            unit,
        };
        sheet.opacity = before * digits_ink;
        view.dial
            .draw(sheet, &pose, &self.digits, &self.digits_away);
        sheet.opacity = before;
    }

    fn glaze_clock(&self, sheet: &mut Sheet, view: &View) {
        let unit = view.unit;
        let late = self.digits.iter().map(|digit| 1.0 - digit.value);
        let late = late.fold(0.0, f32::max) * RISE;
        let width = view.dial.width().max(400.0 * unit) + CLOCK_EDGE * 2.0 * unit;
        let top = DATE.1 - DATE.0 - CLOCK_RISE - CLOCK_EDGE;
        let bottom = TIME_TOP + TIME_TALL + late + CLOCK_EDGE;
        let left = (view.size.0 - width) / 2.0;
        let frame = [left, top * unit, width, (bottom - top) * unit];
        sheet.glaze(frame, 0.0, Cut::Drawn);
    }

    fn draw_notch(&self, sheet: &mut Sheet, view: &View) {
        let center = (view.size.0 / 2.0, 0.0);
        let swell = self.notch.value;
        let grown = Transform::from_translate(-center.0, 0.0)
            .post_scale(swell, 1.0 + (swell - 1.0) * 0.5)
            .post_translate(center.0, 0.0);
        let horizon = self.horizon;
        let shape = notch::resting(center.0);
        let shape = shape.and_then(|path| path.transform(grown));
        let [r, g, b, mut solid] = theme().panel;
        if !horizon.is_plain() {
            let (width, height) = (COLLAPSED.width * swell, COLLAPSED.height * swell);
            let aside = width / 2.0 + COLLAPSED.ear * swell + 2.0;
            let around = [center.0 - aside, 0.0, aside * 2.0, height + 2.0];
            sheet.glaze(around, 0.0, Cut::Drawn);
            solid = (horizon.ink() * 255.0).round() as u8;
        }
        sheet.path(shape, None, [r, g, b, solid], 1.0);
        let (body, shackle) = notch::padlock((center.0, 16.0), self.shackle.value);
        sheet.panel(body, 2.2, INK, 1.0);
        sheet.path(shackle, Some(1.8), INK, 1.0);
    }

    fn draw_side(&self, sheet: &mut Sheet, view: &View) {
        let unit = view.unit;
        let carded = !theme().glass.is_plain();
        let (edge, radius) = (SIDE_CARD.0 * unit, SIDE_CARD.1 * unit);
        let wide = DAY.0 * 7.0 * unit;
        let top = SIDE.1 * unit;
        let left = if carded {
            view.size.0 - view.alert_frame(0.0)[0] - ALERT_SIZE.0 * unit + edge
        } else {
            SIDE.0 * unit
        };
        let before = sheet.opacity;
        let line = |sheet: &mut Sheet, index: usize, draw: &dyn Fn(&mut Sheet)| {
            let index = index.min(SIDE_LINES - 1);
            let shown = self.lines[index].value;
            let come = self.lines[if carded { 0 } else { index }].value;
            let (x, y) = view.drift(3.0, 2.0);
            sheet.opacity = before * clear(shown * 1.2 - 0.1);
            shifted(sheet, (x - 70.0 * (1.0 - come) * unit, y), draw);
            sheet.opacity = before;
        };
        let place = |index: u32| {
            let (column, row) = ((index % 7) as f32, (index / 7) as f32);
            (
                left + (column + 0.5) * DAY.0 * unit,
                top + (40.0 + row * DAY.1) * unit,
            )
        };
        let first = 7 + self.time.first_weekday();
        let days = self.time.days_in_month();
        let (_, last) = place(first + days - 1);
        let foot = if self.charge.is_some() {
            SIDE_FOOT.1
        } else {
            SIDE_FOOT.0
        };
        let look = ink(15.0 * unit, Weight::SEMIBOLD, Align::Start);
        line(sheet, 0, &|sheet| {
            if carded {
                let tall = last + foot * unit - top + edge;
                let frame = [left - edge, top - edge, wide + edge * 2.0, tall];
                self.glass(sheet, frame, radius, None);
            }
            sheet.text(self.time.month_name(), (left, top + 9.0 * unit), look, 1.0);
        });
        let look = ink(14.0 * unit, Weight::MEDIUM, Align::Center);
        line(sheet, 1, &|sheet| {
            for (index, letter) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
                sheet.text(letter, place(index as u32), look, 0.5);
            }
        });
        for week in 1..=(first + days - 1) / 7 {
            line(sheet, 1 + week as usize, &|sheet| {
                for spot in (week * 7).max(first)..(week * 7 + 7).min(first + days) {
                    let (day, at) = (spot + 1 - first, place(spot));
                    let look = if day == self.time.day {
                        sheet.path(circle(at, 13.0 * unit), None, INK, 1.0);
                        Style {
                            weight: Weight::SEMIBOLD,
                            color: GLASS,
                            ..look
                        }
                    } else {
                        look
                    };
                    sheet.text(&day.to_string(), at, look, 1.0);
                }
            });
        }
        let Some((percent, plugged)) = self.charge else {
            return;
        };
        let y = last + 42.0 * unit;
        let words = if plugged {
            format!("Laptop {percent}%, charging")
        } else {
            format!("Laptop {percent}%")
        };
        let look = ink(15.0 * unit, Weight::SEMIBOLD, Align::Start);
        line(sheet, SIDE_LINES - 1, &|sheet| {
            sheet.text(&words, (left, y), look, 1.0);
            let line = [left, y + 17.0 * unit, wide, 5.0 * unit];
            bar(sheet, line, percent as f32 / 100.0 * self.charged.value);
        });
    }

    fn draw_alerts(&self, sheet: &mut Sheet, view: &View) {
        let unit = view.unit;
        let before = sheet.opacity;
        for alert in &self.alerts {
            let shown = alert.shown.value;
            sheet.opacity = before * clear(shown * 1.2 - 0.1);
            let mut frame = view.alert_frame(alert.y.value);
            let (x, y) = view.drift(3.0, 2.0);
            frame[0] += x + (1.0 - shown) * 110.0 * unit;
            frame[1] += y;
            let slot = (alert.y.value.round().max(0.0) as usize).min(LOCK_ALERTS - 1);
            self.glass(sheet, frame, 17.0 * unit, view.plates.get(slot));
            let [x, y, width, height] = frame;
            let middle = y + height / 2.0;
            let badge = [
                x + 14.0 * unit,
                middle - 16.0 * unit,
                32.0 * unit,
                32.0 * unit,
            ];
            sheet.panel(badge, 9.0 * unit, INK, 0.16);
            let letter: String = alert.app.chars().take(1).collect();
            let look = ink(14.0 * unit, Weight::SEMIBOLD, Align::Center);
            sheet.text(&letter.to_uppercase(), (x + 30.0 * unit, middle), look, 1.0);
            let start = x + 58.0 * unit;
            let look = ink(14.0 * unit, Weight::SEMIBOLD, Align::Start);
            let room = width - 120.0 * unit;
            sheet.text_within(&alert.app, (start, middle - 10.0 * unit), look, room, 1.0);
            let words = match alert.count {
                1 => "1 notification".into(),
                count => format!("{count} notifications"),
            };
            let look = ink(14.0 * unit, Weight::MEDIUM, Align::Start);
            sheet.text(&words, (start, middle + 10.0 * unit), look, 0.72);
            let look = ink(13.0 * unit, Weight::MEDIUM, Align::End);
            let end = (x + width - 16.0 * unit, middle - 10.0 * unit);
            sheet.text(&since(alert.since), end, look, 0.6);
        }
        sheet.opacity = before;
    }

    fn glass(&self, sheet: &mut Sheet, frame: Frame, radius: f32, plate: Option<&Picture>) {
        if let Some(plate) = plate {
            sheet.picture(plate, frame, radius, 1.0 - self.haze());
        }
        let glass = theme().glass;
        let tint = if glass.is_plain() {
            TINT
        } else {
            sheet.glaze(frame, radius, Cut::Faded);
            glass.ink()
        };
        sheet.panel(frame, radius, GLASS, tint);
        let edge = EDGE * (1.0 - glass.share * glass.liquid);
        let [x, y, width, height] = frame;
        let inside = [x + 0.5, y + 0.5, width - 1.0, height - 1.0];
        sheet.path(outline(inside, radius), Some(1.0), INK, edge);
    }

    fn draw_player(&self, sheet: &mut Sheet, view: &View) {
        let Some(track) = &self.track else {
            return;
        };
        let before = sheet.opacity;
        let arrived = self.music.value;
        let rise = (1.0 - arrived) * 150.0 * view.unit;
        sheet.opacity *= clear(arrived * 1.2 - 0.1);
        let (x, y) = view.drift(PLAYER_DRIFT.0, PLAYER_DRIFT.1);
        shifted(sheet, (x, y + rise), |sheet| {
            self.draw_chips(sheet, view);
            self.draw_card(sheet, view, track);
            self.draw_cover(sheet, view);
        });
        sheet.opacity = before;
    }

    fn draw_chips(&self, sheet: &mut Sheet, view: &View) {
        let (shown, players) = (self.chips.value, self.players());
        if shown <= 0.0 || players.is_empty() {
            return;
        }
        let before = sheet.opacity;
        let scale = view.unit;
        sheet.opacity *= clear(shown * 1.2 - 0.1);
        let count = players.len();
        let place = |index| view.chip_frame(index, count, self.card_away.value);
        let [x, y, width, height] = place(0);
        let y = y + (1.0 - shown) * 20.0 * scale;
        let whole = [x, y, width * count as f32, height];
        self.glass(sheet, whole, height / 2.0, None);
        let gap = (CHIP.1 - CHIP.2) / 2.0 * scale;
        let left = x + width * self.picked.value + gap;
        let pill = [left, y + gap, width - gap * 2.0, CHIP.2 * scale];
        sheet.panel(pill, CHIP.2 / 2.0 * scale, INK, 0.2);
        let look = ink(13.0 * scale, Weight::SEMIBOLD, Align::Center);
        for (index, (key, app)) in players.iter().enumerate() {
            let near = clear(1.0 - (index as f32 - self.picked.value).abs());
            let heat = f32::from(self.hovered == Some(Spot::Player(*key)));
            let at = (x + width * (index as f32 + 0.5), y + height / 2.0);
            let room = width - 24.0 * scale;
            let strength = between(0.6 + 0.2 * heat, 1.0, near);
            sheet.text_within(app, at, look, room, strength);
        }
        sheet.opacity = before;
    }

    fn draw_card(&self, sheet: &mut Sheet, view: &View, track: &Track) {
        let (scale, big) = (view.unit, self.big.value);
        let frame = self.player_frame(view);
        self.glass(sheet, frame, 24.0 * scale, view.player.as_ref());
        let [x, y, width, _] = frame;
        let covered = self.cover.is_some() || self.old_cover.is_some();
        let start = if covered {
            between(86.0, 22.0, big)
        } else {
            22.0
        };
        let top = y + between(35.0, 27.0, big) * scale;
        let room = width - (start + 20.0) * scale;
        let start = x + start * scale;
        let sung = self.sung.value;
        let words = [start - 4.0 * scale, y, room + 8.0 * scale, 74.0 * scale];
        sheet.within(words, |sheet| {
            for (song, away) in [(&self.old_song, -sung), (&self.song, 1.0 - sung)] {
                let shown = clear(1.0 - away.abs() * 1.8);
                let (Some(song), true) = (song, shown > 0.0) else {
                    continue;
                };
                let start = start + away * self.way * SONG * scale;
                let look = ink(16.0 * scale, Weight::SEMIBOLD, Align::Start);
                sheet.text_within(&song.title, (start, top), look, room, shown);
                let look = ink(15.0 * scale, Weight::MEDIUM, Align::Start);
                let below = (start, top + 22.0 * scale);
                let short = room - SOURCE * scale;
                sheet.text_within(&song.artist, below, look, short, 0.7 * shown);
                let look = ink(13.0 * scale, Weight::MEDIUM, Align::End);
                let end = (start + room, below.1);
                let shown = 0.5 * shown * (1.0 - clear(self.chips.value));
                sheet.text_within(&song.app, end, look, SOURCE * scale - 10.0 * scale, shown);
            }
        });
        if let Some(share) = self.slider.share(track) {
            let [x, y, width, height] = self.line_frame(view);
            let more = LINE_WARM * scale * clear(self.warm.value);
            bar(sheet, [x, y - more / 2.0, width, height + more], share);
        }
        for (index, wish) in WISHES.into_iter().enumerate() {
            let at = self.button_place(view, index);
            let heat = clear(self.heat[index].value);
            sheet.path(circle(at, 21.0 * scale), None, INK, 0.12 * heat);
            let strength = if self.can(wish) { 1.0 } else { 0.35 };
            let reach = scale * (1.0 + 0.06 * heat);
            match wish {
                Wish::Previous => sheet.path(triangles(at, reach, -1.0), None, INK, strength),
                Wish::Next => sheet.path(triangles(at, reach, 1.0), None, INK, strength),
                _ if track.playing => {
                    for side in [-8.0, 2.0] {
                        let bar = [
                            at.0 + side * reach,
                            at.1 - 11.0 * reach,
                            6.0 * reach,
                            22.0 * reach,
                        ];
                        sheet.panel(bar, 1.6 * reach, INK, 1.0);
                    }
                }
                _ => sheet.path(play(at, reach), None, INK, 1.0),
            }
        }
    }

    fn draw_cover(&self, sheet: &mut Sheet, view: &View) {
        let (scale, big) = (view.unit, self.big.value);
        let cover = self.cover_frame(view);
        let round = between(10.0, 24.0, big) * scale;
        sheet.cast(cover, round, (26.0 * scale, 60.0 * scale), 0.4 * clear(big));
        let fresh = clear(self.covered.value);
        let [x, y, width, height] = cover;
        sheet.within(cover, |sheet| {
            for (picture, away) in [(&self.old_cover, -fresh), (&self.cover, 1.0 - fresh)] {
                if let Some(picture) = picture {
                    let small = 0.06 * away.abs();
                    let frame = [
                        x + (away * self.way * 0.7 + small) * width,
                        y + small * height,
                        width * (1.0 - small * 2.0),
                        height * (1.0 - small * 2.0),
                    ];
                    let shown = clear(1.0 - away.abs() * 1.15);
                    sheet.picture(picture, frame, round, shown);
                }
            }
        });
    }

    fn draw_porch(&self, sheet: &mut Sheet, view: &View) {
        let Some(porch) = &self.porch else {
            return;
        };
        let before = sheet.opacity;
        let shown = self.lines[SIDE_LINES - 1].value;
        sheet.opacity = before * clear(shown * 1.2 - 0.1);
        shifted(sheet, (0.0, 40.0 * (1.0 - shown) * view.unit), |sheet| {
            porch.draw(sheet, view, |sheet, frame, side| {
                self.glass(sheet, frame, frame[3] / 2.0, view.porch[side].as_ref());
            });
        });
        sheet.opacity = before;
    }

    fn draw_person(&self, sheet: &mut Sheet, view: &View) {
        let arrived = [&self.face_in, &self.name_in, &self.field_in];
        if arrived.iter().all(|spring| spring.value <= 0.0) {
            return;
        }
        let before = sheet.opacity;
        let (scale, done) = (view.unit, self.field.accepted());
        let top = 830.0 + 12.0 * self.big.value;
        let [x, y, ..] = view.middle([SCREEN.0 / 2.0, top, 0.0, 0.0]);

        let come = self.face_in.value;
        sheet.opacity = before * clear(come * 1.3 - 0.2);
        let reach = scale * between(0.5, 1.0, come) * (1.0 + 0.12 * done);
        let face = (x, y + (38.0 + 70.0 * (1.0 - come)) * scale);
        sheet.path(circle(face, 38.0 * reach), None, GROUND, 1.0);
        sheet.path(circle(face, 37.5 * reach), Some(1.0), INK, 0.18);
        if let Some(picture) = &self.face {
            let round = 37.0 * reach;
            let frame = [face.0 - round, face.1 - round, round * 2.0, round * 2.0];
            sheet.picture(picture, frame, round, 1.0);
        } else {
            let mark = star(face, 18.0 * reach * (1.0 + 0.35 * done), done * FRAC_PI_2);
            sheet.path(mark, None, theme().accent, 1.0);
        }

        let come = self.name_in.value;
        sheet.opacity = before * clear(come * 1.3 - 0.3);
        let look = ink(18.0 * scale, Weight::SEMIBOLD, Align::Center);
        let room = 400.0 * scale;
        let at = (x, y + (98.0 + 56.0 * (1.0 - come)) * scale);
        sheet.text_within(&self.name, at, look, room, 1.0);

        let come = self.field_in.value;
        sheet.opacity = before * clear(come * 1.4 - 0.3);
        let above = y + (122.0 + 46.0 * (1.0 - come)) * scale;
        let frame = self.field.frame(x, above, scale, come);
        let round = frame[3] / 2.0;
        self.glass(sheet, frame, round, None);
        let (color, strength) = self.field.edge(come);
        let [left, high, width, height] = frame;
        let inside = [left + 0.5, high + 0.5, width - 1.0, height - 1.0];
        sheet.path(outline(inside, round), Some(1.0), color, strength);
        self.field.draw(sheet, (x, high + height / 2.0), scale);

        let look = ink(14.0 * scale, Weight::MEDIUM, Align::Center);
        let turned = unit(&self.hint.turned) * 2.0;
        let below = above + (field::SIZE.1 + 20.0) * scale;
        for (words, share) in [
            (&self.hint.before, 1.0 - turned),
            (&self.hint.now, turned - 1.0),
        ] {
            if share > 0.0 {
                let at = (x, below - 8.0 * (1.0 - share) * scale);
                if words == pause::WORDS {
                    self.pause.draw(sheet, at, scale, 0.8 * share);
                    continue;
                }
                sheet.text_within(words, at, look, room, 0.8 * share);
            }
        }
        sheet.opacity = before;
    }
}

fn bar(sheet: &mut Sheet, frame: Frame, share: f32) {
    let [x, y, width, height] = frame;
    let radius = height / 2.0;
    sheet.panel(frame, radius, INK, 0.26);
    let filled = (width * share.clamp(0.0, 1.0)).max(height).round();
    sheet.panel([x, y, filled, height], radius, INK, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: f32 = 1.0 / 60.0;

    fn front() -> Front {
        let time = LocalTime {
            year: 2026,
            month: 11,
            day: 27,
            weekday: 6,
            hour: 9,
            minute: 41,
        };
        Front::new("Moon".into(), time)
    }

    fn rest(front: &mut Front) {
        for _ in 0..600 {
            front.step(STEP);
        }
        assert!(front.settled());
    }

    fn write(front: &mut Front, words: &str) {
        for letter in words.chars() {
            assert!(front.key(Key::Letter(letter)).is_none());
        }
    }

    #[test]
    fn typing_wakes_it_and_is_not_lost() {
        let mut front = front();
        rest(&mut front);
        assert!(!front.is_awake());
        assert!(front.key(Key::Space).is_none());
        assert!(front.is_awake() && front.field.letters() == 0);
        front.rest();
        write(&mut front, "abc");
        assert!(front.is_awake());
        let secret = front.key(Key::Press).unwrap();
        assert_eq!(secret.words(), "abc");
        assert!(front.is_checking() && front.field.letters() == 3);
        assert!(front.key(Key::Letter('d')).is_none());
        assert!(front.key(Key::Press).is_none());
    }

    #[test]
    fn only_a_right_answer_lets_go() {
        let mut front = front();
        write(&mut front, "abc");
        front.key(Key::Press).unwrap();
        front.answer(Verdict::Wrong(None));
        rest(&mut front);
        assert!(!front.is_gone() && front.field.letters() == 0);
        assert_eq!(front.hint.now, REFUSED);
        assert!(front.key(Key::Press).is_none());
        write(&mut front, "x");
        assert_eq!(front.hint.now, "");
        front.key(Key::Press).unwrap();
        front.answer(Verdict::Broken("broken".into()));
        rest(&mut front);
        assert!(!front.is_gone());
        write(&mut front, "y");
        front.key(Key::Press).unwrap();
        front.answer(Verdict::Right);
        assert!(!front.is_gone());
        rest(&mut front);
        assert!(front.is_gone());
        assert_eq!((front.haze(), front.album()), (0.0, 0.0));
    }

    #[test]
    fn many_wrong_answers_only_make_it_wait() {
        let mut front = front();
        for miss in 1..=5 {
            write(&mut front, "abc");
            assert!(front.key(Key::Press).is_some(), "it stops at {miss}");
            front.answer(Verdict::Wrong(None));
        }
        assert_eq!(front.hint.now, pause::WORDS);
        write(&mut front, "right");
        assert!(front.key(Key::Press).is_none());
        assert_eq!(front.hint.now, pause::WORDS);
        front.count_down(Instant::now() + Duration::from_secs(6));
        assert!(front.hint.now.is_empty() && front.next_count().is_none());
        rest(&mut front);
        let secret = front.key(Key::Press).unwrap();
        assert_eq!(secret.words(), "right");
        front.answer(Verdict::Broken("broken".into()));
        assert!(front.next_count().is_none());
    }

    #[test]
    fn a_pull_opens_and_shuts_it() {
        let mut front = front();
        rest(&mut front);
        front.pull(0.5);
        front.step(STEP);
        assert!(!front.settled() && front.haze() > 0.0);
        rest(&mut front);
        assert!(!front.is_awake() && front.haze() == 0.0);
        front.pull(1.0);
        let mut before = 0.0;
        for _ in 0..600 {
            front.step(STEP);
            assert!((front.haze() - before).abs() < 0.2, "it jumps");
            before = front.haze();
        }
        assert!(front.settled() && front.is_awake() && front.haze() == 1.0);
        write(&mut front, "abc");
        front.pull(-1.0);
        rest(&mut front);
        assert!(!front.is_awake() && front.secret.is_empty());
        front.pull(9.0);
        assert_eq!(front.pull.target(), PULLED.1);
        write(&mut front, "abc");
        front.key(Key::Press).unwrap();
        front.pull(-1.0);
        rest_while_checking(&mut front);
        assert!(front.is_awake());
    }

    fn rest_while_checking(front: &mut Front) {
        for _ in 0..600 {
            front.step(STEP);
        }
        assert!(front.is_checking() && front.pull.settled());
    }

    #[test]
    fn another_player_can_be_picked_only_while_it_is_awake() {
        let mut front = front();
        let view = View::new((1920, 1080), None);
        let track = |key: u32, title: &str| Track {
            key,
            players: vec![(4, "Songs".into()), (7, "Films".into())],
            song: crate::music::Song {
                title: title.into(),
                ..Default::default()
            },
            art: None,
            playing: true,
            goes_back: true,
            goes_on: true,
            seeks: false,
            length: None,
            place: None,
        };
        let mut view = view;
        view.here.jump(1.0);
        front.set_track(Some(track(4, "One")));
        rest(&mut front);
        let at = |view: &View, index| {
            let [x, y, width, height] = view.chip_frame(index, 2, 1.0);
            (x + width / 2.0, y + height / 2.0)
        };
        assert_eq!(front.spot_at(&view, at(&view, 1)), Spot::Elsewhere);
        front.wake();
        rest(&mut front);
        let spot = front.spot_at(&view, at(&view, 1));
        assert_eq!(spot, Spot::Player(7));
        assert_eq!(front.press(spot), Some(Order::Music(Wish::Pick(7))));
        front.set_track(Some(track(7, "Two")));
        assert_eq!((front.sung.value, front.picked.target()), (0.0, 1.0));
        assert_eq!(front.old_song.as_ref().unwrap().title, "One");
        rest(&mut front);
        front.press(Spot::Cover);
        rest(&mut front);
        assert_eq!(front.chips.value, 0.0);
    }

    #[test]
    fn a_session_is_chosen_and_power_is_asked_twice() {
        let mut front = front();
        let mut view = View::new((1920, 1080), None);
        view.here.jump(1.0);
        let left = (64.0 + 118.0 * 1.5, 1080.0 - 66.0);
        let right = (1920.0 - 64.0 - 59.0, 1080.0 - 66.0);
        assert_eq!(front.spot_at(&view, left), Spot::Elsewhere);
        front.stand_guard(vec!["Euphony".into(), "COSMIC".into()], 0);
        assert_eq!(front.spot_at(&view, left), Spot::Session(1));
        assert_eq!(front.press(Spot::Session(1)), None);
        assert_eq!((front.session(), front.is_awake()), (1, false));
        front.choose_next_session();
        assert_eq!(front.session(), 0);
        let off = front.spot_at(&view, right);
        assert_eq!(off, Spot::Power(Power::ShutDown));
        front.point(Some(off));
        assert_eq!(front.press(off), None);
        front.point(None);
        front.point(Some(off));
        assert_eq!(front.press(off), None);
        assert_eq!(front.press(off), Some(Order::Power(Power::ShutDown)));
        write(&mut front, "abc");
        front.key(Key::Press).unwrap();
        front.press(Spot::Session(1));
        front.choose_next_session();
        assert_eq!(front.session(), 0);
        assert_eq!((front.press(off), front.press(off)), (None, None));
    }

    #[test]
    fn escape_forgets_what_was_typed() {
        let mut front = front();
        write(&mut front, "secret");
        front.key(Key::Close);
        assert!(!front.is_awake() && front.secret.is_empty() && front.field.letters() == 0);
        front.hold(true);
        assert_eq!(front.hint.now, CAPS);
    }

    #[test]
    fn notifications_are_only_counted() {
        let mut front = front();
        for app in ["Chat", "Mail", "Chat"] {
            front.note(app.into());
        }
        let told: Vec<_> = front.alerts.iter().map(|it| (&*it.app, it.count)).collect();
        assert_eq!(told, [("Chat", 2), ("Mail", 1)]);
        for index in 0..20 {
            front.note(format!("app {index}"));
        }
        rest(&mut front);
        assert_eq!(front.alerts.len(), LOCK_ALERTS);
    }

    #[test]
    fn everything_fits_on_every_screen() {
        for size in [
            (1280, 720),
            (1366, 768),
            (1920, 1080),
            (2560, 1600),
            (1080, 1920),
        ] {
            let view = View::new(size, None);
            for (awake, big) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)] {
                for frame in [
                    view.player_frame(awake, big),
                    view.cover_frame(awake, big),
                    view.alert_frame(3.0),
                ] {
                    let [x, y, width, height] = frame;
                    assert!(x >= 0.0 && x + width <= view.size.0, "{size:?} {frame:?}");
                    assert!(y >= 0.0 && y + height <= view.size.1, "{size:?} {frame:?}");
                }
            }
        }
    }
}
