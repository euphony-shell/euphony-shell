use std::{
    error::Error,
    sync::mpsc,
    time::{Duration, SystemTime},
};

use euphony_ui::{
    clock::elapsed_label,
    config::{
        COLLAPSED, DEVICE_NOTE, FILM_SPREAD, MUSIC_SPREAD, NOTE_SHORTEST, PAGE_PAUSE, PAGE_REACH,
        PAGE_SLIDE, PAUSED_SECONDS, PROGRESS_SILENCE, SCROLL_STEP, SENSE_PATIENCE, TILE_SIZE,
        TIMER_LONGEST, TIMER_MINUTES, TIMER_NOTE, TIMER_USUAL,
    },
    level::Level,
    live::{
        ACTS, Act, Live, Page, TOUCHES, Touch, Tune, copy_name, on_pod, on_wing, pages, pod_center,
        touch_at,
    },
    music::{self, Track, Wish},
    notes::Note,
    remote::Mode,
    senses::{self, Used},
    spring::Spring,
    timer::{self, Countdown},
    vitals::{self, Order},
};
use smithay_client_toolkit::{
    reexports::calloop::{
        LoopHandle, RegistrationToken, channel,
        timer::{TimeoutAction, Timer},
    },
    seat::pointer::AxisScroll,
};

use super::{App, Bar};

#[derive(Default)]
pub struct Motion {
    spread: Spring,
    signs: [Spring; ACTS],
    pods: [Spring; ACTS],
    tiles: [Spring; ACTS],
    awake: [Spring; ACTS],
    going: Spring,
    turned: Spring,
    copied: Spring,
    spies: [Spring; 2],
    warm: [Spring; TOUCHES],
    page: Spring,
    pages: Vec<Page>,
    pub rolled: Option<(f64, f64)>,
    pub tile: Option<Act>,
}

#[derive(Default)]
pub struct Wheel {
    turned: f32,
    last: Option<u32>,
}

struct Copying {
    share: f32,
    silence: Option<RegistrationToken>,
}

pub struct Acts {
    countdown: Option<Countdown>,
    left: String,
    minutes: u32,
    copy: Option<Copying>,
    copy_words: (String, String),
    used: Used,
    noticed: Used,
    noticing: Option<RegistrationToken>,
    charge: Option<(u32, bool)>,
    tunes: [Option<Tune>; 2],
    playing: bool,
    shown: bool,
    resting: Option<RegistrationToken>,
    ticking: Option<RegistrationToken>,
    wishes: Option<mpsc::Sender<Wish>>,
}

impl Motion {
    pub fn springs(&self) -> impl Iterator<Item = &Spring> {
        [
            &self.spread,
            &self.going,
            &self.turned,
            &self.copied,
            &self.page,
        ]
        .into_iter()
        .chain(&self.signs)
        .chain(&self.pods)
        .chain(&self.tiles)
        .chain(&self.awake)
        .chain(&self.spies)
        .chain(&self.warm)
    }

    pub fn springs_mut(&mut self) -> impl Iterator<Item = &mut Spring> {
        [
            &mut self.spread,
            &mut self.going,
            &mut self.turned,
            &mut self.copied,
            &mut self.page,
        ]
        .into_iter()
        .chain(&mut self.signs)
        .chain(&mut self.pods)
        .chain(&mut self.tiles)
        .chain(&mut self.awake)
        .chain(&mut self.spies)
        .chain(&mut self.warm)
    }

    pub fn spread(&self) -> f32 {
        self.spread.target() * MUSIC_SPREAD
    }

    fn on(&self, springs: &[Spring; ACTS]) -> Option<Act> {
        Act::ALL
            .into_iter()
            .find(|act| springs[*act as usize].target() > 0.0)
    }

    fn head_to(&mut self, acts: &[Act], filmed: bool) {
        let mut acts = acts.iter().copied();
        let sign = if filmed { None } else { acts.next() };
        let pod = acts.next();
        let spread = match sign {
            _ if filmed => FILM_SPREAD,
            Some(act) => act.spread(),
            None => 0.0,
        };
        self.spread.set_target(spread / MUSIC_SPREAD);
        for act in Act::ALL {
            let index = act as usize;
            self.signs[index].set_target(f32::from(sign == Some(act)));
            self.pods[index].set_target(f32::from(pod == Some(act)));
        }
    }

