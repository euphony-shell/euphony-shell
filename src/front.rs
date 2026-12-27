use std::{
    f32::consts::{PI, TAU},
    time::Instant,
};

use cosmic_text::Weight;
use tiny_skia::{Path, PathBuilder, Transform};

use crate::{
    agent::Secret,
    app::Key,
    canvas::{Canvas, star},
    clock::LocalTime,
    config::{LOCK_ALERTS, LOCK_HAZE, LOCK_HAZE_REACH, LOCK_SHADE, LOCK_STARS, Rgba},
    digits,
    image::{Image, Picture},
    music::{Track, Wish},
    notch,
    pam::Verdict,
    sheet::{Frame, Sheet},
    soft,
    spring::{Ramp, Spring},
    text::{Align, Style, Text},
    theme::theme,
    wallpaper::Wallpaper,
    widgets::{circle, holds, outline, style},
};

const INK: Rgba = [245, 245, 250, 255];
const GROUND: Rgba = [12, 12, 16, 255];
const GLASS: Rgba = [20, 20, 26, 255];
const TINT: f32 = 0.46;
const EDGE: f32 = 0.13;
const SCREEN: (f32, f32) = (1920.0, 1080.0);
const UNITS: (f32, f32) = (0.6, 2.0);
const TIME_TALL: f32 = 330.0;
const DATE: (f32, f32) = (27.0, 108.0);
const TIME_TOP: f32 = 148.0;
const CLOCK_TOP: f32 = 92.0;
const CLOCK_RISE: f32 = 26.0;
const DAY: (f32, f32) = (33.7, 26.0);
const ALERT: (f32, f32, f32) = (336.0, 62.0, 72.0);
const FIELD: (f32, f32) = (290.0, 44.0);
const STAR_STEP: f32 = 22.0;
const SHAKE: (f32, f32) = (0.4, 11.0);
const SPIN: f32 = 3.2;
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
    Elsewhere,
}

struct Alert {
    app: String,
    count: usize,
    since: Instant,
    y: Spring,
    shown: Spring,
}

struct Hint {
    now: String,
    before: String,
    turned: Spring,
}

pub struct Front {
    name: String,
    time: LocalTime,
    charge: Option<(u32, bool)>,
    track: Option<Track>,
    cover: Option<Picture>,
    old_cover: Option<Picture>,
    covered: Spring,
    alerts: Vec<Alert>,
    secret: Secret,
    letters: usize,
    stage: Stage,
    caps: bool,
    complaint: Option<String>,
    hint: Hint,
    heat: [Spring; 3],
    hovered: Option<Spot>,
    shown: Spring,
    awake: Spring,
    haze: Spring,
    music: Spring,
    big: Spring,
    typed: Spring,
    spread: Spring,
    stars: [Spring; LOCK_STARS],
    checking: Spring,
    shackle: Spring,
    shake: Ramp,
    spin: f32,
}

pub struct View {
    size: (f32, f32),
    unit: f32,
    pub here: Spring,
    clocks: [Option<Picture>; 2],
    dates: [Option<Picture>; 2],
    turned: Spring,
    told: String,
    pub haze: Option<Image>,
    player: Option<Picture>,
    plates: Vec<Picture>,
}

fn between(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

fn mix(from: Frame, to: Frame, share: f32) -> Frame {
    std::array::from_fn(|index| between(from[index], to[index], share))
}

fn unit(spring: &Spring) -> f32 {
    spring.value.clamp(0.0, 1.0)
}

fn ink(size: f32, weight: Weight, align: Align) -> Style {
    style(size, weight, INK, align)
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
        let mut view = Self {
            size,
            unit: scale.clamp(UNITS.0, UNITS.1),
            here: Spring::default(),
            clocks: [None, None],
            dates: [None, None],
            turned: Spring::default(),
            told: String::new(),
            haze: None,
            player: None,
            plates: Vec::new(),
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
        self.player = plate(self.player_frame(0.0, 0.0));
        self.plates = (0..LOCK_ALERTS)
            .filter_map(|index| plate(self.alert_frame(index as f32)))
            .collect();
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
            self.size.0 - (28.0 + ALERT.0) * unit,
            (64.0 + ALERT.2 * y) * unit,
            ALERT.0 * unit,
            ALERT.1 * unit,
        ]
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
        let clock = digits::draw(&time.time_label(), TIME_TALL * self.unit);
        self.clocks[1] = std::mem::replace(&mut self.clocks[0], clock.map(Picture::new));
        let look = ink(DATE.0 * self.unit, Weight::SEMIBOLD, Align::Center);
        self.dates[1] = std::mem::replace(&mut self.dates[0], write(text, &date, look));
        if !first {
            self.turned.jump(0.0);
            self.turned.set_target(1.0);
        }
    }

    pub fn step(&mut self, elapsed: f32) {
        self.here.step(elapsed);
        self.turned.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.here.settled() && self.turned.settled()
    }
}

