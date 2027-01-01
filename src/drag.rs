use crate::{app::Point, clip::Piece, sheet::Sheet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Copy,
    Move,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wish {
    pub way: Way,
    pub firm: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Visit {
    pub at: Point,
    pub own: bool,
    pub moves: bool,
}

pub trait Token {
    fn head_to(&mut self, way: Option<Way>);
    fn step(&mut self, elapsed: f32);
    fn settled(&self) -> bool;
    fn draw(&self, sheet: &mut Sheet);
}

pub struct Grab {
    pub pieces: Vec<Piece>,
    pub size: (u32, u32),
    pub offset: (i32, i32),
    pub token: Box<dyn Token>,
}

impl Wish {
    pub fn open(way: Way) -> Self {
        Self { way, firm: false }
    }

    pub fn firm(way: Way) -> Self {
        Self { way, firm: true }
    }
}

pub fn settle(wished: Way, told: Option<Wish>, answer: Way) -> Way {
    match told {
        Some(told) if told.way != answer => answer,
        _ => wished,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_held_keys_win_and_late_knowledge_counts() {
        let told = Some(Wish::open(Way::Move));
        assert_eq!(settle(Way::Move, told, Way::Copy), Way::Copy);
        assert_eq!(settle(Way::Copy, told, Way::Move), Way::Copy);
        assert_eq!(settle(Way::Move, told, Way::Move), Way::Move);
        let told = Some(Wish::open(Way::Copy));
        assert_eq!(settle(Way::Copy, told, Way::Move), Way::Move);
    }
}
