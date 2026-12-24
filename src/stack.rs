use std::f32::consts::PI;

use crate::{
    canvas::Canvas,
    config::{
        CARD_HOLD, CARD_PACE, CARD_SHRINK, CARD_STEP, CARD_TUG, CARDS_VISIBLE, MAX_FRAME_STEP,
        PREVIEW_PADDING, PREVIEW_RADIUS,
    },
    image::Image,
    spring::{Spring, fade},
    theme::theme,
};

const DOT_SPACING: f32 = 11.0;
const DOT_RADIUS: f32 = 2.5;
const DOT_OFFSET: f32 = 9.0;
const MAX_PENDING_TURNS: f32 = 2.0;

struct Card {
    window: String,
    image: Option<Image>,
    arrival: Spring,
}

struct Pose {
    layer: f32,
    depth: f32,
    aside: f32,
}

pub struct Stack {
    pub app: String,
    cards: Vec<Card>,
    growth: Spring,
    turn: Spring,
    target: i32,
    hold: f32,
    wheel: f32,
    extent: [Spring; 2],
}

impl Stack {
    pub fn new(app: String) -> Self {
        Self {
            app,
            cards: Vec::new(),
            growth: Spring::default(),
            turn: Spring::default(),
            target: 0,
            hold: 0.0,
            wheel: 0.0,
            extent: Default::default(),
        }
    }

    pub fn sync(&mut self, windows: &[&str]) {
        let known = |card: &Card| windows.contains(&card.window.as_str());
        if self.cards.len() == windows.len() && self.cards.iter().all(known) {
            return;
        }
        self.bring_front_first();
        self.cards.retain(known);
        for window in windows {
            if self.cards.iter().any(|card| card.window == *window) {
                continue;
            }
            let card = Card {
                window: window.to_string(),
                image: None,
                arrival: Spring::default(),
            };
            if self.growth.value == 0.0 {
                self.cards.insert(0, card);
            } else {
                self.cards.push(card);
            }
        }
        self.measure();
    }

    pub fn owns(&self, window: &str) -> bool {
        self.cards.iter().any(|card| card.window == window)
    }

    pub fn missing(&self) -> Option<&str> {
        let count = self.cards.len();
        (0..count)
            .map(|offset| &self.cards[(self.front_index() + offset) % count])
            .find(|card| card.image.is_none())
            .map(|card| card.window.as_str())
    }

    pub fn fill(&mut self, window: &str, image: Image) {
        let visible = self.growth.value > 0.0;
        if let Some(card) = self.cards.iter_mut().find(|card| card.window == window) {
            card.image = Some(image);
            if visible {
                card.arrival.set_target(1.0);
            } else {
                card.arrival.jump(1.0);
            }
            self.measure();
        }
    }

    pub fn discard(&mut self, window: &str) {
        self.bring_front_first();
        self.cards.retain(|card| card.window != window);
        self.measure();
    }

    pub fn scroll(&mut self, steps: f32) -> bool {
        if self.cards.len() < 2 || self.missing().is_some() {
            return false;
        }
        self.wheel += steps;
        let whole = self.wheel.trunc();
        self.wheel -= whole;
        let next = self.target + whole as i32;
        if whole == 0.0 || (next as f32 - self.turn.value).abs() > MAX_PENDING_TURNS {
            return false;
        }
        self.target = next;
        if self.settled_turn() {
            self.hold = CARD_HOLD;
            self.turn
                .set_target(self.turn.value + CARD_TUG * whole.signum());
        } else if self.hold == 0.0 {
            self.turn.set_target(next as f32);
        }
        true
    }

    pub fn front(&self) -> Option<&str> {
        let card = self.cards.get(self.front_index())?;
        Some(&card.window)
    }

    pub fn open(&self) -> bool {
        self.growth.value > 0.5
    }

    pub fn visible(&self) -> bool {
        self.growth.value > 0.0
    }

    pub fn step(&mut self, elapsed: f32, shown: bool) {
        if !shown {
            self.wheel = 0.0;
        }
        self.growth
            .set_target(f32::from(shown && self.front_ready()));
        self.growth.step(elapsed);
        if self.hold > 0.0 {
            self.hold = (self.hold - elapsed.min(MAX_FRAME_STEP)).max(0.0);
            if self.hold == 0.0 {
                self.turn.set_target(self.target as f32);
            }
        }
        self.turn.step(elapsed * CARD_PACE);
        for spring in &mut self.extent {
            spring.step(elapsed);
        }
        for card in &mut self.cards {
            card.arrival.step(elapsed);
        }
    }