    fn show_page(&mut self, pages: Vec<Page>, act: Option<Act>, seen: bool) {
        self.pages = pages;
        let place = self.place_of(act) as f32;
        if seen {
            self.page.set_target(place);
        } else {
            self.page.jump(place);
        }
    }

    fn place_of(&self, act: Option<Act>) -> usize {
        let place = self.pages.iter().position(|page| page.act == act);
        place.unwrap_or_default()
    }

    fn slide(&self, act: Act) -> f32 {
        let place = self.pages.iter().position(|page| page.act == Some(act));
        place.map_or(0.0, |place| {
            (place as f32 - self.page.value).clamp(-1.0, 1.0) * PAGE_SLIDE
        })
    }

    pub fn is_closed(&self) -> bool {
        self.tiles.iter().all(|tile| tile.rests_at(false))
    }

    pub fn follow(&mut self) {
        for act in Act::ALL {
            self.tiles[act as usize].set_target(f32::from(self.tile == Some(act)));
        }
    }

    pub fn point(&mut self, touch: Option<Touch>) {
        let warm = touch.map(Touch::index);
        for (index, spring) in self.warm.iter_mut().enumerate() {
            spring.set_target(f32::from(warm == Some(index)));
        }
    }
}

impl Acts {
    pub fn new() -> Self {
        Self {
            countdown: timer::recall(),
            left: String::new(),
            minutes: TIMER_USUAL,
            copy: None,
            copy_words: Default::default(),
            used: Used::default(),
            noticed: Used::default(),
            noticing: None,
            charge: vitals::charge(),
            tunes: [None, None],
            playing: false,
            shown: false,
            resting: None,
            ticking: None,
            wishes: None,
        }
    }

    fn list(&self) -> Vec<Act> {
        let there = [self.countdown.is_some(), self.copy.is_some(), self.shown];
        let acts = Act::ALL.into_iter().zip(there);
        acts.filter_map(|(act, there)| there.then_some(act))
            .collect()
    }

    fn track(&self) -> Option<&Track> {
        self.tunes[1].as_ref().map(|tune| &tune.track)
    }

    pub fn look<'a>(&'a self, motion: &'a Motion, film: (&'a str, f32, usize)) -> Live<'a> {
        let values = |springs: &[Spring; ACTS]| std::array::from_fn(|act| springs[act].value);
        let now = SystemTime::now();
        Live {
            spread: motion.spread.value * MUSIC_SPREAD,
            signs: values(&motion.signs),
            pods: values(&motion.pods),
            tiles: values(&motion.tiles),
            slides: Act::ALL.map(|act| motion.slide(act)),
            pages: &motion.pages,
            page: motion.page.value,
            film: film.0,
            filmed: film.1,
            screens: film.2,
            awake: values(&motion.awake),
            going: motion.going.value,
            left: &self.left,
            share: self.countdown.map_or(0.0, |it| it.share(now)),
            minutes: self.minutes,
            tunes: [self.tunes[0].as_ref(), self.tunes[1].as_ref()],
            turned: motion.turned.value,
            copy: (motion.copied.value, &self.copy_words.0, &self.copy_words.1),
            spies: [motion.spies[0].value, motion.spies[1].value],
            passed: self.track().and_then(Track::passed),
            warm: std::array::from_fn(|index| motion.warm[index].value),
        }
    }
}

impl App {
    pub fn receive_music(
        &mut self,
        events: &LoopHandle<'static, App>,
    ) -> Result<(), Box<dyn Error>> {
        let (inbox, tracks) = channel::channel();
        events
            .insert_source(tracks, |event, _, app| {
                if let channel::Event::Msg(track) = event {
                    app.learn_track(track);
                }
            })
            .map_err(|error| error.to_string())?;
        self.acts.wishes = Some(music::serve(move |track| {
            let _ = inbox.send(track);
        }));
        Ok(())
    }

    fn learn_track(&mut self, track: Option<Track>) {
        let playing = track.as_ref().is_some_and(|track| track.playing);
        let paused = self.acts.playing && !playing;
        self.acts.playing = playing;
        if playing || track.is_none() {
            self.acts.shown = playing;
            if let Some(timer) = self.acts.resting.take() {
                self.events.remove(timer);
            }
        } else if paused {
            self.rest_music();
        }
        match track {
            Some(track) => self.change_tune(track),
            None => self.close_tiles(Act::Music),
        }
        self.show_acts();
    }

