use super::{between, clear, ink, paced, staged, write};
use crate::{
    config::lock_motion::{DIGITS_ROLL, DIGITS_ROOM},
    digits,
    image::{Image, Picture},
    sheet::{Frame, Sheet},
    spring::Spring,
    text::{Align, Text, Weight},
};

const TRAVEL: f32 = 1.16;
const EDGES: usize = 5;
const EDGE: f32 = 0.014;
pub(super) const RISE: f32 = 120.0;
const HALVES: [&str; 2] = ["AM", "PM"];
const HALF_SIZE: f32 = 62.0;
const HALF_GAP: f32 = 18.0;
const HALF_SHOWN: f32 = 0.88;

struct Slot {
    now: Option<u8>,
    before: Option<u8>,
    roll: Spring,
    room: Spring,
}

pub(super) struct Dial {
    height: f32,
    glyphs: [Option<Picture>; 10],
    colon: Option<Picture>,
    halves: [Option<Picture>; 2],
    named: [Spring; 2],
    halved: Spring,
    slots: [Slot; 4],
    told: bool,
}

pub(super) struct Pose {
    pub center: f32,
    pub top: f32,
    pub gap: f32,
    pub unit: f32,
}

impl Dial {
    pub fn new(height: f32) -> Self {
        Self {
            height,
            glyphs: Default::default(),
            colon: digits::colon(height).map(Picture::new),
            halves: [None, None],
            named: [paced(DIGITS_ROOM), paced(DIGITS_ROOM)],
            halved: paced(DIGITS_ROOM),
            slots: std::array::from_fn(|index| Slot {
                now: None,
                before: None,
                roll: staged(DIGITS_ROLL, index),
                room: paced(DIGITS_ROOM),
            }),
            told: false,
        }
    }

    pub fn tell(&mut self, time: &str, half: &str, text: &mut Text) {
        let mut digits = time.chars().rev().filter_map(|letter| letter.to_digit(10));
        for slot in self.slots.iter_mut().rev() {
            let digit = digits.next().map(|digit| digit as u8);
            if let Some(digit) = digit {
                let glyph = &mut self.glyphs[usize::from(digit)];
                if glyph.is_none() {
                    *glyph = digits::digit(digit, self.height).map(Picture::new);
                }
            }
            let room = digit.map_or(0.0, digits::room);
            if !self.told {
                slot.now = digit;
                slot.roll.jump(1.0);
                slot.room.jump(room);
            } else if slot.now != digit {
                slot.before = std::mem::replace(&mut slot.now, digit);
                slot.roll.jump(0.0);
                slot.roll.set_target(1.0);
                slot.room.set_target(room);
            }
        }
        if !half.is_empty() && self.halves[0].is_none() {
            let look = ink(HALF_SIZE * self.scale(), Weight::SEMIBOLD, Align::Center);
            self.halves =
                HALVES.map(|name| write(text, name, look).map(|name| trimmed(&name.image)));
        }
        let halved = f32::from(!half.is_empty());
        let named = HALVES.map(|name| f32::from(name == half));
        let goals = self.named.iter_mut().zip(named);
        for (spring, goal) in goals.chain([(&mut self.halved, halved)]) {
            if self.told {
                spring.set_target(goal);
            } else {
                spring.jump(goal);
            }
        }
        self.told = true;
    }

    fn scale(&self) -> f32 {
        self.height / digits::TALL
    }

    fn half_room(&self) -> f32 {
        let widths = self.halves.iter().flatten();
        let widest = widths.map(|name| name.image.width).max().unwrap_or(0);
        HALF_GAP + widest as f32 / self.scale()
    }

    pub fn width(&self) -> f32 {
        let rooms: f32 = self.slots.iter().map(|slot| slot.room.value).sum();
        let half = self.half_room() * clear(self.halved.value);
        (rooms + digits::COLON + digits::LEFT * 2.0 + half) * self.scale()
    }

    pub fn step(&mut self, elapsed: f32) {
        self.halved.step(elapsed);
        for spring in &mut self.named {
            spring.step(elapsed);
        }
        for slot in &mut self.slots {
            slot.roll.step(elapsed);
            slot.room.step_pixels(elapsed);
        }
    }

    pub fn settled(&self) -> bool {
        self.halved.settled()
            && self.named.iter().all(Spring::settled)
            && self
                .slots
                .iter()
                .all(|slot| slot.roll.settled() && slot.room.settled())
    }

