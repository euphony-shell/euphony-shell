use std::time::Duration;

use smithay::{
    desktop::Window,
    output::Output,
    utils::{IsAlive, Logical, Point},
};

use crate::{motion::Slide, state::Euphony};

#[derive(Default)]
pub struct Desks {
    list: Vec<Desk>,
    away: Vec<(String, usize)>,
}

pub struct Desk {
    screen: String,
    current: usize,
    stacks: Vec<Stack>,
    slide: Slide,
    carried: Option<Window>,
}

#[derive(Default)]
struct Stack {
    windows: Vec<Parked>,
    origin: Option<(String, usize)>,
}

pub struct Parked {
    pub window: Window,
    pub offset: Point<i32, Logical>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    Step(i32),
    Number(usize),
    Last,
}

pub struct Layer<'a> {
    pub shift: f64,
    pub parked: Option<&'a [Parked]>,
}

impl Desk {
    fn new(screen: String) -> Self {
        Self {
            screen,
            current: 0,
            stacks: vec![Stack::default()],
            slide: Slide::default(),
            carried: None,
        }
    }

    pub fn carried(&self) -> Option<&Window> {
        self.carried.as_ref()
    }

    pub fn layers(&self) -> Vec<Layer<'_>> {
        let at = self.slide.value();
        let count = self.stacks.len() as i64;
        let (first, last) = (at.floor() as i64, at.ceil() as i64);
        (first..=last)
            .map(|index| {
                let desk = index.rem_euclid(count) as usize;
                Layer {
                    shift: index as f64 - at,
                    parked: (desk != self.current).then(|| self.stacks[desk].windows.as_slice()),
                }
            })
            .collect()
    }

    fn choose(&self, goal: Goal) -> Option<(usize, i32)> {
        let count = self.stacks.len();
        let (index, step) = match goal {
            Goal::Step(step) => (
                (self.current as i64 + i64::from(step)).rem_euclid(count as i64) as usize,
                step,
            ),
            Goal::Number(index) => (index, 0),
            Goal::Last => (count - 1, 0),
        };
        (index < count && index != self.current).then_some((index, step))
    }

    fn turn_to(&mut self, index: usize, step: i32) {
        let count = self.stacks.len() as f64;
        if step > 0 && index < self.current {
            self.slide.shift(-count);
        } else if step < 0 && index > self.current {
            self.slide.shift(count);
        }
        self.current = index;
    }

    fn tidy(&mut self, current_in_use: bool) {
        let in_use = |desk: &Self, index: usize| {
            if index == desk.current {
                current_in_use
            } else {
                !desk.stacks[index].windows.is_empty()
            }
        };
        if self.slide.rests_at(self.current as f64) {
            let mut index = 0;
            while index < self.stacks.len() {
                if index == self.current || in_use(self, index) {
                    index += 1;
                    continue;
                }
                self.stacks.remove(index);
                if index < self.current {
                    self.current -= 1;
                    self.slide.shift(-1.0);
                }
            }
        }
        if in_use(self, self.stacks.len() - 1) {
            self.stacks.push(Stack::default());
        }
    }

    fn drop_origin(&mut self, screen: &str) -> Vec<(usize, Stack)> {
        let mut back = Vec::new();
        let mut index = 0;
        while index < self.stacks.len() {
            let origin = self.stacks[index]
                .origin
                .take_if(|(origin, _)| origin == screen);
            match origin {
                Some((_, place)) if index != self.current => {
                    back.push((place, self.stacks.remove(index)));
                    if index < self.current {
                        self.current -= 1;
                    }
                }
                _ => index += 1,
            }
        }
        self.slide.jump(self.current as f64);
        back
    }
}

impl Desks {
    pub fn on(&self, output: &Output) -> Option<&Desk> {
        let name = output.name();
        self.list.iter().find(|desk| desk.screen == name)
    }

    fn entry(&mut self, screen: &str) -> &mut Desk {
        let index = self
            .list
            .iter()
            .position(|desk| desk.screen == screen)
            .unwrap_or_else(|| {
                self.list.push(Desk::new(screen.to_owned()));
                self.list.len() - 1
            });
        &mut self.list[index]
    }

    pub fn parked(&self) -> impl Iterator<Item = &Window> {
        self.list
            .iter()
            .flat_map(|desk| &desk.stacks)
            .flat_map(|stack| &stack.windows)
            .map(|parked| &parked.window)
    }

