use std::time::Duration;

use euphony_ui::{
    config::COLLAPSED,
    places::with_horizon,
    style::{pace, seat},
};
use smithay::{
    desktop::Window,
    output::Output,
    utils::{Logical, Point, Rectangle},
};

use crate::{
    clients::{hide, is_filled, tell},
    config::{
        FLIGHT_SECONDS, LOCK_FLIGHTS, LOCK_LAUNCHED, LOCK_ROUTE, LOCK_STAGGER, NOTCH_DEPTH,
        STAR_SIZE, STAR_SPEED, TRAIL_LENGTH, TRAIL_SPACING, WAVE_COUNT, WAVE_DELAY, WAVE_SECONDS,
        WAVE_SIZE,
    },
    routes::{Dice, Kind, Route, between, smooth},
    state::Euphony,
};

const SHRUNK: f64 = 0.46;
const LAUNCHED: f64 = 0.34;
const SWALLOWED: f64 = 0.92;
const LOCK_TRIES: usize = 8;

pub struct Minimized {
    window: Window,
    screen: String,
    offset: Point<i32, Logical>,
}

pub struct Flight {
    pub window: Window,
    pub place: Rectangle<i32, Logical>,
    screen: String,
    home: String,
    notch: Point<f64, Logical>,
    route: Route,
    locking: bool,
    progress: f64,
    leaving: bool,
    at: Duration,
}

pub struct Wave {
    screen: String,
    center: Point<f64, Logical>,
    begun: Duration,
    at: Duration,
}

pub struct Stars {
    pub flights: Vec<Flight>,
    pub waves: Vec<Wave>,
    minimized: Vec<Minimized>,
    dice: Dice,
    last: Option<Kind>,
}

pub struct Spot {
    pub center: Point<f64, Logical>,
    pub size: f64,
    pub alpha: f32,
}

fn middle(rect: Rectangle<i32, Logical>) -> Point<f64, Logical> {
    rect.loc.to_f64() + rect.size.to_f64().downscale(2.0).to_point()
}

impl Flight {
    pub fn is_on(&self, output: &Output) -> bool {
        self.screen == output.name()
    }

    pub fn passes(&self, output: &Output) -> bool {
        self.is_on(output) || self.home != self.screen
    }

    pub fn progress(&self) -> f64 {
        self.progress
    }

    pub fn is_locking(&self) -> bool {
        self.locking
    }

    fn rests(&self) -> bool {
        self.progress == f64::from(self.leaving)
    }

    pub fn body(&self) -> Option<(Rectangle<f64, Logical>, f32)> {
        let share = between(self.progress, 0.0, SHRUNK);
        if share >= 1.0 {
            return None;
        }
        let size = self.place.size.to_f64();
        let shrink = smooth(share);
        let (width, height) = (
            size.w + (STAR_SIZE * 0.5 - size.w) * shrink,
            size.h + (STAR_SIZE * 0.5 - size.h) * shrink,
        );
        let center = middle(self.place);
        let corner = center - Point::from((width / 2.0, height / 2.0));
        let alpha = 1.0 - smooth(between(share, 0.55, 1.0));
        Some((Rectangle::new(corner, (width, height).into()), alpha as f32))
    }

    fn stretch(&self) -> f64 {
        let usual = FLIGHT_SECONDS * (SWALLOWED - LAUNCHED);
        let length = self.route.length();
        let length = if self.locking {
            length.min(LOCK_ROUTE)
        } else {
            length
        };
        (length / STAR_SPEED / usual).max(1.0)
    }

    fn path(&self, progress: f64) -> Point<f64, Logical> {
        self.route.at(between(progress, LAUNCHED, SWALLOWED))
    }

    pub fn star(&self) -> Option<Spot> {
        let born = smooth(between(self.progress, 0.18, SHRUNK));
        let gone = smooth(between(self.progress, SWALLOWED - 0.06, 1.0));
        let strength = born * (1.0 - gone);
        (strength > 0.0).then(|| {
            let flare = 1.0 + 0.5 * (1.0 - (between(self.progress, 0.2, 0.55) * 2.0 - 1.0).abs());
            Spot {
                center: self.path(self.progress),
                size: STAR_SIZE * flare * (0.35 + 0.65 * strength),
                alpha: strength as f32,
            }
        })
    }