    fn rest_music(&mut self) {
        if let Some(timer) = self.acts.resting.take() {
            self.events.remove(timer);
        }
        let timer = Timer::from_duration(PAUSED_SECONDS);
        self.acts.resting = self
            .events
            .insert_source(timer, |_, _, app| {
                app.acts.resting = None;
                app.acts.shown = false;
                app.show_acts();
                TimeoutAction::Drop
            })
            .ok();
    }

    fn change_tune(&mut self, track: Track) {
        if let Some(tune) = &mut self.acts.tunes[1]
            && tune.track.song == track.song
        {
            tune.track = track;
            return;
        }
        let tune = Tune::new(&mut self.text, track);
        let old = self.acts.tunes[1].replace(tune);
        let turns = old.is_some();
        self.acts.tunes[0] = old;
        for bar in &mut self.bars {
            bar.live.turned.jump(if turns { 0.0 } else { 1.0 });
            bar.live.turned.set_target(1.0);
        }
    }

    pub fn wear_tunes(&mut self) {
        for tune in self.acts.tunes.iter_mut().flatten() {
            *tune = Tune::new(&mut self.text, tune.track.clone());
        }
    }

    fn close_tiles(&mut self, act: Act) {
        for index in 0..self.bars.len() {
            if self.bars[index].live.tile == Some(act) {
                self.forget_roll(index);
                self.set_tile(index, None);
            }
        }
    }

    pub fn show_acts(&mut self) {
        self.tick();
        for index in 0..self.bars.len() {
            self.mark_acts(index);
            self.update_input_region(index);
            self.redraw(index);
        }
    }

    pub fn mark_acts(&mut self, index: usize) {
        let filmed = self.film_on(&self.bars[index]);
        let acts = self.acts.list();
        let running = self.acts.countdown.is_none_or(|it| it.is_running());
        self.mark_pages(index);
        let bar = &mut self.bars[index];
        bar.filmed.set_target(f32::from(filmed));
        if !filmed {
            bar.stopping.set_target(0.0);
        }
        bar.live.head_to(&acts, filmed);
        bar.live.awake[Act::Timer as usize].set_target(f32::from(running));
        bar.live.awake[Act::Music as usize].set_target(f32::from(self.acts.playing));
        if let Some(copy) = &self.acts.copy {
            bar.live.copied.set_target(copy.share);
        }
        let Used { microphone, camera } = self.acts.used;
        for (spy, on) in bar.live.spies.iter_mut().zip([microphone, camera]) {
            spy.set_target(f32::from(on));
        }
        let going = self.acts.countdown.is_some();
        bar.live.going.set_target(f32::from(going));
        if self.acts.tunes[0].is_none() {
            bar.live.turned.jump(1.0);
        }
    }

    pub fn mark_pages(&mut self, index: usize) {
        let filming = self.film_on(&self.bars[index]);
        let mut busy = if filming { vec![Act::Film] } else { Vec::new() };
        busy.extend(self.acts.list());
        let music = self.acts.track().map(|_| Act::Music);
        let ready: Vec<Act> = music.into_iter().chain([Act::Timer, Act::Film]).collect();
        let bar = &mut self.bars[index];
        let seen = bar.open.value > 0.0 || !bar.live.is_closed();
        if bar.is_open || bar.live.tile.is_some() || !seen {
            let act = bar.live.tile;
            bar.live.show_page(pages(&busy, &ready), act, seen);
        }
    }

    pub fn roll(&mut self, index: usize, at: (f64, f64), scroll: [&AxisScroll; 2], time: u32) {
        let steps = scroll.map(|axis| {
            if axis.value120 != 0 {
                axis.value120 as f32 / 120.0
            } else if axis.discrete != 0 {
                axis.discrete as f32
            } else {
                axis.absolute as f32 / SCROLL_STEP
            }
        });
        let notched = scroll
            .iter()
            .any(|axis| axis.value120 != 0 || axis.discrete != 0);
        if scroll.iter().any(|axis| axis.stop) {
            self.wheel.turned = 0.0;
        }
        let bar = &self.bars[index];
        let open = bar.is_open || bar.live.tile.is_some();
        let calls = open || self.on_clock(index, at) || self.act_at(index, at).is_some();
        let free = !matches!(bar.status.mode, Mode::Covered | Mode::Choosing)
            && self.dragging.is_none()
            && self.note_on(bar).is_none()
            && self.ask_on(bar).is_none();
        if !calls || !free {
            return;
        }
        let since = self.wheel.last.map(|last| time.wrapping_sub(last));
        if !notched && since.is_some_and(|since| since < PAGE_PAUSE) {
            return;
        }
        let [down, across] = steps;
        self.wheel.turned += if across.abs() > down.abs() {
            across
        } else {
            down
        };
        if self.wheel.turned.abs() < 1.0 {
            return;
        }
        let forward = std::mem::take(&mut self.wheel.turned) > 0.0;
        self.wheel.last = Some(time);
        self.turn_page(index, forward, at);
    }

