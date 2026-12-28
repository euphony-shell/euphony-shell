use std::f32::consts::TAU;

use cosmic_text::Weight;

use super::{HINT_WORDS, INK, between, clear, ink, paced};
use crate::{
    canvas::star,
    config::{
        LOCK_STARS,
        lock_motion::{
            BUMP, CARET, CARET_MOVES, CHECK, DONE, HINT, HOT, SHAKE, STAR_MOVES, STAR_POPS,
            STAR_SHOWS, STAR_TURNS,
        },
    },
    sheet::{Frame, Sheet},
    spring::Spring,
    text::Align,
};

pub(super) const SIZE: (f32, f32) = (290.0, 44.0);
const SMALL: f32 = 64.0;
const STEP: f32 = 22.0;
const REACH: f32 = 8.0;
const ORBIT: f32 = 13.0;
const SPIN: f32 = 4.6;
const SPINNERS: usize = 5;
const BEFORE_WORDS: f32 = -66.0;
const TREMBLE: f32 = 150.0;
const FALL: (f32, f32) = (260.0, 44.0);
const WARM: [u8; 4] = [232, 140, 140, 255];
const GONE: f32 = 0.01;

#[derive(Clone, Copy, PartialEq)]
enum Fate {
    Held,
    Erased,
    Falls(f32),
}

struct Star {
    x: Spring,
    size: Spring,
    turn: Spring,
    shown: Spring,
    fate: Fate,
    seat: Option<f32>,
    since: f32,
}

pub(super) struct Field {
    stars: Vec<Star>,
    hint: Spring,
    caret: Spring,
    caret_x: Spring,
    bump: Spring,
    shake: Spring,
    hot: Spring,
    check: Spring,
    done: Spring,
    spin: f32,
    letters: usize,
    open: bool,
}

impl Star {
    fn at(x: f32) -> Self {
        let mut star = Self {
            x: paced(STAR_MOVES),
            size: paced(STAR_POPS),
            turn: paced(STAR_TURNS),
            shown: paced(STAR_SHOWS),
            fate: Fate::Held,
            seat: None,
            since: 0.0,
        };
        star.x.jump(x);
        star.turn.jump(-1.6);
        star.turn.set_target(0.0);
        star.size.set_target(1.0);
        star.shown.set_target(1.0);
        star
    }

    fn springs(&self) -> [&Spring; 4] {
        [&self.x, &self.size, &self.turn, &self.shown]
    }

    fn leave(&mut self, fate: Fate) {
        self.fate = fate;
        self.shown.set_target(0.0);
        let left = if fate == Fate::Erased { 0.0 } else { 0.5 };
        self.size.set_target(left);
    }
}

impl Field {
    pub fn new() -> Self {
        let mut field = Self {
            stars: Vec::new(),
            hint: paced(HINT),
            caret: paced(CARET),
            caret_x: paced(CARET_MOVES),
            bump: paced(BUMP),
            shake: paced(SHAKE),
            hot: paced(HOT),
            check: paced(CHECK),
            done: paced(DONE),
            spin: 0.0,
            letters: 0,
            open: false,
        };
        field.hint.jump(1.0);
        field.caret_x.jump(BEFORE_WORDS);
        field
    }

    #[cfg(test)]
    pub fn letters(&self) -> usize {
        self.letters
    }

    pub fn open(&mut self, open: bool) {
        self.open = open;
        self.caret.set_target(f32::from(open));
    }

    pub fn blink(&mut self) {
        let lit = self.open && self.caret.target() == 0.0;
        self.caret.set_target(f32::from(lit));
    }

    pub fn count(&mut self, letters: usize) {
        let more = letters > self.letters;
        if letters != self.letters {
            self.bump.push(if more { 2.6 } else { -1.6 });
        }
        self.letters = letters;
        let seen = letters.min(LOCK_STARS);
        while self.held().count() < seen {
            self.stars.push(Star::at(self.caret_x.value));
        }
        let mut spare = self.held().count() - seen;
        for star in self.stars.iter_mut().rev() {
            if spare > 0 && star.fate == Fate::Held {
                star.leave(Fate::Erased);
                spare -= 1;
            }
        }
        self.arrange();
    }

    fn held(&self) -> impl Iterator<Item = &Star> {
        self.stars.iter().filter(|star| star.fate == Fate::Held)
    }