    pub fn trail(&self) -> Vec<Spot> {
        let now = self.path(self.progress);
        let gone = smooth(between(self.progress, SWALLOWED, 1.0));
        (1..=TRAIL_LENGTH)
            .filter_map(|step| {
                let back = self.progress - step as f64 * TRAIL_SPACING / self.stretch();
                let center = self.path(back);
                let fade = 1.0 - step as f64 / (TRAIL_LENGTH + 1) as f64;
                let apart = (center.x - now.x).hypot(center.y - now.y);
                (back > LAUNCHED && apart > 1.0).then_some(Spot {
                    center,
                    size: STAR_SIZE * 0.34 * fade,
                    alpha: (fade * fade * (1.0 - gone)) as f32,
                })
            })
            .collect()
    }

    fn advance(&mut self, now: Duration) {
        let time = now.saturating_sub(self.at).as_secs_f64() * f64::from(pace());
        self.at = self.at.max(now);
        let flying = (LAUNCHED..SWALLOWED).contains(&self.progress);
        let length = if flying { self.stretch() } else { 1.0 };
        let step = time / (FLIGHT_SECONDS * length);
        let step = if self.leaving { step } else { -step };
        self.progress = (self.progress + step).clamp(0.0, 1.0);
    }
}

impl Wave {
    pub fn is_on(&self, output: &Output) -> bool {
        self.screen == output.name()
    }

    fn age(&self) -> f64 {
        self.at.saturating_sub(self.begun).as_secs_f64() * f64::from(pace())
    }

    pub fn rings(&self) -> Vec<Spot> {
        let age = self.age();
        (0..WAVE_COUNT)
            .filter_map(|ring| {
                let share = (age - ring as f64 * WAVE_DELAY) / WAVE_SECONDS;
                (0.0..1.0).contains(&share).then(|| {
                    let grown = 1.0 - (1.0 - share).powi(3);
                    let weight = 1.0 - ring as f64 * 0.3;
                    Spot {
                        center: self.center,
                        size: 40.0 + (WAVE_SIZE * weight - 40.0) * grown,
                        alpha: ((1.0 - share).powf(1.6) * weight) as f32,
                    }
                })
            })
            .collect()
    }

    fn lasts(&self) -> bool {
        let age = self.age();
        age < WAVE_SECONDS + WAVE_COUNT as f64 * WAVE_DELAY
    }
}

impl Stars {
    pub fn moving(&self) -> bool {
        self.flights.iter().any(|flight| !flight.rests()) || !self.waves.is_empty()
    }

    pub fn flying(&self, window: &Window) -> bool {
        self.flights.iter().any(|flight| &flight.window == window)
    }

    pub fn hidden(&self) -> impl Iterator<Item = &Window> {
        let leaving = self
            .flights
            .iter()
            .filter(|flight| flight.leaving && !flight.locking);
        self.minimized
            .iter()
            .map(|minimized| &minimized.window)
            .chain(leaving.map(|flight| &flight.window))
    }

    pub fn forget(&mut self, window: &Window) {
        self.minimized
            .retain(|minimized| &minimized.window != window);
        self.flights.retain(|flight| &flight.window != window);
    }
}

impl Default for Stars {
    fn default() -> Self {
        Self {
            flights: Vec::new(),
            waves: Vec::new(),
            minimized: Vec::new(),
            dice: Dice::shaken(),
            last: None,
        }
    }
}

impl Stars {
    fn route(
        &mut self,
        place: Rectangle<i32, Logical>,
        notch: Point<f64, Logical>,
        area: Rectangle<i32, Logical>,
        longest: f64,
    ) -> Route {
        let ends = (middle(place), notch);
        let area = area.to_f64();
        let mut route = Route::random(&mut self.dice, self.last, ends, area);
        for _ in 0..LOCK_TRIES {
            if route.length() <= longest {
                break;
            }
            route = Route::random(&mut self.dice, self.last, ends, area);
        }
        self.last = Some(route.kind());
        route
    }

    fn locking(&self) -> impl Iterator<Item = &Flight> {
        self.flights.iter().filter(|flight| flight.locking)
    }

    pub fn clears_for_lock(&self) -> bool {
        self.locking().any(|flight| !flight.rests())
    }

    pub fn left_for_lock(&self) -> bool {
        let mut flights = self.locking().peekable();
        flights.peek().is_none() || flights.any(|flight| flight.progress >= LOCK_LAUNCHED)
    }

    pub fn land(&mut self) {
        for flight in self.flights.iter_mut().filter(|flight| flight.locking) {
            flight.progress = f64::from(flight.leaving);
        }
    }
}

type Landing = (String, Point<f64, Logical>, Rectangle<i32, Logical>);

fn apart(from: Rectangle<i32, Logical>, to: Rectangle<i32, Logical>) -> i64 {
    let gap = middle(from) - middle(to);
    (gap.x * gap.x + gap.y * gap.y) as i64
}