    fn turn_page(&mut self, index: usize, forward: bool, at: (f64, f64)) {
        self.mark_pages(index);
        let bar = &self.bars[index];
        let open = bar.is_open || bar.live.tile.is_some();
        let place = bar.live.place_of(bar.live.tile);
        let next = match (forward, open) {
            (true, _) => place + 1,
            (false, true) if place == 0 => return,
            (false, _) => place.saturating_sub(1),
        };
        let Some(page) = bar.live.pages.get(next).copied() else {
            return;
        };
        self.bars[index].live.rolled = Some(at);
        match page.act {
            None => self.set_open(index, true),
            act => self.set_tile(index, act),
        }
    }

    pub fn drift(&mut self, index: usize, (x, y): (f64, f64)) {
        let far = |(from_x, from_y): (f64, f64)| (x - from_x).hypot(y - from_y) > PAGE_REACH;
        if self.bars[index].live.rolled.is_some_and(far) {
            self.forget_roll(index);
        }
    }

    pub fn forget_roll(&mut self, index: usize) {
        if self.bars[index].live.rolled.take().is_some() {
            self.update_input_region(index);
            self.redraw(index);
        }
    }

    fn tick(&mut self) {
        if let Some(timer) = self.acts.ticking.take() {
            self.events.remove(timer);
        }
        let now = SystemTime::now();
        if self.acts.countdown.is_some_and(|it| it.is_over(now)) {
            self.finish_timer();
        }
        let mut next: Option<Duration> = None;
        if let Some(countdown) = &self.acts.countdown {
            let left = countdown.left(now);
            let whole = Duration::from_secs(left.as_nanos().div_ceil(1_000_000_000) as u64);
            self.acts.left = elapsed_label(whole);
            if countdown.is_running() {
                let rest = left.subsec_nanos();
                next = Some(Duration::from_nanos(match rest {
                    0 => 1_000_000_000,
                    rest => u64::from(rest),
                }));
            }
        }
        let looked_at = self
            .bars
            .iter()
            .any(|bar| bar.live.tile == Some(Act::Music));
        if looked_at && let Some(passed) = self.acts.track().filter(|it| it.playing) {
            let passed = passed.passed().unwrap_or_default();
            let rest = Duration::from_nanos(1_000_000_000 - u64::from(passed.subsec_nanos()));
            next = Some(next.map_or(rest, |next| next.min(rest)));
        }
        if let Some(next) = next {
            self.acts.ticking = self
                .events
                .insert_source(Timer::from_duration(next), |_, _, app| {
                    app.acts.ticking = None;
                    let there = app.acts.countdown.is_some();
                    app.tick();
                    if there != app.acts.countdown.is_some() {
                        app.show_acts();
                    }
                    app.redraw_acts();
                    TimeoutAction::Drop
                })
                .ok();
        }
    }

    fn redraw_acts(&mut self) {
        for index in 0..self.bars.len() {
            if self.bars[index].status.mode != Mode::Covered {
                self.redraw(index);
            }
        }
    }

    fn finish_timer(&mut self) {
        let Some(countdown) = self.acts.countdown.take() else {
            return;
        };
        timer::remember(None);
        timer::ring();
        self.close_tiles(Act::Timer);
        let minutes = countdown.minutes();
        let word = if minutes == 1 {
            "minute has"
        } else {
            "minutes have"
        };
        self.receive_note(Note {
            app: String::new(),
            id: TIMER_NOTE,
            title: "Time is up".into(),
            body: format!("{minutes} {word} passed"),
            icon: None,
            lasts: None,
            opens: false,
        });
    }

    fn start_timer(&mut self, minutes: u32) {
        self.acts.minutes = minutes;
        self.acts.countdown = Some(Countdown::new(minutes, SystemTime::now()));
        self.keep_timer();
    }

