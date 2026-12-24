use std::time::Duration;

use smithay::{
    desktop::Window,
    utils::{Logical, Rectangle},
};

use crate::{
    config::{DOOR_SCALE, TITLE_HEIGHT},
    looks::Look,
    motion::Slide,
    state::Euphony,
    titles::Title,
};

type Rect = Rectangle<f64, Logical>;

#[derive(Default)]
pub struct Doors {
    arrivals: Vec<(Window, Slide)>,
    pub ghosts: Vec<Ghost>,
}

pub struct Ghost {
    pub looks: Vec<Look>,
    pub title: Option<Title>,
    pub place: Rectangle<i32, Logical>,
    presence: Slide,
}

pub fn grown(content: Rect, title: f64, presence: f64) -> Rect {
    let share = DOOR_SCALE + (1.0 - DOOR_SCALE) * presence.clamp(0.0, 1.0);
    let above = f64::from(TITLE_HEIGHT) * title;
    let middle = (
        content.loc.x + content.size.w / 2.0,
        content.loc.y + (content.size.h - above) / 2.0,
    );
    Rect::new(
        (
            middle.0 + (content.loc.x - middle.0) * share,
            middle.1 + (content.loc.y - middle.1) * share,
        )
            .into(),
        (content.size.w * share, content.size.h * share).into(),
    )
}

impl Ghost {
    pub fn presence(&self) -> f64 {
        self.presence.value().clamp(0.0, 1.0)
    }
}

impl Doors {
    pub fn moving(&self) -> bool {
        !self.arrivals.is_empty() || !self.ghosts.is_empty()
    }

    pub fn presence(&self, window: &Window) -> Option<f64> {
        self.arrivals
            .iter()
            .find(|(other, _)| other == window)
            .map(|(_, presence)| presence.value().clamp(0.0, 1.0))
    }

    pub fn forget(&mut self, window: &Window) {
        self.arrivals.retain(|(other, _)| other != window);
    }

    pub fn advance(&mut self, now: Duration) {
        self.arrivals.retain_mut(|(_, presence)| {
            presence.advance(1.0, now);
            !presence.rests_at(1.0)
        });
        self.ghosts.retain_mut(|ghost| {
            ghost.presence.advance(0.0, now);
            !ghost.presence.rests_at(0.0)
        });
    }
}

impl Euphony {
    pub fn open_door(&mut self, window: &Window) {
        let now = self.clock.now().into();
        self.doors
            .arrivals
            .push((window.clone(), Slide::starting(now)));
    }

    pub fn close_door(&mut self, window: &Window) {
        let looks = self.looks.take(window);
        let title = self.titles.take(window);
        let shown = self.doors.presence(window).unwrap_or(1.0);
        self.doors.forget(window);
        let visible = self.space.element_location(window).is_some() && !self.stars.flying(window);
        let Some(place) = looks.first().map(|look| look.place).filter(|_| visible) else {
            return;
        };
        let mut presence = Slide::starting(self.clock.now().into());
        presence.jump(shown);
        self.doors.ghosts.push(Ghost {
            looks,
            title,
            place,
            presence,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doors_grow_around_the_middle_of_the_whole_window() {
        let content = Rect::new((100.0, 132.0).into(), (400.0, 268.0).into());
        assert_eq!(grown(content, 1.0, 1.0), content);
        let small = grown(content, 1.0, 0.0);
        let above = f64::from(TITLE_HEIGHT) * DOOR_SCALE;
        let middle = |rect: Rect, above: f64| {
            (
                rect.loc.x + rect.size.w / 2.0,
                rect.loc.y + (rect.size.h - above) / 2.0,
            )
        };
        let (before, after) = (middle(content, 32.0), middle(small, above));
        assert!((before.0 - after.0).abs() < 0.001 && (before.1 - after.1).abs() < 0.001);
        assert!(small.size.w < content.size.w);
    }
}