impl Euphony {
    fn horizons(&self) -> Vec<Output> {
        let outputs: Vec<&Output> = self.space.outputs().collect();
        let names: Vec<String> = outputs.iter().map(|output| output.name()).collect();
        let main = self.choices.main_screen.as_deref();
        let chosen = with_horizon(&self.choices.without_horizon, main, &names);
        let chosen = outputs.into_iter().zip(chosen).filter(|(_, on)| *on);
        chosen.map(|(output, _)| output.clone()).collect()
    }

    pub fn has_horizon(&self, output: &Output) -> bool {
        self.horizons().contains(output)
    }

    fn horizon_for(&self, output: &Output) -> Option<Output> {
        let horizons = self.horizons();
        if horizons.contains(output) {
            return Some(output.clone());
        }
        let here = self.space.output_geometry(output)?;
        horizons
            .into_iter()
            .min_by_key(|other| Some(apart(here, self.space.output_geometry(other)?)))
    }

    pub fn is_served(&self, output: &Output, horizon: &Output) -> bool {
        self.horizon_for(output).as_ref() == Some(horizon)
    }

    pub fn stars_on(&self, horizon: &Output) -> impl Iterator<Item = &Window> {
        let screens: Vec<String> = self
            .space
            .outputs()
            .filter(|output| self.is_served(output, horizon))
            .map(Output::name)
            .collect();
        self.stars
            .minimized
            .iter()
            .filter(move |minimized| screens.contains(&minimized.screen))
            .map(|minimized| &minimized.window)
    }

    fn landing(&self, output: &Output, besides: &Window) -> Option<Landing> {
        let home = self.horizon_for(output)?;
        let area = self.space.output_geometry(output)?;
        let whole = area.merge(self.space.output_geometry(&home)?);
        Some((home.name(), self.notch_on(&home, besides)?, whole))
    }

    pub fn fly_for_lock(&mut self, leaving: bool) {
        let now: Duration = self.clock.now().into();
        self.stars
            .flights
            .retain(|flight| !flight.locking || !flight.rests());
        for flight in &mut self.stars.flights {
            if flight.locking {
                flight.advance(now);
                flight.leaving = leaving;
            }
        }
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for output in outputs {
            let windows: Vec<Window> = self
                .space
                .elements()
                .rev()
                .filter(|window| self.screen_of(window).as_ref() == Some(&output))
                .filter(|window| !self.stars.flying(window))
                .take(LOCK_FLIGHTS)
                .cloned()
                .collect();
            let mut notches = None;
            for (turn, window) in windows.into_iter().enumerate() {
                let (Some(place), Some((home, notch, area))) = (
                    self.space.element_geometry(&window),
                    self.landing(&output, &window),
                ) else {
                    continue;
                };
                let route = self.stars.route(place, notch, area, LOCK_ROUTE);
                self.stars.flights.push(Flight {
                    window,
                    place,
                    screen: output.name(),
                    home: home.clone(),
                    notch,
                    route,
                    locking: true,
                    progress: f64::from(!leaving),
                    leaving,
                    at: now + LOCK_STAGGER * turn as u32,
                });
                notches = Some((home, notch));
            }
            if let Some((home, notch)) = notches.filter(|_| !leaving) {
                self.ripple(home, notch);
            }
        }
    }

    fn notch_on(&self, output: &Output, besides: &Window) -> Option<Point<f64, Logical>> {
        let area = self.space.output_geometry(output)?;
        let across = |window: &Window| {
            window != besides
                && is_filled(window)
                && self.screen_of(window).as_ref() == Some(output)
        };
        let lean = if self.space.elements().any(across) {
            0.0
        } else {
            self.style.lean()
        };
        let x = seat(lean, area.size.w as f32, COLLAPSED.width);
        Some(area.loc.to_f64() + Point::from((f64::from(x), NOTCH_DEPTH)))
    }

