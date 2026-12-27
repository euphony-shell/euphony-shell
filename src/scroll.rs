use crate::{app::Turn, spring::Spring};

const WHEEL_PIXELS: f32 = 84.0;
const THROW: f32 = 14.0;
const PAUSE: u32 = 60;
const MARGIN: f32 = 24.0;

#[derive(Default)]
pub struct Scroll {
    at: Spring,
    goal: f32,
    limit: f32,
    loose: f32,
    room: f32,
    speed: f32,
    last: u32,
}

impl Scroll {
    pub fn offset(&self) -> f32 {
        self.at.value.clamp(0.0, self.limit.max(self.loose))
    }

    pub fn below(&self) -> f32 {
        (self.limit - self.offset()).max(0.0)
    }

    pub fn fit(&mut self, content: f32, room: f32) {
        self.loose = if room == self.room {
            self.offset()
        } else {
            0.0
        };
        self.room = room;
        self.limit = (content - room).max(0.0);
        if self.goal > self.limit {
            self.head_to(self.limit);
        }
    }

    pub fn keep(&mut self, content: f32, room: f32, moved: f32) {
        self.room = room;
        self.limit = (content - room).max(0.0);
        let goal = (self.goal + moved).clamp(0.0, self.limit);
        self.at.shift(moved);
        self.goal = goal;
        self.at.set_target(goal);
        self.at.value = self.at.value.clamp(0.0, self.limit);
    }

    pub fn at_end(&self) -> bool {
        self.goal >= self.limit
    }

    pub fn head_to(&mut self, goal: f32) {
        self.goal = goal.clamp(0.0, self.limit);
        self.at.set_target(self.goal);
    }

    pub fn goal(&self) -> f32 {
        self.goal
    }

    pub fn leap(&mut self, goal: f32) {
        self.goal = goal.clamp(0.0, self.limit);
        self.at.jump(self.goal);
    }

    pub fn turn(&mut self, turn: Turn) {
        match turn {
            Turn::Wheel(steps) => self.head_to(self.goal + steps * WHEEL_PIXELS),
            Turn::Drag { by, time } => {
                self.speed = self.speed_at(time) * 0.6 + by * 0.4;
                self.last = time;
                self.goal = (self.offset() + by).clamp(0.0, self.limit);
                self.at.jump(self.goal);
            }
            Turn::Release { time } => {
                let speed = self.speed_at(time);
                self.head_to(self.goal + speed * THROW);
                self.speed = 0.0;
            }
        }
    }

    pub fn reveal(&mut self, top: f32, bottom: f32) {
        if top - MARGIN < self.goal {
            self.head_to(top - MARGIN);
        } else if bottom + MARGIN > self.goal + self.room {
            self.head_to((bottom + MARGIN - self.room).min(top - MARGIN));
        }
    }

    pub fn follow(&mut self, bottom: f32, grown: f32) {
        let hidden = bottom + MARGIN - self.offset() - self.room;
        let by = hidden.min(grown).min(self.limit - self.goal);
        if by > 0.0 {
            self.at.nudge(by);
            self.head_to(self.goal + by);
        }
    }

    pub fn bar(&self) -> Option<(f32, f32)> {
        let whole = self.limit + self.room;
        (self.limit > 0.0).then(|| (self.offset() / whole, self.room / whole))
    }

    pub fn step(&mut self, elapsed: f32) {
        self.at.step_pixels(elapsed);
    }

    pub fn settled(&self) -> bool {
        self.at.settled()
    }

