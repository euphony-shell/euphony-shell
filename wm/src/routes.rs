use std::{
    f64::consts::{PI, TAU},
    hash::{BuildHasher, Hasher, RandomState},
};

use smithay::utils::{Logical, Point, Rectangle};

use crate::config::{LOOP_REACH, ROUTE_EDGE, WEAVE_REACH, WHIRL_REACH};

type Place = Point<f64, Logical>;

const FREEDOM: f64 = 0.7;
const MARKS: usize = 128;
const GATHERING: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Arc,
    Loop,
    Whirl,
    Weave,
    Sling,
}

#[derive(Debug, Clone, Copy)]
pub struct Route {
    kind: Kind,
    from: Place,
    to: Place,
    area: Rectangle<f64, Logical>,
    side: f64,
    bend: f64,
    tilt: f64,
    marks: [f64; MARKS + 1],
}

pub struct Dice(u64);

impl Dice {
    pub fn shaken() -> Self {
        Self(RandomState::new().build_hasher().finish() | 1)
    }

    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }
}

pub fn smooth(share: f64) -> f64 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

pub fn between(progress: f64, from: f64, to: f64) -> f64 {
    ((progress - from) / (to - from)).clamp(0.0, 1.0)
}

fn mix(a: Place, b: Place, share: f64) -> Place {
    (a.x + (b.x - a.x) * share, a.y + (b.y - a.y) * share).into()
}

impl Kind {
    const ALL: [Self; 5] = [Self::Arc, Self::Loop, Self::Whirl, Self::Weave, Self::Sling];

    fn pick(dice: &mut Dice, besides: Option<Self>) -> Self {
        let free: Vec<Self> = Self::ALL
            .into_iter()
            .filter(|kind| Some(*kind) != besides)
            .collect();
        free[(dice.roll() * free.len() as f64) as usize]
    }
}