impl Front {
    pub fn new(name: String, time: LocalTime) -> Self {
        let mut front = Self {
            name,
            time,
            charge: None,
            track: None,
            cover: None,
            old_cover: None,
            covered: Spring::default(),
            alerts: Vec::new(),
            secret: Secret::default(),
            letters: 0,
            stage: Stage::Asking,
            caps: false,
            complaint: None,
            hint: Hint {
                now: String::new(),
                before: String::new(),
                turned: Spring::default(),
            },
            heat: Default::default(),
            hovered: None,
            shown: Spring::default(),
            awake: Spring::default(),
            haze: Spring::default(),
            music: Spring::default(),
            big: Spring::default(),
            typed: Spring::default(),
            spread: Spring::default(),
            stars: Default::default(),
            checking: Spring::default(),
            shackle: Spring::default(),
            shake: Ramp::new(SHAKE.0),
            spin: 0.0,
        };
        front.shake.value = 1.0;
        front.hint.turned.jump(1.0);
        front.covered.jump(1.0);
        front.shown.set_target(1.0);
        front
    }

    pub fn time(&self) -> &LocalTime {
        &self.time
    }

    pub fn set_time(&mut self, time: LocalTime) {
        self.time = time;
    }

    pub fn set_charge(&mut self, charge: Option<(u32, bool)>) {
        self.charge = charge;
    }

    pub fn set_track(&mut self, track: Option<Track>) {
        self.music.set_target(f32::from(track.is_some()));
        if track.is_none() {
            self.big.set_target(0.0);
        }
        if track.is_some() {
            self.track = track;
        }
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
                shown: Spring::default(),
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
        self.awake.target() > 0.0
    }

    pub fn is_checking(&self) -> bool {
        self.stage == Stage::Checking
    }

    pub fn wake(&mut self) {
        if self.stage != Stage::Open {
            self.awake.set_target(1.0);
            self.haze.set_target(1.0);
        }
    }

    pub fn rest(&mut self) {
        if self.stage == Stage::Asking {
            self.empty();
            self.complaint = None;
            self.awake.set_target(0.0);
            self.haze.set_target(0.0);
            self.big.set_target(0.0);
            self.say();
        }
    }

    fn empty(&mut self) {
        self.secret = Secret::default();
        self.count();
    }

    fn count(&mut self) {
        self.letters = self.secret.letters();
        for (index, star) in self.stars.iter_mut().enumerate() {
            star.set_target(f32::from(index < self.letters));
        }
        self.typed.set_target(f32::from(self.letters > 0));
        let seen = self.letters.min(LOCK_STARS) as f32;
        if self.letters == 1 && self.spread.target() == 0.0 {
            self.spread.jump(seen);
        }
        self.spread.set_target(seen);
    }

    pub fn hold(&mut self, caps: bool) {
        self.caps = caps;
        self.say();
    }