    pub fn settled(&self, shown: bool) -> bool {
        self.growth.rests_at(shown && self.front_ready())
            && self.settled_turn()
            && self.extent.iter().all(Spring::settled)
            && self.cards.iter().all(|card| card.arrival.settled())
    }

    fn settled_turn(&self) -> bool {
        self.hold == 0.0 && self.turn.settled()
    }

    pub fn size(&self) -> (f32, f32) {
        let [width, height] = [0, 1].map(|axis: usize| self.extent[axis].value);
        (width, height + self.peek())
    }

    pub fn draw(
        &self,
        canvas: &mut Canvas,
        [left, top, width, height]: [f32; 4],
        ((x, y), radius): ((f32, f32), f32),
        side: f32,
        opacity: f32,
    ) {
        let growth = self.growth.value;
        let mix = |from: f32, to: f32| from + (to - from) * growth;
        let opacity = fade(growth * 2.0) * opacity;
        let padding = mix(0.0, PREVIEW_PADDING);
        let corner = mix(radius, PREVIEW_RADIUS);

        let mut cards = Vec::with_capacity(self.cards.len());
        for (index, card) in self.cards.iter().enumerate() {
            let Some(image) = &card.image else { continue };
            let pose = self.pose(index);
            let arrival = card.arrival.value.clamp(0.0, 1.0);
            let strength = (CARDS_VISIBLE - pose.depth).clamp(0.0, 1.0) * arrival * opacity;
            if strength <= 0.0 {
                continue;
            }
            let depth = pose.depth * arrival;
            let scale = 1.0 - CARD_SHRINK * depth;
            let full_width = image.width as f32 + PREVIEW_PADDING * 2.0;
            let full_height = image.height as f32 + PREVIEW_PADDING * 2.0;
            let inset = ((width - full_width) / 2.0).floor() + full_width * (1.0 - scale) / 2.0;
            let lift = CARD_STEP * depth;
            let frame = [
                mix(x - radius, left + inset + pose.aside * side * width),
                mix(y - radius, top + self.peek() - lift),
                mix(radius * 2.0, full_width * scale),
                mix(radius * 2.0, full_height * scale),
            ];
            cards.push((pose.layer, frame, strength, image));
        }
        cards.sort_by(|a, b| b.0.total_cmp(&a.0));
        let whole = canvas.clip_area();
        for (index, (_, frame, strength, image)) in cards.iter().enumerate() {
            let content = [
                frame[0] + padding,
                frame[1] + padding,
                frame[2] - padding * 2.0,
                frame[3] - padding * 2.0,
            ];
            if let Some((_, next, ..)) = cards.get(index + 1)
                && covers(next, frame)
            {
                let hidden = next[1] + corner + padding + 1.0;
                canvas.clip([whole[0], whole[1], whole[2], whole[3].min(hidden)]);
            }
            canvas.panel(*frame, corner + padding, theme().raised, *strength);
            canvas.image(image, content, corner, *strength);
            canvas.clip(whole);
        }

        let count = self.cards.len();
        if count > 1 {
            let start = left + width / 2.0 - DOT_SPACING * (count - 1) as f32 / 2.0;
            for index in 0..count {
                let ahead = self.ahead(index);
                let distance = ahead.min(count as f32 - ahead).min(1.0);
                let center = (
                    start + DOT_SPACING * index as f32,
                    top + height + DOT_OFFSET,
                );
                let strength = (1.0 - distance * 0.7) * growth.min(1.0) * opacity;
                canvas.circle(center, DOT_RADIUS, theme().text, strength);
            }
        }
    }

    fn pose(&self, index: usize) -> Pose {
        let count = self.cards.len() as f32;
        let ahead = self.ahead(index);
        if count < 2.0 || ahead <= count - 1.0 {
            return Pose {
                layer: ahead,
                depth: ahead,
                aside: 0.0,
            };
        }
        let travel = count - ahead;
        Pose {
            layer: if travel < 0.5 { -1.0 } else { count },
            depth: (count - 1.0).min(CARDS_VISIBLE) * fade(travel),
            aside: (travel * PI).sin().powi(2),
        }
    }

    fn ahead(&self, index: usize) -> f32 {
        (index as f32 - self.turn.value).rem_euclid(self.cards.len() as f32)
    }

    fn peek(&self) -> f32 {
        let behind = self.cards.len().saturating_sub(1) as f32;
        CARD_STEP * behind.min(CARDS_VISIBLE - 1.0)
    }

    fn front_index(&self) -> usize {
        self.target.rem_euclid(self.cards.len().max(1) as i32) as usize
    }

    fn front_ready(&self) -> bool {
        self.cards
            .get(self.front_index())
            .is_some_and(|card| card.image.is_some())
    }