    pub fn whereabouts(&self, window: &Window) -> Option<(String, usize)> {
        self.list.iter().find_map(|desk| {
            let index = desk
                .stacks
                .iter()
                .position(|stack| stack.windows.iter().any(|parked| &parked.window == window))?;
            Some((desk.screen.clone(), index))
        })
    }

    pub fn forget(&mut self, window: &Window) -> bool {
        let mut found = false;
        for desk in &mut self.list {
            desk.carried.take_if(|carried| carried == window);
            for stack in &mut desk.stacks {
                stack.windows.retain(|parked| {
                    let ours = &parked.window == window;
                    found |= ours;
                    !ours
                });
            }
        }
        found
    }

    pub fn sliding(&self) -> bool {
        self.list
            .iter()
            .any(|desk| !desk.slide.rests_at(desk.current as f64))
    }

    pub fn advance(&mut self, now: Duration) {
        for desk in &mut self.list {
            desk.slide.advance(desk.current as f64, now);
            if desk.slide.rests_at(desk.current as f64) {
                desk.carried = None;
            }
        }
    }

    pub fn position(&self, output: &Output) -> (usize, usize) {
        self.on(output)
            .map_or((0, 1), |desk| (desk.current, desk.stacks.len()))
    }
}

impl Euphony {
    fn windows_on(&self, output: &Output) -> Vec<Window> {
        self.space
            .elements()
            .filter(|window| self.screen_of(window).as_ref() == Some(output))
            .cloned()
            .collect()
    }

    pub fn top_window_on(&self, output: &Output) -> Option<Window> {
        self.windows_on(output).pop()
    }

    fn park(&mut self, output: &Output, except: Option<&Window>) {
        let Some(area) = self.space.output_geometry(output) else {
            return;
        };
        let parked: Vec<Parked> = self
            .windows_on(output)
            .into_iter()
            .filter(|window| Some(window) != except)
            .filter_map(|window| {
                let offset = self.space.element_location(&window)? - area.loc;
                Some(Parked { window, offset })
            })
            .collect();
        for Parked { window, .. } in &parked {
            window.set_activated(false);
            if let Some(toplevel) = window.toplevel() {
                toplevel.send_pending_configure();
            }
            self.motions.forget(window);
            self.space.unmap_elem(window);
        }
        let desk = self.desks.entry(&output.name());
        let current = desk.current;
        desk.stacks[current].windows = parked;
    }

    fn unpark(&mut self, output: &Output) {
        let Some(area) = self.space.output_geometry(output) else {
            return;
        };
        let desk = self.desks.entry(&output.name());
        let current = desk.current;
        for Parked { window, offset } in std::mem::take(&mut desk.stacks[current].windows) {
            if window.alive() {
                self.space
                    .map_element(window.clone(), area.loc + offset, false);
                self.fit_window(&window);
            }
        }
    }

    fn tidy_desks(&mut self, output: &Output) {
        let in_use = !self.windows_on(output).is_empty();
        self.desks.entry(&output.name()).tidy(in_use);
    }

    pub fn go_to_desk(&mut self, output: &Output, goal: Goal, carried: Option<Window>) -> bool {
        self.tidy_desks(output);
        let now = self.clock.now().into();
        let desk = self.desks.entry(&output.name());
        let Some((index, step)) = desk.choose(goal) else {
            return false;
        };
        desk.slide.wake(now);
        self.park(output, carried.as_ref());
        if let Some(window) = &carried {
            self.homes.retain(|home| &home.window != window);
        }
        let desk = self.desks.entry(&output.name());
        desk.turn_to(index, step);
        desk.carried = carried.clone();
        self.unpark(output);
        self.space.refresh();
        self.active_screen = Some(output.clone());
        let next = carried.or_else(|| self.top_window_on(output));
        self.focus(next);
        true
    }

    pub fn switch_desk(&mut self, goal: Goal) {
        if let Some(output) = self.active_output() {
            self.go_to_desk(&output, goal, None);
        }
    }

    pub fn carry_to_desk(&mut self, goal: Goal) {
        let Some(window) = self.active_window() else {
            return;
        };
        if let Some(output) = self.screen_of(&window) {
            self.go_to_desk(&output, goal, Some(window));
        }
    }