    fn say(&mut self) {
        let words = match (&self.stage, &self.complaint) {
            (Stage::Checking, _) => CHECKING,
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
        match key {
            Key::Letter(letter) => self.secret.push(letter.encode_utf8(&mut [0; 4])),
            Key::Space if !woken => self.secret.push(" "),
            Key::Erase => self.secret.erase(),
            Key::Control('u') => self.empty(),
            Key::Press if !self.secret.is_empty() => {
                self.stage = Stage::Checking;
                self.checking.set_target(1.0);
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
        self.checking.set_target(0.0);
        match verdict {
            Verdict::Right => {
                self.stage = Stage::Open;
                self.complaint = None;
                for spring in [&mut self.shown, &mut self.haze] {
                    spring.set_target(0.0);
                }
                self.shackle.set_target(1.0);
            }
            Verdict::Wrong(word) => {
                self.stage = Stage::Asking;
                self.complaint = Some(word.unwrap_or_else(|| REFUSED.into()));
                self.empty();
                self.shake.value = 0.0;
            }
            Verdict::Broken(_) => self.stage = Stage::Asking,
        }
        self.say();
    }

    pub fn is_gone(&self) -> bool {
        let gone = |spring: &Spring| spring.value < GONE;
        self.stage == Stage::Open && gone(&self.shown) && gone(&self.haze)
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

    fn poses(&self) -> (f32, f32) {
        (unit(&self.awake), unit(&self.big))
    }

    pub fn spot_at(&self, view: &View, at: (f32, f32)) -> Spot {
        if self.music.target() == 0.0 || view.here.target() == 0.0 {
            return Spot::Elsewhere;
        }
        let (awake, big) = self.poses();
        if self.cover.is_some() && holds(view.cover_frame(awake, big), at) {
            return Spot::Cover;
        }
        let wishes = [Wish::Previous, Wish::Toggle, Wish::Next];
        for (index, wish) in wishes.into_iter().enumerate() {
            let (x, y) = view.button_place(index, awake, big);
            let reach = 24.0 * view.unit;
            if holds([x - reach, y - reach, reach * 2.0, reach * 2.0], at) && self.can(wish) {
                return Spot::Button(wish);
            }
        }
        Spot::Elsewhere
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
        let wishes = [Wish::Previous, Wish::Toggle, Wish::Next];
        for (heat, wish) in self.heat.iter_mut().zip(wishes) {
            heat.set_target(f32::from(spot == Some(Spot::Button(wish))));
        }
        true
    }

    pub fn press(&mut self, spot: Spot) -> Option<Wish> {
        if self.stage == Stage::Open {
            return None;
        }
        match spot {
            Spot::Elsewhere => self.wake(),
            Spot::Cover => {
                self.wake();
                self.big.set_target(1.0 - self.big.target());
            }
            Spot::Button(wish) => return Some(wish),
        }
        None
    }

    pub fn step(&mut self, elapsed: f32) {
        for spring in self.springs_mut() {
            spring.step(elapsed);
        }
        for alert in &mut self.alerts {
            alert.y.step(elapsed);
            alert.shown.step(elapsed);
        }
        self.alerts
            .retain(|alert| alert.shown.target() > 0.0 || alert.shown.value > GONE);
        self.shake.step(elapsed);
        if !self.checking.rests_at(false) {
            self.spin = (self.spin + SPIN * elapsed) % TAU;
        } else {
            self.spin = 0.0;
        }
        if self.music.rests_at(false) {
            self.track = None;
        }
    }

    fn springs_mut(&mut self) -> impl Iterator<Item = &mut Spring> {
        [
            &mut self.covered,
            &mut self.hint.turned,
            &mut self.shown,
            &mut self.awake,
            &mut self.haze,
            &mut self.music,
            &mut self.big,
            &mut self.typed,
            &mut self.spread,
            &mut self.checking,
            &mut self.shackle,
        ]
        .into_iter()
        .chain(&mut self.stars)
        .chain(&mut self.heat)
    }

    pub fn settled(&self) -> bool {
        let springs = [
            &self.covered,
            &self.hint.turned,
            &self.shown,
            &self.awake,
            &self.haze,
            &self.music,
            &self.big,
            &self.typed,
            &self.spread,
            &self.shackle,
        ];
        let alerts = self
            .alerts
            .iter()
            .flat_map(|alert| [&alert.y, &alert.shown]);
        self.checking.rests_at(false)
            && self.shake.settled()
            && springs
                .into_iter()
                .chain(&self.stars)
                .chain(&self.heat)
                .chain(alerts)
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
        }
        sheet.opacity = 1.0;
    }

    fn draw_clock(&self, sheet: &mut Sheet, view: &View) {
        let (awake, _) = self.poses();
        let scale = between(1.0, 0.5, awake);
        let unit = view.unit;
        let top = (CLOCK_TOP - CLOCK_RISE * awake) * unit;
        let turned = view.turned.value.clamp(0.0, 1.0);
        let shares = [turned, 1.0 - turned];
        let parts = [
            (&view.dates, (DATE.1 - CLOCK_TOP) * unit, 0.94),
            (
                &view.clocks,
                (TIME_TOP - CLOCK_TOP + TIME_TALL / 2.0) * unit,
                1.0,
            ),
        ];
        for (pictures, middle, strength) in parts {
            for (picture, share) in pictures.iter().zip(shares) {
                let Some(picture) = picture else {
                    continue;
                };
                let width = picture.image.width as f32 * scale;
                let height = picture.image.height as f32 * scale;
                let left = (view.size.0 - width) / 2.0;
                let above = top + middle * scale - height / 2.0;
                let frame = if self.awake.settled() {
                    [left.round(), above.round(), width, height]
                } else {
                    [left, above, width, height]
                };
                sheet.picture(picture, frame, 0.0, share * strength);
            }
        }
    }

    fn draw_notch(&self, sheet: &mut Sheet, view: &View) {
        let center = (view.size.0 / 2.0, 0.0);
        sheet.path(notch::resting(center.0), None, theme().panel, 1.0);
        sheet.panel([center.0 - 6.0, 15.0, 12.0, 8.5], 2.2, INK, 1.0);
        let mut path = PathBuilder::new();
        path.move_to(center.0 - 4.0, 15.5);
        path.line_to(center.0 - 4.0, 12.0);
        path.cubic_to(
            center.0 - 4.0,
            6.7,
            center.0 + 4.0,
            6.7,
            center.0 + 4.0,
            12.0,
        );
        path.line_to(center.0 + 4.0, 15.5);
        let turn = 28.0 * unit(&self.shackle);
        let shackle = path
            .finish()
            .and_then(|path| path.transform(Transform::from_rotate_at(turn, center.0 + 4.0, 15.0)));
        sheet.path(shackle, Some(1.8), INK, 1.0);
    }

    fn draw_side(&self, sheet: &mut Sheet, view: &View) {
        let unit = view.unit;
        let (left, top) = (64.0 * unit, 84.0 * unit);
        let look = ink(15.0 * unit, Weight::SEMIBOLD, Align::Start);
        sheet.text(self.time.month_name(), (left, top + 9.0 * unit), look, 1.0);
        let place = |index: u32| {
            let (column, row) = ((index % 7) as f32, (index / 7) as f32);
            (
                left + (column + 0.5) * DAY.0 * unit,
                top + (40.0 + row * DAY.1) * unit,
            )
        };
        let look = ink(14.0 * unit, Weight::MEDIUM, Align::Center);
        for (index, letter) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
            sheet.text(letter, place(index as u32), look, 0.5);
        }
        let first = 7 + self.time.first_weekday();
        let days = self.time.days_in_month();
        for day in 1..=days {
            let at = place(first + day - 1);
            let look = if day == self.time.day {
                sheet.path(circle(at, 13.0 * unit), None, INK, 1.0);
                style(14.0 * unit, Weight::SEMIBOLD, GLASS, Align::Center)
            } else {
                look
            };
            sheet.text(&day.to_string(), at, look, 1.0);
        }
        let Some((percent, plugged)) = self.charge else {
            return;
        };
        let (_, last) = place(first + days - 1);
        let y = last + 42.0 * unit;
        let words = if plugged {
            format!("Laptop {percent}%, charging")
        } else {
            format!("Laptop {percent}%")
        };
        let look = ink(15.0 * unit, Weight::SEMIBOLD, Align::Start);
        sheet.text(&words, (left, y), look, 1.0);
        let line = [left, y + 17.0 * unit, 236.0 * unit, 5.0 * unit];
        bar(sheet, line, percent as f32 / 100.0);
    }

    fn draw_alerts(&self, sheet: &mut Sheet, view: &View) {
        let unit = view.unit;
        let before = sheet.opacity;
        for alert in &self.alerts {
            let shown = alert.shown.value.clamp(0.0, 1.0);
            sheet.opacity = before * shown;
            let mut frame = view.alert_frame(alert.y.value);
            frame[0] += (1.0 - shown) * 24.0 * unit;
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
        sheet.panel(frame, radius, GLASS, TINT);
        let [x, y, width, height] = frame;
        let inside = [x + 0.5, y + 0.5, width - 1.0, height - 1.0];
        sheet.path(outline(inside, radius), Some(1.0), INK, EDGE);
    }

    fn draw_player(&self, sheet: &mut Sheet, view: &View) {
        let Some(track) = &self.track else {
            return;
        };
        let before = sheet.opacity;
        sheet.opacity *= unit(&self.music);
        let (awake, big) = self.poses();
        let scale = view.unit;
        let frame = view.player_frame(awake, big);
        let cover = view.cover_frame(awake, big);
        let round = between(10.0, 24.0, big) * scale;
        sheet.cast(cover, round, (26.0 * scale, 60.0 * scale), 0.4 * big);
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
        let look = ink(16.0 * scale, Weight::SEMIBOLD, Align::Start);
        sheet.text_within(&track.song.title, (start, top), look, room, 1.0);
        let look = ink(15.0 * scale, Weight::MEDIUM, Align::Start);
        let below = (start, top + 22.0 * scale);
        sheet.text_within(&track.song.artist, below, look, room, 0.7);
        let line = y + between(92.0, 76.0, big) * scale;
        let line = [x + 22.0 * scale, line, width - 44.0 * scale, 5.0 * scale];
        let length = track.length.filter(|length| !length.is_zero());
        if let Some((passed, length)) = track.passed().zip(length) {
            bar(sheet, line, passed.as_secs_f32() / length.as_secs_f32());
        }
        let wishes = [Wish::Previous, Wish::Toggle, Wish::Next];
        for (index, wish) in wishes.into_iter().enumerate() {
            let at = view.button_place(index, awake, big);
            let heat = self.heat[index].value.clamp(0.0, 1.0);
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
        let fresh = self.covered.value.clamp(0.0, 1.0);
        for (picture, share) in [(&self.old_cover, 1.0 - fresh), (&self.cover, fresh)] {
            if let Some(picture) = picture {
                sheet.picture(picture, cover, round, share);
            }
        }
        sheet.opacity = before;
    }

    fn draw_person(&self, sheet: &mut Sheet, view: &View) {
        let (awake, big) = self.poses();
        if awake <= 0.0 {
            return;
        }
        let before = sheet.opacity;
        sheet.opacity *= awake;
        let scale = view.unit;
        let top = 830.0 + 12.0 * big + 26.0 * (1.0 - awake);
        let [x, y, ..] = view.middle([SCREEN.0 / 2.0, top, 0.0, 0.0]);
        let face = (x, y + 38.0 * scale);
        sheet.path(circle(face, 38.0 * scale), None, GROUND, 1.0);
        sheet.path(circle(face, 37.5 * scale), Some(1.0), INK, 0.18);
        let mark = star(face, 18.0 * scale, 0.0);
        sheet.path(mark, None, theme().accent, 1.0);
        let look = ink(18.0 * scale, Weight::SEMIBOLD, Align::Center);
        let room = 400.0 * scale;
        sheet.text_within(&self.name, (x, y + 98.0 * scale), look, room, 1.0);
        let shake = self.shake.value.clamp(0.0, 1.0);
        let shaken = (shake * PI * 4.0).sin() * (1.0 - shake) * SHAKE.1 * scale;
        let (width, height) = (FIELD.0 * scale, FIELD.1 * scale);
        let field = [x - width / 2.0 + shaken, y + 122.0 * scale, width, height];
        self.glass(sheet, field, height / 2.0, None);
        let middle = field[1] + height / 2.0;
        let typed = unit(&self.typed);
        let look = ink(15.0 * scale, Weight::MEDIUM, Align::Center);
        let hint = 0.66 * (1.0 - typed);
        sheet.text("Enter password", (x + shaken, middle), look, hint);
        let step = STAR_STEP * scale;
        let first = x + shaken - (self.spread.value - 1.0) * step / 2.0;
        for (index, pop) in self.stars.iter().enumerate() {
            let pop = pop.value.clamp(0.0, 1.0);
            if pop > 0.0 {
                let at = (first + index as f32 * step, middle);
                let turn = (1.0 - pop) * -0.7 + self.spin;
                let shape = star(at, 7.5 * scale * (0.6 + 0.4 * pop), turn);
                sheet.path(shape, None, INK, pop);
            }
        }
        let look = ink(14.0 * scale, Weight::MEDIUM, Align::Center);
        let turned = unit(&self.hint.turned) * 2.0;
        let below = (x, field[1] + height + 20.0 * scale);
        for (words, share) in [
            (&self.hint.before, 1.0 - turned),
            (&self.hint.now, turned - 1.0),
        ] {
            if share > 0.0 {
                sheet.text_within(words, below, look, room, 0.8 * share);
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
        assert!(front.is_awake() && front.letters == 0);
        front.rest();
        write(&mut front, "abc");
        assert!(front.is_awake());
        let secret = front.key(Key::Press).unwrap();
        assert_eq!(secret.words(), "abc");
        assert!(front.is_checking() && front.letters == 3);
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
        assert!(!front.is_gone() && front.letters == 0);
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
    fn escape_forgets_what_was_typed() {
        let mut front = front();
        write(&mut front, "secret");
        front.key(Key::Close);
        assert!(!front.is_awake() && front.secret.is_empty() && front.letters == 0);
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