    fn bring_front_first(&mut self) {
        let front = self.front_index();
        if front < self.cards.len() {
            self.cards.rotate_left(front);
        }
        self.turn.jump(0.0);
        self.target = 0;
        self.hold = 0.0;
    }

    fn measure(&mut self) {
        let images = self.cards.iter().filter_map(|card| card.image.as_ref());
        let (width, height) = images.fold((0, 0), |(width, height), image| {
            (image.width.max(width), image.height.max(height))
        });
        let visible = self.growth.value > 0.0;
        for (spring, length) in self.extent.iter_mut().zip([width, height]) {
            let length = length as f32 + PREVIEW_PADDING * 2.0;
            if visible {
                spring.set_target(length);
            } else {
                spring.jump(length);
            }
        }
    }
}

fn covers(front: &[f32; 4], back: &[f32; 4]) -> bool {
    front[0] <= back[0]
        && front[0] + front[2] >= back[0] + back[2]
        && front[1] + front[3] >= back[1] + back[3]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: usize, height: usize) -> Image {
        Image {
            pixels: vec![[255; 4]; width * height],
            width,
            height,
        }
    }

    fn stack(count: usize) -> Stack {
        let windows: Vec<String> = (0..count).rev().map(|index| index.to_string()).collect();
        let windows: Vec<&str> = windows.iter().map(String::as_str).collect();
        let mut stack = Stack::new("app".into());
        stack.sync(&windows);
        while let Some(window) = stack.missing().map(String::from) {
            stack.fill(&window, image(40, 20));
        }
        rest(&mut stack, true);
        stack
    }

    fn rest(stack: &mut Stack, shown: bool) {
        for _ in 0..400 {
            stack.step(1.0 / 144.0, shown);
        }
        assert!(stack.settled(shown));
    }

    #[test]
    fn newest_window_starts_in_front() {
        let mut stack = Stack::new("app".into());
        stack.sync(&["old"]);
        stack.sync(&["old", "new"]);
        assert_eq!(stack.front(), Some("new"));
        assert_eq!(stack.missing(), Some("new"));
    }

    #[test]
    fn scrolling_cycles_both_ways() {
        let mut stack = stack(3);
        assert_eq!(stack.front(), Some("0"));
        assert!(stack.scroll(1.0));
        assert!(!stack.settled(true));
        assert_eq!(stack.front(), Some("1"));
        rest(&mut stack, true);
        assert!(stack.scroll(-1.0) && stack.scroll(-1.0));
        assert_eq!(stack.front(), Some("2"));
        rest(&mut stack, true);
        assert!(!stack.scroll(0.4) && !stack.scroll(0.4) && stack.scroll(0.4));
    }

    #[test]
    fn cards_are_tugged_before_they_are_released() {
        for direction in [1.0, -1.0] {
            let mut stack = stack(3);
            assert!(stack.scroll(direction));
            let mut last = 0.0;
            for frame in 1..=200 {
                stack.step(1.0 / 144.0, true);
                let moved = stack.turn.value * direction;
                assert!(moved >= last - 0.01);
                if frame == 24 {
                    assert!(moved > 0.03 && moved < CARD_TUG);
                }
                last = moved;
            }
            assert!(last > 0.99 && last < 1.01);
        }
    }

    #[test]
    fn single_windows_do_not_turn() {
        assert!(!stack(1).scroll(3.0));
    }

    #[test]
    fn cards_never_jump_while_turning() {
        for count in 2..7 {
            let mut stack = stack(count);
            assert!(stack.scroll(1.0));
            let poses = |stack: &Stack| -> Vec<Pose> {
                (0..count).map(|index| stack.pose(index)).collect()
            };
            let mut before = poses(&stack);
            while !stack.settled(true) {
                stack.step(1.0 / 144.0, true);
                let after = poses(&stack);
                for (a, b) in before.iter().zip(&after) {
                    assert!((a.depth - b.depth).abs() < 0.25 || a.depth.min(b.depth) > 2.98);
                    assert!((a.aside - b.aside).abs() < 0.2);
                    if (a.layer < 0.0) != (b.layer < 0.0) && a.aside.max(b.aside) > 0.1 {
                        assert!(a.aside > 0.9 && b.aside > 0.9);
                    }
                }
                before = after;
            }
        }
    }

    #[test]
    fn closing_a_window_keeps_the_front() {
        let mut stack = stack(3);
        stack.scroll(1.0);
        rest(&mut stack, true);
        stack.sync(&["1", "2"]);
        assert_eq!(stack.front(), Some("1"));
        stack.discard("1");
        assert_eq!(stack.front(), Some("2"));
        stack.sync(&[]);
        assert_eq!(stack.front(), None);
        rest(&mut stack, true);
        assert!(!stack.visible());
    }
}