    fn keep_timer(&mut self) {
        timer::remember(self.acts.countdown.as_ref());
        self.show_acts();
    }

    pub fn wing_act(&self, bar: &Bar) -> Option<Act> {
        bar.live.on(&bar.live.signs)
    }

    pub fn act_at(&self, index: usize, (x, y): (f64, f64)) -> Option<Act> {
        let bar = &self.bars[index];
        if bar.is_open || bar.live.tile.is_some() || bar.status.mode == Mode::Choosing {
            return None;
        }
        let spot = (x as f32, y as f32);
        let spread = bar.live.spread();
        if on_wing(spot, self.clock_center(bar), spread) {
            return self.wing_act(bar);
        }
        let pod = bar.live.on(&bar.live.pods)?;
        on_pod(spot, self.pod_place(bar)).then_some(pod)
    }

    pub fn has_pod(&self, bar: &Bar) -> bool {
        bar.live.on(&bar.live.pods).is_some()
    }

    pub fn pod_place(&self, bar: &Bar) -> f32 {
        let width = COLLAPSED.width + bar.live.spread() * 2.0;
        let lean = match bar.status.mode {
            Mode::Filled => 0.0,
            _ => bar.side.target(),
        };
        pod_center(self.clock_center(bar), width, lean, 1.0)
    }

    pub fn set_tile(&mut self, index: usize, tile: Option<Act>) {
        if self.bars[index].live.tile == tile {
            return;
        }
        if tile.is_some() {
            self.set_open(index, false);
        }
        let live = &mut self.bars[index].live;
        live.tile = tile;
        live.follow();
        live.point(None);
        self.mark_pages(index);
        self.stop_aiming();
        self.hovered = None;
        if tile == Some(Act::Music) {
            self.wish(Wish::Look);
        }
        self.tick();
        self.update_input_region(index);
        self.redraw(index);
        if tile.is_none() {
            self.show_next_note();
        }
    }

    pub fn follow_copy(&mut self, copy: Option<(u32, String)>) {
        let old = self.acts.copy.take();
        let begins = old.is_none();
        if let Some(timer) = old.and_then(|copy| copy.silence) {
            self.events.remove(timer);
        }
        if let Some((percent, name)) = copy {
            let share = percent as f32 / 100.0;
            self.acts.copy_words = (format!("{percent}%"), copy_name(&mut self.text, &name));
            if begins {
                for bar in &mut self.bars {
                    bar.live.copied.jump(share);
                }
            }
            let silence = self
                .events
                .insert_source(Timer::from_duration(PROGRESS_SILENCE), |_, _, app| {
                    if let Some(copy) = &mut app.acts.copy {
                        copy.silence = None;
                    }
                    app.follow_copy(None);
                    TimeoutAction::Drop
                })
                .ok();
            self.acts.copy = Some(Copying { share, silence });
        } else {
            self.close_tiles(Act::Copy);
        }
        self.show_acts();
    }

    pub fn receive_senses(
        &mut self,
        events: &LoopHandle<'static, App>,
    ) -> Result<(), Box<dyn Error>> {
        let (inbox, news) = channel::channel();
        events
            .insert_source(news, |event, _, app| match event {
                channel::Event::Msg(senses::Event::Used(used)) => app.notice_use(used),
                channel::Event::Msg(senses::Event::Joined(name)) => app.receive_note(Note {
                    app: String::new(),
                    id: DEVICE_NOTE,
                    title: name,
                    body: "Connected".into(),
                    icon: None,
                    lasts: Some(NOTE_SHORTEST),
                    opens: false,
                }),
                channel::Event::Closed => {}
            })
            .map_err(|error| error.to_string())?;
        senses::serve(move |event| {
            let _ = inbox.send(event);
        });
        Ok(())
    }

    fn notice_use(&mut self, used: Used) {
        self.acts.noticed = used;
        if self.acts.noticing.is_some() {
            return;
        }
        let timer = Timer::from_duration(SENSE_PATIENCE);
        self.acts.noticing = self
            .events
            .insert_source(timer, |_, _, app| {
                app.acts.noticing = None;
                app.acts.used = app.acts.noticed;
                app.tell_summary();
                app.show_acts();
                TimeoutAction::Drop
            })
            .ok();
    }