    fn speed_at(&self, time: u32) -> f32 {
        if time.wrapping_sub(self.last) < PAUSE {
            self.speed
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rest(scroll: &mut Scroll) -> f32 {
        for _ in 0..200 {
            scroll.step(1.0 / 144.0);
        }
        assert!(scroll.settled());
        scroll.offset()
    }

    #[test]
    fn it_never_leaves_the_page() {
        let mut scroll = Scroll::default();
        scroll.fit(900.0, 500.0);
        scroll.turn(Turn::Wheel(1.0));
        assert_eq!(scroll.offset(), 0.0);
        assert_eq!(rest(&mut scroll), WHEEL_PIXELS);
        assert_eq!(scroll.below(), 400.0 - WHEEL_PIXELS);
        scroll.turn(Turn::Wheel(50.0));
        assert_eq!(rest(&mut scroll), 400.0);
        assert_eq!(scroll.below(), 0.0);
        scroll.turn(Turn::Drag {
            by: -900.0,
            time: 5,
        });
        assert_eq!(scroll.offset(), 0.0);
        scroll.turn(Turn::Wheel(3.0));
        scroll.fit(600.0, 500.0);
        assert_eq!(rest(&mut scroll), 100.0);
        scroll.fit(300.0, 500.0);
        assert_eq!((rest(&mut scroll), scroll.bar()), (0.0, None));
    }

    #[test]
    fn fingers_move_it_exactly_and_can_throw_it() {
        let mut scroll = Scroll::default();
        scroll.fit(5000.0, 500.0);
        for time in 1..=10 {
            scroll.turn(Turn::Drag {
                by: 10.0,
                time: time * 8,
            });
        }
        assert_eq!(scroll.offset(), 100.0);
        scroll.turn(Turn::Release { time: 88 });
        assert!(rest(&mut scroll) > 200.0);
        let before = scroll.offset();
        scroll.turn(Turn::Drag {
            by: 10.0,
            time: 500,
        });
        scroll.turn(Turn::Release { time: 900 });
        assert_eq!(rest(&mut scroll), before + 10.0);
    }

    #[test]
    fn a_growing_page_keeps_the_pressed_button_in_place() {
        let mut scroll = Scroll::default();
        scroll.fit(900.0, 500.0);
        scroll.follow(470.0, 5.0);
        assert_eq!(scroll.offset(), 0.0);
        scroll.reveal(490.0, 520.0);
        let before = 520.0 - rest(&mut scroll);
        for grown in 1..=150 {
            scroll.fit(900.0 + grown as f32, 500.0);
            scroll.follow(520.0 + grown as f32, 1.0);
            assert_eq!(520.0 + grown as f32 - scroll.offset(), before);
            assert!(scroll.settled());
        }
        scroll.reveal(0.0, 10.0);
        let top = rest(&mut scroll);
        scroll.follow(300.0, 5.0);
        assert_eq!(scroll.offset(), top);
        scroll.follow(900.0, 5.0);
        assert_eq!(scroll.offset(), top + 5.0);
    }

    #[test]
    fn a_page_that_loses_its_top_keeps_what_is_seen() {
        let mut scroll = Scroll::default();
        scroll.fit(1000.0, 400.0);
        scroll.leap(300.0);
        scroll.keep(1000.0, 400.0, -20.0);
        assert_eq!((scroll.offset(), scroll.settled()), (280.0, true));
        scroll.leap(600.0);
        assert!(scroll.at_end());
        scroll.keep(1300.0, 400.0, 300.0);
        assert_eq!((scroll.offset(), scroll.settled()), (900.0, true));
        scroll.keep(400.0, 400.0, -900.0);
        assert_eq!((scroll.offset(), scroll.settled()), (0.0, true));
    }

    #[test]
    fn a_focused_row_comes_into_view() {
        let mut scroll = Scroll::default();
        scroll.fit(1000.0, 400.0);
        scroll.reveal(600.0, 650.0);
        assert_eq!(rest(&mut scroll), 650.0 + MARGIN - 400.0);
        scroll.reveal(500.0, 550.0);
        assert_eq!(rest(&mut scroll), 650.0 + MARGIN - 400.0);
        scroll.reveal(0.0, 50.0);
        assert_eq!(rest(&mut scroll), 0.0);
        scroll.reveal(300.0, 900.0);
        assert_eq!(rest(&mut scroll), 300.0 - MARGIN);
    }
}