impl Route {
    pub fn random(
        dice: &mut Dice,
        besides: Option<Kind>,
        (from, to): (Place, Place),
        area: Rectangle<f64, Logical>,
    ) -> Self {
        let mut route = Self {
            kind: Kind::pick(dice, besides),
            from,
            to,
            area,
            side: if dice.roll() < 0.5 { -1.0 } else { 1.0 },
            bend: 0.18 + 0.2 * dice.roll(),
            tilt: (dice.roll() * 2.0 - 1.0) * FREEDOM,
            marks: [0.0; MARKS + 1],
        };
        let mut before = from;
        for mark in 1..=MARKS {
            let spot = route.spot(mark as f64 / MARKS as f64);
            let gone = (spot.x - before.x).hypot(spot.y - before.y);
            route.marks[mark] = route.marks[mark - 1] + gone;
            before = spot;
        }
        route
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn length(&self) -> f64 {
        self.marks[MARKS]
    }

    pub fn at(&self, share: f64) -> Place {
        let share = share.clamp(0.0, 1.0);
        let gone = if share < GATHERING {
            share * share / (2.0 * GATHERING)
        } else {
            share - GATHERING / 2.0
        };
        let gone = gone / (1.0 - GATHERING / 2.0) * self.length();
        let next = self.marks.partition_point(|mark| *mark < gone);
        let next = next.clamp(1, MARKS);
        let (low, high) = (self.marks[next - 1], self.marks[next]);
        let part = if high > low {
            between(gone, low, high)
        } else {
            1.0
        };
        self.spot((next as f64 - 1.0 + part) / MARKS as f64)
    }

    fn spot(&self, share: f64) -> Place {
        let (from, to) = (self.from, self.to);
        let gone = match self.kind {
            Kind::Whirl => between(share, 0.4, 1.0),
            _ => share,
        };
        let gone = gone * gone * (1.6 - 0.6 * gone);
        let reach = (to.x - from.x).hypot(to.y - from.y);
        let aside = self.side * reach * self.bend;
        let control = match self.kind {
            Kind::Sling => Place::from((
                from.x - (to.x - from.x) * 0.3 + aside * 1.4,
                from.y - (to.y - from.y) * 0.45,
            )),
            Kind::Weave => mix(from, to, 0.5),
            _ => Place::from((
                (from.x + to.x) / 2.0 + aside * 1.4,
                (from.y + to.y) / 2.0 + reach * 0.12,
            )),
        };
        let spot = mix(mix(from, control, gone), mix(control, to, gone), gone);
        self.kept(spot + self.wander(share, reach), share)
    }

    fn wander(&self, share: f64, reach: f64) -> Place {
        let circle = |begun: f64, ended: f64, turns: f64, round: f64| {
            let turned = smooth(between(share, begun, ended)) * turns * TAU;
            let round = round.min(reach * 0.28);
            let middle = self.area.loc + self.area.size.downscale(2.0).to_point();
            let inward = (middle.y - self.from.y).atan2(middle.x - self.from.x) + self.tilt;
            let turned = inward + PI + turned * self.side;
            Place::from((
                (inward.cos() + turned.cos()) * round,
                (inward.sin() + turned.sin()) * round,
            ))
        };
        match self.kind {
            Kind::Loop => circle(0.12, 0.88, 1.0, LOOP_REACH),
            Kind::Whirl => circle(0.0, 0.72, 2.0, WHIRL_REACH),
            Kind::Weave if reach > 0.0 => {
                let swing = (share * TAU * 1.5).sin() * (share * PI).sin();
                let swing = swing * WEAVE_REACH.min(reach * 0.3) * self.side;
                let (x, y) = (self.to.x - self.from.x, self.to.y - self.from.y);
                Place::from((-y / reach * swing, x / reach * swing))
            }
            _ => Place::default(),
        }
    }

    fn kept(&self, spot: Place, share: f64) -> Place {
        let edge = |start: f64, length: f64, from: f64, to: f64, at: f64| {
            let near = from + (to - from) * share;
            let low = (start + ROUTE_EDGE).min(near);
            let high = (start + length - ROUTE_EDGE).max(near);
            at.clamp(low, high)
        };
        let Rectangle { loc, size } = self.area;
        (
            edge(loc.x, size.w, self.from.x, self.to.x, spot.x),
            edge(loc.y, size.h, self.from.y, self.to.y, spot.y),
        )
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_route_starts_ends_and_stays_on_the_screen_without_a_jump() {
        let area = Rectangle::from_size((1920.0, 1080.0).into());
        let to = Place::from((960.0, 16.0));
        let mut dice = Dice::shaken();
        let mut last = None;
        for turn in 0..400 {
            let from = Place::from((40.0 + 1840.0 * dice.roll(), 60.0 + 980.0 * dice.roll()));
            let route = Route::random(&mut dice, last, (from, to), area);
            assert_ne!(Some(route.kind()), last, "twice the same way");
            last = Some(route.kind());
            let apart = |a: Place, b: Place| (a.x - b.x).hypot(a.y - b.y);
            assert!(apart(route.at(0.0), from) < 0.01, "{route:?}");
            assert!(apart(route.at(1.0), to) < 0.01, "{route:?}");
            let mut before = from;
            for step in 1..=200 {
                let now = route.at(f64::from(step) / 200.0);
                assert!(apart(now, before) < 60.0, "{turn}: {route:?} at {step}");
                assert!(area.contains(now), "{route:?} leaves the screen at {now:?}");
                before = now;
            }
        }
    }

    #[test]
    fn every_way_is_flown_at_the_same_speed() {
        let area = Rectangle::from_size((1920.0, 1080.0).into());
        let to = Place::from((960.0, 16.0));
        let mut dice = Dice::shaken();
        for _ in 0..400 {
            let from = Place::from((200.0 + 1520.0 * dice.roll(), 300.0 + 600.0 * dice.roll()));
            let route = Route::random(&mut dice, None, (from, to), area);
            let step = route.length() / 200.0;
            for turn in 1..=200 {
                let [a, b] = [turn - 1, turn].map(|turn| route.at(f64::from(turn) / 200.0));
                let gone = (a.x - b.x).hypot(a.y - b.y);
                assert!(gone < step * 1.25, "{gone} of {step}: {:?}", route.kind());
            }
        }
    }

    #[test]
    fn all_ways_come_up() {
        let mut dice = Dice::shaken();
        let seen: Vec<Kind> = (0..200).map(|_| Kind::pick(&mut dice, None)).collect();
        assert!(Kind::ALL.iter().all(|kind| seen.contains(kind)));
    }
}