    pub fn tell_summary(&mut self) {
        let words = [
            Some(self.vitals.summary()),
            self.acts.used.words().map(String::from),
        ];
        self.summary = words
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("  ·  ");
    }

    pub fn follow_power(&mut self) {
        let charge = vitals::charge();
        let level = Level::of_charge(self.acts.charge, charge);
        self.acts.charge = charge;
        if let Some(level) = level {
            self.show_level(level);
        }
    }

    fn wish(&self, wish: Wish) {
        if let Some(wishes) = &self.acts.wishes {
            let _ = wishes.send(wish);
        }
    }

    pub fn touch_at(&self, index: usize, (x, y): (f64, f64)) -> Option<Touch> {
        let bar = &self.bars[index];
        let act = bar.live.tile?;
        let center = bar.center(TILE_SIZE.0);
        let going = match act {
            Act::Film => self.film_on(bar),
            _ => self.acts.countdown.is_some(),
        };
        let touch = touch_at((x as f32, y as f32), center, (act, going, self.bars.len()))?;
        let track = self.acts.track();
        let usable = match touch {
            Touch::Previous => track.is_some_and(|track| track.goes_back),
            Touch::Next => track.is_some_and(|track| track.goes_on),
            _ => true,
        };
        usable.then_some(touch)
    }

    pub fn use_touch(&mut self, index: usize, touch: Touch) {
        let now = SystemTime::now();
        match touch {
            Touch::Cut => self.ask("cut"),
            Touch::Film(reach, _) => {
                self.filming = Some(reach);
                self.satisfied = true;
                self.set_tile(index, None);
            }
            Touch::Previous => self.wish(Wish::Previous),
            Touch::Toggle => self.wish(Wish::Toggle),
            Touch::Next => self.wish(Wish::Next),
            Touch::Less | Touch::More => {
                self.acts.minutes = stepped(self.acts.minutes, touch == Touch::More);
                self.redraw_all();
            }
            Touch::Start => self.start_timer(self.acts.minutes),
            Touch::Preset(index) => self.start_timer(TIMER_MINUTES[usize::from(index)]),
            Touch::Cancel => {
                self.acts.countdown = None;
                self.keep_timer();
            }
            Touch::Pause | Touch::Extend => {
                if let Some(countdown) = &mut self.acts.countdown {
                    if touch == Touch::Pause {
                        countdown.toggle(now);
                    } else {
                        countdown.extend(now);
                    }
                }
                self.keep_timer();
            }
        }
    }
}

impl App {
    pub fn begin_filming(&mut self, index: usize) {
        if !self.bars[index].live.is_closed() {
            return;
        }
        let Some(reach) = self.filming.take() else {
            return;
        };
        let screen = self.bars[index].status.screen.clone();
        self.order(Order::Film(screen, reach));
    }
}

fn stepped(minutes: u32, more: bool) -> u32 {
    let step = match minutes {
        0..5 => 1,
        5 if !more => 1,
        _ => 5,
    };
    let minutes = if more {
        minutes + step
    } else {
        minutes.saturating_sub(step)
    };
    minutes.clamp(1, TIMER_LONGEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_move_finely_when_short_and_faster_when_long() {
        let up = [1, 4, 5, 25, 180].map(|minutes| stepped(minutes, true));
        assert_eq!(up, [2, 5, 10, 30, 180]);
        let down = [1, 5, 10, 25].map(|minutes| stepped(minutes, false));
        assert_eq!(down, [1, 4, 5, 20]);
    }

    #[test]
    fn at_most_two_things_are_shown_and_a_recording_comes_first() {
        let mut motion = Motion::default();
        let both = [Act::Timer, Act::Music];
        motion.head_to(&both, false);
        let shown = |motion: &Motion| (motion.on(&motion.signs), motion.on(&motion.pods));
        assert_eq!(shown(&motion), (Some(Act::Timer), Some(Act::Music)));
        motion.head_to(&both, true);
        assert_eq!(shown(&motion), (None, Some(Act::Timer)));
        assert_eq!(motion.spread(), FILM_SPREAD);
        motion.head_to(&[Act::Copy, Act::Music], false);
        assert_eq!(shown(&motion), (Some(Act::Copy), Some(Act::Music)));
        motion.head_to(&[Act::Music], false);
        assert_eq!(shown(&motion), (Some(Act::Music), None));
        motion.head_to(&[], false);
        assert_eq!((shown(&motion), motion.spread()), ((None, None), 0.0));
    }
}