    pub fn reveal(&mut self, window: &Window) {
        if self.restore(window) {
            return;
        }
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for output in outputs {
            self.tidy_desks(&output);
            if let Some((screen, index)) = self.desks.whereabouts(window)
                && screen == output.name()
            {
                self.go_to_desk(&output, Goal::Number(index), None);
            }
        }
        self.focus(Some(window.clone()));
    }

    pub fn settle_desks(&mut self) {
        let mut outputs: Vec<Output> = self.space.outputs().cloned().collect();
        outputs.sort_by_key(|output| self.space.output_geometry(output).map(|area| area.loc.x));
        let Some(first) = outputs.first().map(Output::name) else {
            return;
        };
        let known = |screen: &str| outputs.iter().any(|output| output.name() == screen);
        let (kept, orphans): (Vec<_>, Vec<_>) = std::mem::take(&mut self.desks.list)
            .into_iter()
            .partition(|desk| known(&desk.screen));
        self.desks.list = kept;
        let missing: Vec<&Output> = outputs
            .iter()
            .filter(|output| self.desks.on(output).is_none())
            .collect();
        let host = self
            .desks
            .list
            .first()
            .map_or(first, |desk| desk.screen.clone());
        for orphan in orphans {
            self.desks
                .away
                .push((orphan.screen.clone(), orphan.current));
            for (index, mut stack) in orphan.stacks.into_iter().enumerate() {
                if !stack.windows.is_empty() {
                    stack.origin.get_or_insert((orphan.screen.clone(), index));
                    self.desks.entry(&host).stacks.push(stack);
                }
            }
        }
        for output in missing {
            self.return_desks(output, &outputs);
        }
    }

    fn return_desks(&mut self, returned: &Output, outputs: &[Output]) {
        let name = returned.name();
        let mut back = Vec::new();
        for output in outputs.iter().filter(|output| *output != returned) {
            let desk = self.desks.entry(&output.name());
            let guest = |stack: &Stack| {
                stack
                    .origin
                    .as_ref()
                    .is_some_and(|(origin, _)| *origin == name)
            };
            if guest(&desk.stacks[desk.current]) {
                self.park(output, None);
                let desk = self.desks.entry(&output.name());
                let own = desk.stacks.iter().position(|stack| !guest(stack));
                desk.current = own.unwrap_or_else(|| {
                    desk.stacks.push(Stack::default());
                    desk.stacks.len() - 1
                });
                self.unpark(output);
            }
            back.extend(self.desks.entry(&output.name()).drop_origin(&name));
        }
        back.sort_by_key(|(place, _)| *place);
        let current = self
            .desks
            .away
            .iter()
            .position(|(screen, _)| *screen == name)
            .map_or(0, |index| self.desks.away.swap_remove(index).1);
        let before = back.iter().filter(|(place, _)| *place < current).count();
        let desk = self.desks.entry(&name);
        desk.stacks = back.into_iter().map(|(_, stack)| stack).collect();
        desk.stacks.insert(before, Stack::default());
        desk.current = before;
        desk.slide.jump(before as f64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk(count: usize, current: usize) -> Desk {
        let mut desk = Desk::new("screen".into());
        desk.stacks.resize_with(count, Stack::default);
        desk.current = current;
        desk.slide.jump(current as f64);
        desk
    }

    #[test]
    fn stepping_wraps_around_but_numbers_do_not() {
        let desk = desk(3, 2);
        assert_eq!(desk.choose(Goal::Step(1)), Some((0, 1)));
        assert_eq!(desk.choose(Goal::Step(-1)), Some((1, -1)));
        assert_eq!(desk.choose(Goal::Number(3)), None);
        assert_eq!(desk.choose(Goal::Last), None);
    }

    #[test]
    fn wrapping_forward_keeps_sliding_forward() {
        let mut desk = desk(3, 2);
        desk.turn_to(0, 1);
        assert_eq!(desk.slide.value(), -1.0);
        let layers = desk.layers();
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].shift, 0.0);
        assert!(layers[0].parked.is_some());
    }

    #[test]
    fn there_is_always_one_spare_desk_at_the_end() {
        let mut desk = desk(1, 0);
        desk.tidy(false);
        assert_eq!(desk.stacks.len(), 1);
        desk.tidy(true);
        assert_eq!(desk.stacks.len(), 2);
        desk.turn_to(1, 0);
        desk.slide.jump(1.0);
        desk.tidy(false);
        assert_eq!((desk.stacks.len(), desk.current), (1, 0));
    }
}
