use cosmic_text::Weight;

use crate::{
    config::Rgba,
    sheet::{Frame, Sheet},
    text::Align,
    theme::{Theme, shade},
    widgets::{circle, style},
};

pub const SHAPE: f32 = 0.6;

const WIDTH: f32 = 184.0;
const HEIGHT: f32 = WIDTH * SHAPE;
const WINDOW: Frame = [26.0, 32.0, 132.0, 62.0];
const TITLE: f32 = 13.0;
const STARS: [(f32, f32, f32); 11] = [
    (0.06, 0.18, 0.5),
    (0.11, 0.62, 0.3),
    (0.05, 0.88, 0.45),
    (0.21, 0.09, 0.35),
    (0.30, 0.93, 0.3),
    (0.55, 0.95, 0.5),
    (0.72, 0.08, 0.45),
    (0.84, 0.17, 0.3),
    (0.95, 0.40, 0.5),
    (0.91, 0.71, 0.35),
    (0.80, 0.94, 0.4),
];

pub struct Desktop<'a> {
    frame: Frame,
    radius: f32,
    look: &'a Theme,
    scale: f32,
    open: bool,
}

impl<'a> Desktop<'a> {
    pub fn small(frame: Frame, radius: f32, look: &'a Theme) -> Self {
        Self {
            frame,
            radius,
            look,
            scale: frame[2] / WIDTH,
            open: false,
        }
    }

    pub fn open(frame: Frame, look: &'a Theme) -> Self {
        Self {
            frame,
            radius: 10.0,
            look,
            scale: frame[3] / HEIGHT,
            open: true,
        }
    }

    fn at(&self, [x, y, width, height]: Frame) -> Frame {
        let left = self.frame[0] + (self.frame[2] - WIDTH * self.scale) / 2.0;
        [
            left + x * self.scale,
            self.frame[1] + y * self.scale,
            width * self.scale,
            height * self.scale,
        ]
    }

    fn bar(&self, sheet: &mut Sheet, frame: Frame, color: Rgba, opacity: f32) {
        let frame = self.at(frame);
        sheet.panel(frame, frame[3] / 2.0, color, opacity);
    }

    pub fn draw(&self, sheet: &mut Sheet) {
        let look = self.look;
        let [left, top, width, height] = self.frame;
        sheet.panel(self.frame, self.radius, look.backdrop, 1.0);
        for (x, y, light) in STARS {
            let size = (1.1 * self.scale).max(1.0);
            let star = [left + width * x, top + height * y, size, size];
            sheet.panel(star, size / 2.0, look.text, light);
        }
        self.draw_window(sheet);
        sheet.within(self.frame, |sheet| {
            if self.open {
                self.draw_panel(sheet);
            } else {
                self.draw_notch(sheet);
            }
        });
    }

    fn draw_window(&self, sheet: &mut Sheet) {
        let look = self.look;
        let [x, y, width, tall] = WINDOW;
        let frame = self.at(WINDOW);
        let radius = look.corners * self.scale * 0.5;
        let edge = [
            frame[0] - 1.0,
            frame[1] - 1.0,
            frame[2] + 2.0,
            frame[3] + 2.0,
        ];
        let line = shade(look.backdrop, look.text, 0.2);
        sheet.panel(edge, radius + 1.0, line, 1.0);
        sheet.panel(frame, radius, look.title_active, 1.0);
        let side = self.at([x + 3.0, y + TITLE, 28.0, tall - TITLE - 3.0]);
        sheet.panel(side, radius * 0.6, look.plate, 1.0);
        for row in 0..3_u8 {
            let line = [x + 8.0, y + TITLE + 7.0 + 7.0 * f32::from(row), 16.0, 2.4];
            self.bar(sheet, line, look.muted, 0.6);
        }
        let middle = y + TITLE / 2.0;
        self.bar(sheet, [x + 8.0, middle - 1.5, 24.0, 3.0], look.text, 0.9);
        for (index, color) in look.buttons(1.0).into_iter().enumerate() {
            let place = x + width - 24.0 + 8.0 * index as f32;
            let [cx, cy, radius, _] = self.at([place, middle, 2.5, 0.0]);
            sheet.path(circle((cx, cy), radius), None, color, 1.0);
        }
        for (row, across) in [(0.0, 60.0), (8.0, 80.0), (16.0, 44.0)] {
            let line = [x + 38.0, y + TITLE + 9.0 + row, across, 2.6];
            let color = if row == 0.0 { look.text } else { look.muted };
            self.bar(sheet, line, color, 0.85);
        }
        self.bar(sheet, [x + 38.0, y + 48.0, 30.0, 8.0], look.accent, 1.0);
    }

    fn draw_notch(&self, sheet: &mut Sheet) {
        let middle = WIDTH / 2.0;
        let notch = self.at([middle - 25.0, -9.0, 50.0, 19.0]);
        sheet.panel(notch, 7.0 * self.scale, self.look.panel, 1.0);
        let clock = [middle - 7.0, 3.6, 14.0, 2.8];
        self.bar(sheet, clock, self.look.text, 0.95);
    }

    fn draw_panel(&self, sheet: &mut Sheet) {
        let look = self.look;
        let middle = WIDTH / 2.0;
        let panel = self.at([middle - 46.0, -12.0, 92.0, 66.0]);
        sheet.panel(panel, 10.0 * self.scale, look.panel, 1.0);
        let mut words = |words: &str, y: f32, size: f32, color: Rgba| {
            let look = style(size * self.scale, Weight::SEMIBOLD, color, Align::Center);
            let [x, y, ..] = self.at([middle, y, 0.0, 0.0]);
            sheet.text(words, (x, y), look, 1.0);
        };
        words("Friday", 9.0, 6.0, look.accent);
        words("20:45", 23.0, 19.0, look.text);
        words("25 December", 37.0, 6.0, look.muted);
        for (index, on) in [true, false].into_iter().enumerate() {
            let knob = [middle - 38.0 + 39.0 * index as f32, 43.5, 37.0, 6.0];
            let (color, opacity) = if on {
                (look.accent, 1.0)
            } else {
                (look.text, 0.1)
            };
            self.bar(sheet, knob, color, opacity);
        }
    }
}