    fn arrange(&mut self) {
        let count = self.held().count();
        let middle = (count as f32 - 1.0) / 2.0;
        let held = self.stars.iter_mut().filter(|star| star.fate == Fate::Held);
        for (index, star) in held.enumerate() {
            star.x.set_target((index as f32 - middle) * STEP);
        }
        let empty = count == 0 && self.check.target() == 0.0;
        self.hint.set_target(f32::from(empty));
        self.caret_x.set_target(if count > 0 {
            count as f32 * STEP / 2.0 + 4.0
        } else {
            BEFORE_WORDS
        });
        self.caret.set_target(f32::from(self.open));
    }

    pub fn check(&mut self) {
        self.check.set_target(1.0);
        self.open(false);
        let count = self.held().count();
        let turning = count.min(SPINNERS);
        let first = (count - turning) / 2;
        let held = self.stars.iter_mut().filter(|star| star.fate == Fate::Held);
        for (index, star) in held.enumerate() {
            let seat = index.checked_sub(first).filter(|seat| *seat < turning);
            star.seat = seat.map(|seat| seat as f32 / turning as f32 * TAU);
            star.shown.set_target(f32::from(star.seat.is_some()));
        }
    }

    pub fn refuse(&mut self) {
        self.check.set_target(0.0);
        self.shake.push(TREMBLE);
        self.hot.jump(1.0);
        self.hot.set_target(0.0);
        let middle = (self.held().count() as f32 - 1.0) / 2.0;
        let held = self.stars.iter_mut().filter(|star| star.fate == Fate::Held);
        for (index, star) in held.enumerate() {
            star.leave(if star.seat.is_some() {
                Fate::Falls((index as f32 - middle) * 26.0)
            } else {
                Fate::Erased
            });
        }
        self.letters = 0;
        self.open(true);
        self.arrange();
    }

    pub fn accept(&mut self) {
        self.done.set_target(1.0);
    }

    pub fn calm(&mut self) {
        self.check.set_target(0.0);
        for star in self.stars.iter_mut().filter(|star| star.fate == Fate::Held) {
            star.shown.set_target(1.0);
        }
    }

    pub fn accepted(&self) -> f32 {
        self.done.value
    }

    fn springs(&self) -> [&Spring; 8] {
        [
            &self.hint,
            &self.caret,
            &self.caret_x,
            &self.bump,
            &self.shake,
            &self.hot,
            &self.check,
            &self.done,
        ]
    }

    pub fn step(&mut self, elapsed: f32) {
        for spring in [
            &mut self.hint,
            &mut self.caret,
            &mut self.bump,
            &mut self.hot,
            &mut self.check,
            &mut self.done,
        ] {
            spring.step(elapsed);
        }
        self.caret_x.step_pixels(elapsed);
        self.shake.step_pixels(elapsed);
        for star in &mut self.stars {
            star.x.step_pixels(elapsed);
            star.size.step(elapsed);
            star.turn.step(elapsed);
            star.shown.step(elapsed);
            if star.fate != Fate::Held {
                star.since += elapsed;
            }
        }
        self.stars
            .retain(|star| star.fate == Fate::Held || star.shown.value > GONE);
        if self.check.rests_at(false) {
            self.spin = 0.0;
        } else {
            self.spin = (self.spin + SPIN * elapsed) % TAU;
        }
    }

    pub fn settled(&self) -> bool {
        let turning = self.done.target() == 0.0 && !self.check.rests_at(false);
        !turning
            && self.springs().into_iter().all(Spring::settled)
            && self
                .stars
                .iter()
                .all(|star| star.springs().into_iter().all(Spring::settled))
    }

    pub fn frame(&self, x: f32, y: f32, scale: f32, shown: f32) -> Frame {
        let check = clear(self.check.value);
        let bump = self.bump.value;
        let wide = between(between(SIZE.1, SIZE.0, shown), SMALL, check) * (1.0 + 0.012 * bump);
        let tall = SIZE.1 * (1.0 + 0.02 * bump);
        [
            x + (self.shake.value - wide / 2.0) * scale,
            y + (SIZE.1 - tall) / 2.0 * scale,
            wide * scale,
            tall * scale,
        ]
    }

    pub fn edge(&self, shown: f32) -> ([u8; 4], f32) {
        let hot = clear(self.hot.value);
        let lit = 0.25 * clear(shown) * (1.0 - clear(self.check.value));
        let color = std::array::from_fn(|part| {
            between(f32::from(INK[part]), f32::from(WARM[part]), hot).round() as u8
        });
        (color, between(lit, 0.75, hot))
    }