    pub fn draw(&self, sheet: &mut Sheet, pose: &Pose, arrived: &[Spring; 4], away: &[Spring; 4]) {
        let scale = self.scale();
        let halved = clear(self.halved.value);
        let rooms: f32 = self.slots.iter().map(|slot| slot.room.value).sum();
        let whole = rooms + digits::COLON + self.half_room() * halved;
        let mut x = 26.0 - whole / 2.0;
        let place = |x: f32, away: f32, arrived: f32| -> (Frame, f32) {
            let shrunk = between(1.0, 0.5, away);
            let frame = [
                pose.center + (x - digits::LEFT) * scale * shrunk,
                pose.top + pose.gap * shrunk + (1.0 - arrived) * RISE * pose.unit,
                digits::WIDE * scale * shrunk,
                self.height * shrunk,
            ];
            (frame, clear(arrived * 1.3 - 0.15))
        };
        for (index, slot) in self.slots.iter().enumerate() {
            let (frame, shown) = place(x, away[index].value, arrived[index].value);
            let glyph = |digit: Option<u8>| self.glyphs[usize::from(digit?)].as_ref();
            let roll = slot.roll.value;
            if slot.roll.settled() {
                if let Some(picture) = glyph(slot.now) {
                    sheet.picture(picture, frame, 0.0, shown);
                }
            } else {
                let far = frame[3] * TRAVEL;
                roll_in(sheet, frame, |sheet, share| {
                    let [left, top, width, height] = frame;
                    if let Some(picture) = glyph(slot.before) {
                        let shown = shown * share * clear(1.0 - roll * 1.2);
                        sheet.picture(picture, [left, top - far * roll, width, height], 0.0, shown);
                    }
                    if let Some(picture) = glyph(slot.now) {
                        let shown = shown * share * clear(roll * 1.5 - 0.3);
                        let top = top + far * (1.0 - roll);
                        sheet.picture(picture, [left, top, width, height], 0.0, shown);
                    }
                });
            }
            x += slot.room.value;
            if index == 1 {
                let middle = |springs: &[Spring; 4]| (springs[1].value + springs[2].value) / 2.0;
                if let Some(picture) = &self.colon {
                    let (frame, shown) = place(x, middle(away), middle(arrived));
                    sheet.picture(picture, frame, 0.0, shown);
                }
                x += digits::COLON;
            }
        }
        let slide = 20.0 * (1.0 - halved);
        let ([left, top, _, tall], shown) = place(x - slide, away[3].value, arrived[3].value);
        let shrunk = tall / self.height;
        let left = left + digits::LEFT * scale * shrunk;
        let foot = top + digits::FOOT * scale * shrunk;
        for (picture, named) in self.halves.iter().zip(&self.named) {
            let shown = shown * clear(named.value) * HALF_SHOWN;
            if let Some(picture) = picture.as_ref().filter(|_| shown > 0.0) {
                let wide = picture.image.width as f32 * shrunk;
                let tall = picture.image.height as f32 * shrunk;
                sheet.picture(picture, [left, foot - tall, wide, tall], 0.0, shown);
            }
        }
    }
}

fn trimmed(image: &Image) -> Picture {
    let lines = || image.pixels.chunks_exact(image.width.max(1));
    let inked = |pixel: &[u8; 4]| pixel[3] > 0;
    let rows = || lines().map(|line| line.iter().any(inked));
    let top = rows().position(|inked| inked).unwrap_or(0);
    let bottom = rows().rposition(|inked| inked).map_or(top, |row| row + 1);
    let left = lines().filter_map(|line| line.iter().position(inked)).min();
    let right = lines()
        .filter_map(|line| line.iter().rposition(inked))
        .max();
    let (left, right) = (left.unwrap_or(0), right.map_or(0, |column| column + 1));
    let kept = lines().take(bottom).skip(top);
    Picture::new(Image {
        pixels: kept.flat_map(|line| &line[left..right]).copied().collect(),
        width: right - left,
        height: bottom - top,
    })
}

fn roll_in(sheet: &mut Sheet, [x, y, width, height]: Frame, draw: impl Fn(&mut Sheet, f32)) {
    let edge = (height * EDGE).max(1.0).round();
    let (top, bottom) = (y.round(), (y + height).round());
    for step in 0..EDGES {
        let share = (step as f32 + 0.5) / EDGES as f32;
        let away = step as f32 * edge;
        for start in [top + away, bottom - away - edge] {
            sheet.within([x, start, width, edge], |sheet| draw(sheet, share));
        }
    }
    let inset = EDGES as f32 * edge;
    let middle = [x, top + inset, width, bottom - top - inset * 2.0];
    sheet.within(middle, |sheet| draw(sheet, 1.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rest(dial: &mut Dial) {
        for _ in 0..600 {
            dial.step(1.0 / 60.0);
        }
        assert!(dial.settled());
    }

    #[test]
    fn only_the_digits_that_change_roll() {
        let mut text = Text::new().unwrap();
        let mut dial = Dial::new(64.0);
        dial.tell("09:59", "", &mut text);
        assert!(dial.settled());
        dial.tell("10:00", "", &mut text);
        assert!(dial.slots.iter().all(|slot| !slot.roll.settled()));
        rest(&mut dial);
        dial.tell("10:01", "", &mut text);
        let rolling = dial.slots.each_ref().map(|slot| !slot.roll.settled());
        assert_eq!(rolling, [false, false, false, true]);
        rest(&mut dial);
        dial.tell("9:41", "PM", &mut text);
        rest(&mut dial);
        assert_eq!(dial.slots[0].now, None);
        assert_eq!((dial.slots[0].room.value, dial.halved.value), (0.0, 1.0));
        let half = |dial: &Dial| dial.named.each_ref().map(|name| name.value);
        assert_eq!(half(&dial), [0.0, 1.0]);
        let room = dial.half_room();
        dial.tell("9:41", "AM", &mut text);
        assert!(!dial.settled());
        rest(&mut dial);
        assert_eq!((half(&dial), dial.half_room()), ([1.0, 0.0], room));
        for name in dial.halves.iter().flatten() {
            let image = &name.image;
            let edge = |row: &[[u8; 4]]| row.iter().any(|pixel| pixel[3] > 0);
            assert!(image.width > image.height && image.height > 5);
            assert!(edge(image.line(0)) && edge(image.line(image.height - 1)));
        }
    }
}
