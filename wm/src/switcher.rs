use smithay::desktop::Window;

use crate::state::Euphony;

#[derive(Default)]
pub struct Recent {
    order: Vec<Window>,
    choosing: Option<usize>,
}

impl Recent {
    pub fn used(&mut self, window: &Window) {
        if self.choosing.is_none() {
            self.order.retain(|other| other != window);
            self.order.insert(0, window.clone());
        } else if !self.order.contains(window) {
            self.order.push(window.clone());
        }
    }

    pub fn forget(&mut self, window: &Window) {
        self.order.retain(|other| other != window);
        self.choosing = self
            .choosing
            .map(|index| index.min(self.order.len().saturating_sub(1)));
    }

    fn step(&mut self, step: i32) -> Option<Window> {
        let count = self.order.len();
        if count == 0 {
            return None;
        }
        let from = self.choosing.unwrap_or(0) as i64;
        let index = (from + i64::from(step)).rem_euclid(count as i64) as usize;
        self.choosing = Some(index);
        self.order.get(index).cloned()
    }

    fn settle(&mut self) {
        if let Some(index) = self.choosing.take()
            && index < self.order.len()
        {
            let window = self.order.remove(index);
            self.order.insert(0, window);
        }
    }
}

impl Euphony {
    pub fn cycle_windows(&mut self, step: i32) {
        if let Some(window) = self.recent.step(step) {
            self.reveal(&window);
        }
    }

    pub fn finish_cycling(&mut self) {
        self.recent.settle();
    }
}
