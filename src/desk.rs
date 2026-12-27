use crate::{
    app::{App, Key, Point},
    canvas::Area,
    sheet::{Lines, Mark, Sheet, Target, difference},
    text::Text,
};

const FRAME: f32 = 1.0 / 144.0;

pub struct Desk<A> {
    pub app: A,
    text: Text,
    lines: Lines,
    size: (u32, u32),
    marks: Vec<Mark>,
}

impl<A: App> Desk<A> {
    pub fn new(app: A) -> Self {
        let mut desk = Self {
            app,
            text: Text::new().unwrap(),
            lines: Lines::default(),
            size: (0, 0),
            marks: Vec::new(),
        };
        desk.resize((860, 560));
        desk
    }

    pub fn resize(&mut self, size: (u32, u32)) {
        self.size = size;
        self.app.resize((size.0 as f32, size.1 as f32));
        self.rest();
    }

    pub fn show(&mut self) -> Area {
        self.app.arrange(&mut self.text);
        let mut marks = Vec::new();
        let target = Target::Marks(&mut marks);
        let mut sheet = Sheet::new(target, &mut self.text, &mut self.lines, self.size);
        self.app.draw(&mut sheet);
        marks.sort_unstable();
        let changed = difference(&self.marks, &marks);
        self.marks = marks;
        changed
    }

    pub fn frame(&mut self) {
        self.app.step(FRAME);
        self.show();
    }

    pub fn rest(&mut self) {
        self.show();
        for _ in 0..400 {
            if self.app.settled() {
                self.show();
                return;
            }
            self.frame();
        }
        panic!("it never comes to rest");
    }

    pub fn click(&mut self, at: Point) {
        self.app.point(Some(at));
        self.app.press(at);
        self.app.release();
        self.rest();
    }

    pub fn keys(&mut self, keys: &[Key]) {
        for key in keys {
            self.app.key(*key);
            self.rest();
        }
    }
}
