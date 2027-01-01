use std::sync::Arc;

use smithay_client_toolkit::seat::keyboard::Keysym;

use crate::{
    clip::{Errand, Load, Piece},
    drag::{Grab, Visit, Way, Wish},
    places::Area,
    remote::News,
    sheet::Sheet,
    text::Text,
};

pub type Waker = Arc<dyn Fn() + Send + Sync>;
pub type Point = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Next,
    Previous,
    Up,
    Down,
    Left,
    Right,
    Press,
    Close,
    Letter(char),
    Erase,
    Space,
    First,
    Last,
    PageUp,
    PageDown,
    Back,
    Forward,
    Above,
    Delete,
    Rename,
    Menu,
    Control(char),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub control: bool,
    pub shift: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
    pub logo: bool,
    pub caps: bool,
    pub num: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Down,
    Again,
    Up,
}

#[derive(Debug, Clone, Copy)]
pub struct Stroke<'a> {
    pub sign: Keysym,
    pub code: u32,
    pub words: &'a str,
    pub mods: Mods,
    pub phase: Phase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Hand {
    #[default]
    Arrow,
    Text,
    Link,
    Move,
    Across,
    Down,
    Rising,
    Falling,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Turn {
    Wheel(f32),
    Drag { by: f32, time: u32 },
    Release { time: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    pub name: String,
    pub area: Area,
}

pub trait App {
    fn arrange(&mut self, text: &mut Text);
    fn draw(&self, sheet: &mut Sheet);
    fn step(&mut self, elapsed: f32);
    fn settled(&self) -> bool;
    fn closed(&self) -> bool;

    fn resize(&mut self, size: (f32, f32));
    fn activate(&mut self, active: bool);
    fn point(&mut self, at: Option<Point>);
    fn press(&mut self, at: Point);
    fn release(&mut self);
    fn scroll(&mut self, turn: Turn);
    fn key(&mut self, key: Key);

    fn hold(&mut self, _: Held) {}
    fn stroke(&mut self, _: &Stroke) -> bool {
        false
    }
    fn button(&mut self, _: Button, _: bool, _: Point, _: Mods) -> bool {
        false
    }
    fn title(&mut self) -> Option<String> {
        None
    }
    fn hand(&self) -> Hand {
        Hand::Arrow
    }
    fn may_close(&mut self) -> bool {
        true
    }
    fn keeps_drafts(&self) -> bool {
        false
    }
    fn set_aside(&mut self) {}
    fn press_twice(&mut self, _: Point) {}
    fn press_other(&mut self, _: Point) {}
    fn errand(&mut self) -> Option<Errand> {
        None
    }
    fn paste(&mut self, _: Option<Piece>) {}
    fn grab(&mut self) -> Option<Grab> {
        None
    }
    fn welcomes(&self) -> bool {
        false
    }
    fn visited(&mut self, _: Option<Visit>) {}
    fn unpacked(&mut self, _: Option<Load>) {}
    fn wish(&self) -> Option<Wish> {
        None
    }
    fn receive(&mut self, _: Way) {}
    fn key_released(&mut self) {}
    fn screens_changed(&mut self, _: &[Screen]) {}
    fn settings_changed(&mut self) {}
    fn theme_changed(&mut self) {}
    fn style_changed(&mut self) {}
    fn told(&mut self, _: &News) {}
    fn woken(&mut self) {}
}