    pub fn draw(&self, sheet: &mut Sheet, (x, y): (f32, f32), scale: f32) {
        let x = x + self.shake.value * scale;
        let check = clear(self.check.value);
        let done = self.done.value;
        let hint = clear(self.hint.value);
        let look = ink(15.0 * scale, Weight::MEDIUM, Align::Center);
        let at = (x + between(14.0, 0.0, hint) * scale, y);
        sheet.text(HINT_WORDS, at, look, 0.66 * hint * (1.0 - check));
        let caret = [
            x + (self.caret_x.value - 1.0) * scale,
            y - 9.5 * scale,
            2.0 * scale,
            19.0 * scale,
        ];
        let lit = clear(self.caret.value) * (1.0 - check);
        sheet.panel(caret, scale, INK, lit);
        for star_here in &self.stars {
            let mut size = star_here.size.value.max(0.0) * between(1.0, 0.62, check);
            let mut shown = clear(star_here.shown.value);
            let (sin, cos) = (self.spin + star_here.seat.unwrap_or(0.0)).sin_cos();
            let round = if star_here.seat.is_some() {
                ORBIT * (1.0 - done)
            } else {
                0.0
            };
            let mut at = (
                between(star_here.x.value, cos * round, check),
                sin * round * check,
            );
            match star_here.fate {
                Fate::Held if star_here.seat == Some(0.0) => size *= 1.0 + 1.4 * done,
                Fate::Held => shown *= clear(1.0 - done),
                Fate::Erased => {}
                Fate::Falls(aside) => {
                    let since = star_here.since;
                    at.0 += aside * since * 4.0;
                    at.1 += since * since * FALL.0 - since * FALL.1;
                }
            }
            let turn = star_here.turn.value + check * self.spin;
            let at = (x + at.0 * scale, y + at.1 * scale);
            sheet.path(star(at, REACH * scale * size, turn), None, INK, shown);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(field: &mut Field, seconds: f32) {
        for _ in 0..(seconds * 120.0) as u32 {
            field.step(1.0 / 120.0);
        }
    }

    #[test]
    fn stars_follow_the_letters() {
        let mut field = Field::new();
        field.open(true);
        for letters in 1..=20 {
            field.count(letters);
        }
        assert_eq!(field.held().count(), LOCK_STARS);
        field.count(3);
        assert_eq!(field.held().count(), 3);
        run(&mut field, 3.0);
        assert_eq!(field.stars.len(), 3);
        assert!(field.settled());
        let places: Vec<_> = field.stars.iter().map(|star| star.x.value).collect();
        assert_eq!(places, [-STEP, 0.0, STEP]);
        assert!(field.caret_x.value > STEP);
    }

    #[test]
    fn only_a_few_stars_turn_while_a_long_word_is_checked() {
        let mut field = Field::new();
        field.open(true);
        field.count(20);
        run(&mut field, 1.0);
        field.check();
        run(&mut field, 2.0);
        let seen = |field: &Field| {
            let shown = field.stars.iter().filter(|star| star.shown.value > GONE);
            shown.count()
        };
        assert_eq!(seen(&field), SPINNERS);
        field.calm();
        run(&mut field, 2.0);
        assert_eq!(seen(&field), LOCK_STARS);
        field.check();
        run(&mut field, 2.0);
        field.refuse();
        let falls = |star: &&Star| matches!(star.fate, Fate::Falls(_));
        assert_eq!(field.stars.iter().filter(falls).count(), SPINNERS);
        run(&mut field, 4.0);
        assert!(field.settled() && field.stars.is_empty());
    }

    #[test]
    fn a_wrong_word_falls_and_a_blink_rests() {
        let mut field = Field::new();
        field.open(true);
        field.count(4);
        field.check();
        run(&mut field, 1.0);
        assert!(!field.settled(), "it keeps turning while it waits");
        field.refuse();
        assert_eq!(field.held().count(), 0);
        run(&mut field, 4.0);
        assert!(field.settled() && field.stars.is_empty());
        field.blink();
        run(&mut field, 1.0);
        assert!(field.settled() && field.caret.value == 0.0);
        field.blink();
        run(&mut field, 1.0);
        assert_eq!(field.caret.value, 1.0);
        field.open(false);
        field.blink();
        assert_eq!(field.caret.target(), 0.0);
    }
}
