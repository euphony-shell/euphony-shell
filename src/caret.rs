use crate::{
    canvas::Canvas,
    config::{CARET_BLINKS, CARET_FADE, CARET_WIDTH},
    spring::{Ramp, fade},
    theme::theme,
};

pub struct Caret {
    glow: Ramp,
    ready: bool,
    lit: bool,
    turns: u32,
}

impl Default for Caret {
    fn default() -> Self {
        let mut glow = Ramp::new(CARET_FADE);
        glow.head_to(0.0, CARET_FADE);
        Self {
            glow,
            ready: false,
            lit: false,
            turns: 0,
        }
    }
}

impl Caret {
    pub fn follow(&mut self, ready: bool) {
        if self.ready != ready {
            self.ready = ready;
            self.wake();
        }
    }

    pub fn wake(&mut self) {
        self.turns = 0;
        self.light(self.ready);
    }

    pub fn turn(&mut self) {
        if self.blinks() {
            self.turns += 1;
            self.light(!self.lit);
        }
    }

    pub fn blinks(&self) -> bool {
        self.ready && self.turns < CARET_BLINKS * 2
    }

    pub fn step(&mut self, elapsed: f32) {
        self.glow.step(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.glow.settled()
    }

    pub fn glow(&self) -> f32 {
        fade(self.glow.value)
    }

    fn light(&mut self, lit: bool) {
        self.lit = lit;
        self.glow.head_to(f32::from(lit), CARET_FADE);
    }
}

pub fn draw(canvas: &mut Canvas, (x, middle): (f32, f32), size: f32, opacity: f32) {
    if opacity > 0.0 {
        let height = (size * 1.25).round();
        let frame = [
            x.round(),
            (middle - height / 2.0).round(),
            CARET_WIDTH,
            height,
        ];
        canvas.panel(frame, CARET_WIDTH / 2.0, theme().accent, opacity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rest(caret: &mut Caret) -> f32 {
        for _ in 0..100 {
            caret.step(1.0 / 144.0);
        }
        assert!(caret.settled());
        caret.glow()
    }

    #[test]
    fn it_only_shows_where_typing_works() {
        let mut caret = Caret::default();
        assert!(caret.settled());
        caret.turn();
        assert_eq!(rest(&mut caret), 0.0);
        caret.follow(true);
        assert_eq!(rest(&mut caret), 1.0);
        caret.follow(false);
        assert_eq!(rest(&mut caret), 0.0);
    }

    #[test]
    fn it_blinks_then_stays_lit_until_the_next_key() {
        let mut caret = Caret::default();
        caret.follow(true);
        caret.turn();
        assert_eq!(rest(&mut caret), 0.0);
        caret.wake();
        assert_eq!(rest(&mut caret), 1.0);
        while caret.blinks() {
            caret.turn();
        }
        assert_eq!(rest(&mut caret), 1.0);
        caret.wake();
        assert!(caret.blinks());
    }
}
