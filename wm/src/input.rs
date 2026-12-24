use smithay::{
    backend::input::{
        Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent, InputTime, KeyState,
        KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    },
    desktop::Window,
    input::{
        keyboard::{FilterResult, Keycode, Keysym, ModifiersState},
        pointer::{AxisFrame, ButtonEvent, MotionEvent},
    },
    utils::{Logical, Point, Rectangle, SERIAL_COUNTER},
};

use crate::{
    config::{TERMINAL, WHEEL_STEP},
    state::Euphony,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Quit,
    Terminal(i32),
    OpenTerminal,
    CloseWindow,
}

pub fn shortcut(modifiers: &ModifiersState, key: Keysym, plain: Keysym) -> Option<Shortcut> {
    let first = Keysym::XF86_Switch_VT_1.raw();
    if (first..=Keysym::XF86_Switch_VT_12.raw()).contains(&key.raw()) {
        return Some(Shortcut::Terminal((key.raw() - first) as i32 + 1));
    }
    match plain {
        Keysym::BackSpace if modifiers.ctrl && modifiers.alt => Some(Shortcut::Quit),
        Keysym::Return if modifiers.logo => Some(Shortcut::OpenTerminal),
        Keysym::q if modifiers.logo => Some(Shortcut::CloseWindow),
        _ => None,
    }
}

impl Euphony {
    pub fn handle_input<B: InputBackend>(&mut self, event: InputEvent<B>) {
        match event {
            InputEvent::Keyboard { event } => {
                self.press_key(event.key_code(), event.state(), event.time())
            }
            InputEvent::PointerMotion { event } => {
                let target = self.pointer_location() + event.delta();
                self.move_pointer(target, event.time());
            }
            InputEvent::PointerButton { event } => {
                self.press_button(event.button_code(), event.state(), event.time())
            }
            InputEvent::PointerAxis { event } => self.scroll::<B>(event),
            _ => {}
        }
    }

    pub fn press_key(&mut self, code: Keycode, key_state: KeyState, time: InputTime) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let action = keyboard.input(
            self,
            code,
            key_state,
            SERIAL_COUNTER.next_serial(),
            time,
            |state, modifiers, key| {
                if key_state == KeyState::Released {
                    let held = state.held_shortcuts.len();
                    state.held_shortcuts.retain(|other| *other != code);
                    return if state.held_shortcuts.len() < held {
                        FilterResult::Intercept(None)
                    } else {
                        FilterResult::Forward
                    };
                }
                let plain = key.raw_syms().first().copied().unwrap_or(Keysym::NoSymbol);
                match shortcut(modifiers, key.modified_sym(), plain) {
                    Some(action) => {
                        state.held_shortcuts.push(code);
                        FilterResult::Intercept(Some(action))
                    }
                    None => FilterResult::Forward,
                }
            },
        );
        if let Some(Some(action)) = action {
            self.perform(action);
        }
    }

    fn perform(&mut self, action: Shortcut) {
        match action {
            Shortcut::Quit => self.quit(),
            Shortcut::Terminal(number) => {
                if let Some(hardware) = &mut self.hardware {
                    hardware.switch_terminal(number);
                }
            }
            Shortcut::OpenTerminal => self.launch(TERMINAL),
            Shortcut::CloseWindow => {
                if let Some(toplevel) = self.active_window().as_ref().and_then(Window::toplevel) {
                    toplevel.send_close();
                }
            }
        }
    }

    fn active_window(&self) -> Option<Window> {
        let surface = self.seat.get_keyboard()?.current_focus()?;
        self.window_of(&surface)
    }

    pub fn move_pointer(&mut self, target: Point<f64, Logical>, time: InputTime) {
        let areas: Vec<_> = self
            .space
            .outputs()
            .filter_map(|output| self.space.output_geometry(output))
            .collect();
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let location = nearest(&areas, target);
        let under = self.surface_under(location);
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            },
        );
        pointer.frame(self);
        self.redraw_all();
    }

    fn press_button(&mut self, button: u32, state: ButtonState, time: InputTime) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        if state == ButtonState::Pressed && !pointer.is_grabbed() {
            let window = self
                .space
                .element_under(pointer.current_location())
                .map(|(window, _)| window.clone());
            self.focus(window);
        }
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            },
        );
        pointer.frame(self);
    }

    fn scroll<B: InputBackend>(&mut self, event: B::PointerAxisEvent) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let mut frame = AxisFrame::new(event.time()).source(event.source());
        for axis in [Axis::Horizontal, Axis::Vertical] {
            let notches = event.amount_v120(axis);
            let amount = event
                .amount(axis)
                .or_else(|| notches.map(|notches| notches * WHEEL_STEP / 120.0));
            match amount {
                Some(0.0) if event.source() == AxisSource::Finger => frame = frame.stop(axis),
                Some(amount) if amount != 0.0 => {
                    frame = frame.value(axis, amount);
                    if let Some(notches) = notches {
                        frame = frame.v120(axis, notches as i32);
                    }
                }
                _ => {}
            }
        }
        pointer.axis(self, frame);
        pointer.frame(self);
    }
}

fn nearest(areas: &[Rectangle<i32, Logical>], target: Point<f64, Logical>) -> Point<f64, Logical> {
    let distance = |point: &Point<f64, Logical>| {
        let gap = *point - target;
        gap.x * gap.x + gap.y * gap.y
    };
    areas
        .iter()
        .map(|area| {
            let area = area.to_f64();
            Point::from((
                target.x.clamp(area.loc.x, area.loc.x + area.size.w - 1.0),
                target.y.clamp(area.loc.y, area.loc.y + area.size.h - 1.0),
            ))
        })
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holding(ctrl: bool, alt: bool, logo: bool) -> ModifiersState {
        ModifiersState {
            ctrl,
            alt,
            logo,
            ..Default::default()
        }
    }

    #[test]
    fn the_emergency_exit_needs_ctrl_and_alt() {
        let back = Keysym::BackSpace;
        assert_eq!(
            shortcut(&holding(true, true, false), back, back),
            Some(Shortcut::Quit)
        );
        assert_eq!(shortcut(&holding(true, false, false), back, back), None);
        assert_eq!(shortcut(&holding(false, false, false), back, back), None);
    }

    #[test]
    fn terminal_switching_keeps_the_number() {
        let key = Keysym::XF86_Switch_VT_3;
        assert_eq!(
            shortcut(&holding(true, true, false), key, Keysym::F3),
            Some(Shortcut::Terminal(3))
        );
    }

    #[test]
    fn the_pointer_crosses_between_screens_but_never_leaves_them() {
        let areas = [
            Rectangle::new((0, 0).into(), (1920, 1080).into()),
            Rectangle::new((1920, 0).into(), (1920, 1080).into()),
        ];
        assert_eq!(
            nearest(&areas, (2000.0, 500.0).into()),
            (2000.0, 500.0).into()
        );
        assert_eq!(
            nearest(&areas, (-50.0, 2000.0).into()),
            (0.0, 1079.0).into()
        );
        assert_eq!(
            nearest(&areas, (9000.0, 10.0).into()),
            (3839.0, 10.0).into()
        );
    }
}