    pub fn minimize(&mut self, window: &Window) {
        let Some(output) = self.screen_of(window) else {
            return;
        };
        let (Some(place), Some((home, notch, whole)), Some(area)) = (
            self.space.element_geometry(window),
            self.landing(&output, window),
            self.space.output_geometry(&output),
        ) else {
            return;
        };
        let now = self.clock.now().into();
        let returning = self
            .stars
            .flights
            .iter_mut()
            .find(|flight| &flight.window == window);
        if let Some(flight) = returning {
            flight.advance(now);
            flight.leaving = true;
            flight.locking = false;
        } else {
            let route = self.stars.route(place, notch, whole, f64::INFINITY);
            self.stars.flights.push(Flight {
                window: window.clone(),
                place,
                screen: output.name(),
                home,
                notch,
                route,
                locking: false,
                progress: 0.0,
                leaving: true,
                at: now,
            });
        }
        self.stars.minimized.push(Minimized {
            window: window.clone(),
            screen: output.name(),
            offset: place.loc - area.loc,
        });
        self.motions.forget(window);
        self.doors.forget(window);
        self.homes.retain(|home| &home.window != window);
        window.set_activated(false);
        tell(window);
        hide(window, true);
        self.space.unmap_elem(window);
        self.active_screen = Some(output.clone());
        let next = self.top_window_on(&output);
        self.focus(next);
    }

    pub fn restore(&mut self, window: &Window) -> bool {
        let stars = &mut self.stars;
        let Some(index) = stars
            .minimized
            .iter()
            .position(|minimized| &minimized.window == window)
        else {
            return false;
        };
        let minimized = stars.minimized.remove(index);
        hide(window, false);
        let output = self
            .space
            .outputs()
            .find(|output| output.name() == minimized.screen)
            .cloned()
            .or_else(|| self.active_output());
        let Some(output) = output else {
            self.stars.minimized.push(minimized);
            return true;
        };
        let (Some(area), Some((home, notch, whole))) = (
            self.space.output_geometry(&output),
            self.landing(&output, window),
        ) else {
            return true;
        };
        let corner = area.loc + minimized.offset;
        self.space.map_element(window.clone(), corner, false);
        self.space.refresh();
        self.fit_window(window);
        let place = self
            .space
            .element_geometry(window)
            .unwrap_or(Rectangle::new(corner, window.geometry().size));
        let now = self.clock.now().into();
        let leaving = self
            .stars
            .flights
            .iter_mut()
            .find(|flight| &flight.window == window);
        if let Some(flight) = leaving {
            flight.advance(now);
            flight.leaving = false;
        } else {
            let route = self.stars.route(place, notch, whole, f64::INFINITY);
            self.stars.flights.push(Flight {
                window: window.clone(),
                place,
                screen: output.name(),
                home: home.clone(),
                notch,
                route,
                locking: false,
                progress: 1.0,
                leaving: false,
                at: now,
            });
            self.ripple(home, notch);
        }
        self.focus(Some(window.clone()));
        true
    }

    fn ripple(&mut self, screen: String, center: Point<f64, Logical>) {
        let now = self.clock.now().into();
        self.watchers.tell(&format!("bump\t{screen}\n"));
        self.stars.waves.push(Wave {
            screen,
            center,
            begun: now,
            at: now,
        });
    }

    pub fn advance_stars(&mut self) {
        if !self.stars.moving() {
            return;
        }
        let now: Duration = self.clock.now().into();
        let mut arrived: Vec<(String, Point<f64, Logical>)> = Vec::new();
        let locked = self.lock.is_on();
        self.stars.flights.retain_mut(|flight| {
            let before = flight.progress;
            flight.advance(now);
            if flight.leaving && before < SWALLOWED && flight.progress >= SWALLOWED {
                arrived.push((flight.home.clone(), flight.notch));
            }
            !flight.rests() || (flight.locking && flight.leaving && locked)
        });
        for (screen, notch) in arrived {
            self.ripple(screen, notch);
        }
        self.stars.waves.retain_mut(|wave| {
            wave.at = now;
            wave.lasts()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(progress: f64) -> Point<f64, Logical> {
        let share = between(progress, LAUNCHED, SWALLOWED);
        Point::from((share, share))
    }

    #[test]
    fn stages_overlap_so_nothing_disappears_in_between() {
        const { assert!(LAUNCHED < SHRUNK && SHRUNK < SWALLOWED) };
        assert_eq!(path(0.0), (0.0, 0.0).into());
        assert_eq!(path(1.0), (1.0, 1.0).into());
    }

    #[test]
    fn a_wave_grows_fades_and_ends() {
        let mut wave = Wave {
            screen: "screen".into(),
            center: (960.0, 16.0).into(),
            begun: Duration::ZERO,
            at: Duration::from_millis(30),
        };
        let first = wave.rings();
        wave.at = Duration::from_millis(250);
        let later = wave.rings();
        assert!(later[0].size > first[0].size && later[0].alpha < first[0].alpha);
        assert!(wave.lasts());
        wave.at = Duration::from_secs(3);
        assert!(wave.rings().is_empty() && !wave.lasts());
    }
}
