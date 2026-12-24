use std::time::Duration;

use smithay::{
    backend::input::{
        Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent, InputTime, KeyState,
        KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    },
    input::{
        keyboard::{FilterResult, Keycode, Keysym, ModifiersState},
        pointer::{AxisFrame, ButtonEvent, CursorImageStatus, MotionEvent},
    },
    reexports::{
        calloop::timer::{TimeoutAction, Timer},
        wayland_protocols::xdg::shell::server::xdg_toplevel::State,
        wayland_server::{Resource, protocol::wl_surface::WlSurface},
    },
    utils::{Logical, Point, Rectangle, SERIAL_COUNTER},
};

use crate::{
    config::{
        BROWSER, KEY_REPEAT_DELAY, LEVEL_REPEAT_RATE, LOCK_INPUT, PLAY, PLAY_NEXT, PLAY_PREVIOUS,
        TERMINAL, WHEEL_STEP,
    },
    desks::Goal,
    drag::{Drag, Edges},
    panels::ABOVE,
    snap::Side,
    state::Euphony,
};

pub const LEFT_BUTTON: u32 = 0x110;
pub const RIGHT_BUTTON: u32 = 0x111;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    Quit,
    Terminal(i32),
    Start(&'static str),
    CloseWindow,
    Fill(State),
    VisitScreen(i32),
    ThrowWindow(i32),
    Look(Side),
    Push(Side),
    Desk(Goal),
    CarryToDesk(Goal),
    Cycle(i32),
    Launcher,
    Camera,
    StopCycling,
    Lock,
    Media(&'static str),
}

pub fn shortcut(modifiers: &ModifiersState, key: Keysym, plain: Keysym) -> Option<Shortcut> {
    let first = Keysym::XF86_Switch_VT_1.raw();
    if (first..=Keysym::XF86_Switch_VT_12.raw()).contains(&key.raw()) {
        return Some(Shortcut::Terminal((key.raw() - first) as i32 + 1));
    }
    if let Some(action) = media_key(plain) {
        return Some(action);
    }
    let ModifiersState {
        ctrl,
        alt,
        shift,
        logo,
        ..
    } = *modifiers;
    match (logo, ctrl, alt, shift, plain) {
        (_, true, true, _, Keysym::BackSpace) => Some(Shortcut::Quit),
        (true, false, false, false, Keysym::Escape) => Some(Shortcut::Lock),
        (true, false, false, false, Keysym::t) => Some(Shortcut::Start(TERMINAL)),
        (true, false, false, false, Keysym::b) => Some(Shortcut::Start(BROWSER)),
        (true, false, true, false, Keysym::_1) => Some(Shortcut::Start(LOCK_INPUT)),
        (true, false, false, false, Keysym::q) | (false, false, true, false, Keysym::F4) => {
            Some(Shortcut::CloseWindow)
        }
        (true, false, false, false, Keysym::m) => Some(Shortcut::Fill(State::Maximized)),
        (true, false, false, false, Keysym::F11) => Some(Shortcut::Fill(State::Fullscreen)),
        (true, false, true, shift, Keysym::Left | Keysym::h) => Some(towards(shift, -1)),
        (true, false, true, shift, Keysym::Right | Keysym::l) => Some(towards(shift, 1)),
        (true, false, false, true, Keysym::Tab) | (false, false, true, true, Keysym::Tab) => {
            Some(Shortcut::Cycle(-1))
        }
        (true, false, false, false, Keysym::Tab) | (false, false, true, false, Keysym::Tab) => {
            Some(Shortcut::Cycle(1))
        }
        (true, true, false, false, Keysym::s) => Some(Shortcut::Camera),
        (true, true, false, shift, key) => {
            let side = direction(key).filter(|side| side.y != 0)?;
            Some(to_desk(shift, Goal::Step(side.y)))
        }
        (true, false, false, shift, Keysym::_0) => Some(to_desk(shift, Goal::Last)),
        (true, false, false, shift, key) => {
            let first = Keysym::_1.raw();
            if (first..=Keysym::_9.raw()).contains(&key.raw()) {
                let index = (key.raw() - first) as usize;
                return Some(to_desk(shift, Goal::Number(index)));
            }
            let side = direction(key)?;
            Some(if shift {
                Shortcut::Push(side)
            } else {
                Shortcut::Look(side)
            })
        }
        _ => None,
    }
}

fn media_key(key: Keysym) -> Option<Shortcut> {
    Some(match key {
        Keysym::XF86_AudioRaiseVolume => Shortcut::Media("louder"),
        Keysym::XF86_AudioLowerVolume => Shortcut::Media("quieter"),
        Keysym::XF86_AudioMute => Shortcut::Media("mute"),
        Keysym::XF86_AudioMicMute => Shortcut::Media("microphone"),
        Keysym::XF86_MonBrightnessUp => Shortcut::Media("brighter"),
        Keysym::XF86_MonBrightnessDown => Shortcut::Media("dimmer"),
        Keysym::XF86_AudioPlay | Keysym::XF86_AudioPause => Shortcut::Start(PLAY),
        Keysym::XF86_AudioNext => Shortcut::Start(PLAY_NEXT),
        Keysym::XF86_AudioPrev => Shortcut::Start(PLAY_PREVIOUS),
        _ => return None,
    })
}

fn repeats(action: &Shortcut) -> bool {
    matches!(
        action,
        Shortcut::Media("louder" | "quieter" | "brighter" | "dimmer")
    )
}

fn direction(key: Keysym) -> Option<Side> {
    let (x, y) = match key {
        Keysym::Left | Keysym::h => (-1, 0),
        Keysym::Right | Keysym::l => (1, 0),
        Keysym::Up | Keysym::k => (0, -1),
        Keysym::Down | Keysym::j => (0, 1),
        _ => return None,
    };
    Some(Side { x, y })
}

fn to_desk(shift: bool, goal: Goal) -> Shortcut {
    if shift {
        Shortcut::CarryToDesk(goal)
    } else {
        Shortcut::Desk(goal)
    }
}

fn towards(shift: bool, step: i32) -> Shortcut {
    if shift {
        Shortcut::ThrowWindow(step)
    } else {
        Shortcut::VisitScreen(step)
    }
}

impl Euphony {
    pub fn handle_input<B: InputBackend>(&mut self, event: InputEvent<B>) {
        self.idle.touched();
        match event {
            InputEvent::Keyboard { event } => {
                self.press_key(event.key_code(), event.state(), event.time())
            }
            InputEvent::PointerMotion { event } => {
                self.nudge_pointer(event.delta(), event.delta_unaccel(), event.time());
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
        let locked = self.lock.is_on();
        let commanded = locked || self.commanding_panel().is_some();
        let cycling = self.cycling();
        let action = keyboard.input(
            self,
            code,
            key_state,
            SERIAL_COUNTER.next_serial(),
            time,
            |state, modifiers, key| {
                let plain = key.raw_syms().first().copied().unwrap_or(Keysym::NoSymbol);
                let is_super = matches!(plain, Keysym::Super_L | Keysym::Super_R);
                if key_state == KeyState::Released {
                    if is_super && std::mem::take(&mut state.super_alone) {
                        if !commanded {
                            return FilterResult::Intercept(Some(Shortcut::Launcher));
                        }
                        if !locked {
                            state.expect_panel_to_leave();
                        }
                    }
                    let held = state.held_shortcuts.len();
                    state.held_shortcuts.retain(|other| *other != code);
                    return if state.held_shortcuts.len() < held {
                        FilterResult::Intercept(None)
                    } else {
                        FilterResult::Forward
                    };
                }
                state.super_alone = is_super;
                if cycling && plain == Keysym::Escape {
                    state.held_shortcuts.push(code);
                    return FilterResult::Intercept(Some(Shortcut::StopCycling));
                }
                let allowed = |action: &Shortcut| {
                    !commanded
                        || matches!(
                            action,
                            Shortcut::Quit
                                | Shortcut::Terminal(_)
                                | Shortcut::Lock
                                | Shortcut::Media(_)
                                | Shortcut::Start(PLAY | PLAY_NEXT | PLAY_PREVIOUS)
                        )
                        || matches!(action, Shortcut::Start(LOCK_INPUT) if !locked
                        )
                };
                match shortcut(modifiers, key.modified_sym(), plain).filter(allowed) {
                    Some(action) => {
                        state.held_shortcuts.push(code);
                        FilterResult::Intercept(Some(action))
                    }
                    None => FilterResult::Forward,
                }
            },
        );
        if let Some(timer) = self.repeating.take() {
            self.handle.remove(timer);
        }
        if let Some(Some(action)) = action {
            if repeats(&action) {
                self.repeat(action);
            }
            self.perform(action);
        }
        let held = keyboard.modifier_state();
        if !held.logo && !held.alt {
            self.finish_cycling();
        }
    }

    fn repeat(&mut self, action: Shortcut) {
        let first = Duration::from_millis(KEY_REPEAT_DELAY.unsigned_abs().into());
        let next = Duration::from_secs(1) / LEVEL_REPEAT_RATE;
        let timer = Timer::from_duration(first);
        self.repeating = self
            .handle
            .insert_source(timer, move |_, _, state| {
                state.perform(action);
                TimeoutAction::ToDuration(next)
            })
            .ok();
    }

    fn perform(&mut self, action: Shortcut) {
        match action {
            Shortcut::Quit => self.quit(),
            Shortcut::Terminal(number) => {
                if let Some(hardware) = &mut self.hardware {
                    hardware.switch_terminal(number);
                }
            }
            Shortcut::Start(command) => self.launch(command),
            Shortcut::Fill(state) => self.toggle_fill(state),
            Shortcut::VisitScreen(step) => self.visit_screen(step),
            Shortcut::ThrowWindow(step) => self.throw(step),
            Shortcut::Look(side) => self.look(side),
            Shortcut::Push(side) => self.push_window(side),
            Shortcut::Desk(goal) => self.switch_desk(goal),
            Shortcut::CarryToDesk(goal) => self.carry_to_desk(goal),
            Shortcut::Cycle(step) => self.cycle_windows(step),
            Shortcut::Launcher => self.open_launcher(),
            Shortcut::Camera => self.open_camera(),
            Shortcut::StopCycling => self.cancel_cycling(),
            Shortcut::Lock => self.lock_screen(),
            Shortcut::Media(key) => self.watchers.tell(&format!("key\t{key}\n")),
            Shortcut::CloseWindow => {
                if let Some(window) = self.active_window() {
                    self.ask_to_close(&window);
                }
            }
        }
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
        let screen = |at| self.space.output_under(at).next().cloned();
        let entered = screen(location);
        if entered != screen(pointer.current_location()) {
            self.active_screen = entered;
        }
        let under = self.surface_under(location);
        if !pointer.is_grabbed() {
            let covered = self.lock.is_on()
                || self.panel_under(location, ABOVE).is_some()
                || self.x11.menu_under(location).is_some();
            self.point_at_titles(location, covered);
        }
        if !pointer.is_grabbed() {
            let owner = |surface: &WlSurface| surface.client().map(|client| client.id());
            let next = under.as_ref().and_then(|(surface, _)| owner(surface));
            if next != pointer.current_focus().as_ref().and_then(owner) {
                self.cursor = CursorImageStatus::default_named();
            }
        }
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

    pub fn press_button(&mut self, button: u32, state: ButtonState, time: InputTime) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        self.super_alone = false;
        let at = pointer.current_location();
        if self.lock.is_on() {
            self.send_button(button, state, time);
            return;
        }
        if self.cycling() {
            if state == ButtonState::Pressed {
                self.choose_card(at);
            }
            return;
        }
        if state == ButtonState::Released && button == LEFT_BUTTON {
            self.release_frame(at);
        }
        if state == ButtonState::Pressed
            && !pointer.is_grabbed()
            && self.panel_under(at, ABOVE).is_none()
            && self.x11.menu_under(at).is_none()
        {
            let (window, hit) = self.window_under(at).unzip();
            self.active_screen = self.output_under_pointer();
            self.focus(window.clone());
            let held = self
                .seat
                .get_keyboard()
                .is_some_and(|keyboard| keyboard.modifier_state().logo);
            if held && let Some(window) = window.clone() {
                let drag = match (button, self.space.element_geometry(&window)) {
                    (LEFT_BUTTON, _) => Some(Drag::Move),
                    (RIGHT_BUTTON, Some(rect)) => Some(Drag::Resize(Edges::nearest(rect, at))),
                    _ => None,
                };
                if let Some(drag) = drag {
                    self.drag(&window, drag, button);
                }
            } else if button == LEFT_BUTTON
                && let (Some(window), Some(hit)) = (window, hit)
            {
                self.press_frame(&window, &hit, button, self.clock.now().into());
            }
        }
        self.send_button(button, state, time);
    }

    fn send_button(&mut self, button: u32, state: ButtonState, time: InputTime) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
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
    fn media_keys_work_with_any_modifier() {
        let key = Keysym::XF86_AudioRaiseVolume;
        for held in [holding(false, false, false), holding(true, false, true)] {
            assert_eq!(shortcut(&held, key, key), Some(Shortcut::Media("louder")));
        }
        assert!(repeats(&Shortcut::Media("dimmer")));
        assert!(!repeats(&Shortcut::Media("mute")));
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
