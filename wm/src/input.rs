use std::time::{Duration, Instant};

use euphony_ui::shortcuts::{Action, Chord, Held, Key, Shortcuts, Slot, Start};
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
        BROWSER, LEVEL_REPEAT_RATE, LOCK_INPUT, PLAY, PLAY_NEXT, PLAY_PREVIOUS, SHORTCUTS,
        SPARE_TERMINAL, START_APP, START_COMMAND, TERMINAL, WHEEL_STEP,
    },
    desks::Goal,
    drag::{Drag, Edges},
    inlay,
    panels::ABOVE,
    snap::Side,
    state::Euphony,
    titles::Hit,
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
    Cycle(i32, Held),
    Own(usize),
    Learned(Chord),
    Launcher,
    Camera,
    Film,
    StopCycling,
    StopCarrying,
    Lock,
    Media(&'static str),
}

fn always(modifiers: &ModifiersState, key: Keysym, plain: Keysym) -> Option<Shortcut> {
    let first = Keysym::XF86_Switch_VT_1.raw();
    if (first..=Keysym::XF86_Switch_VT_12.raw()).contains(&key.raw()) {
        return Some(Shortcut::Terminal((key.raw() - first) as i32 + 1));
    }
    if modifiers.ctrl && modifiers.alt && plain == Keysym::BackSpace {
        return Some(Shortcut::Quit);
    }
    media_key(plain)
}

fn held(modifiers: &ModifiersState) -> Held {
    Held {
        logo: modifiers.logo,
        control: modifiers.ctrl,
        alt: modifiers.alt,
        shift: modifiers.shift,
    }
}

fn chosen(shortcuts: &Shortcuts, held: Held, plain: Keysym) -> Option<Shortcut> {
    let (slot, sign, back) = shortcuts.find(held, plain)?;
    let action = match slot {
        Slot::Own(index) => return Some(Shortcut::Own(index)),
        Slot::Action(action) => action,
    };
    let side = direction(sign);
    let digit = sign.raw().wrapping_sub(Keysym::_1.raw()) as usize;
    let goal = if digit < 9 {
        Goal::Number(digit)
    } else {
        Goal::Last
    };
    Some(match action {
        Action::Terminal => Shortcut::Start(TERMINAL),
        Action::SpareTerminal => Shortcut::Start(SPARE_TERMINAL),
        Action::Browser => Shortcut::Start(BROWSER),
        Action::Screenshot => Shortcut::Camera,
        Action::Film => Shortcut::Film,
        Action::Shortcuts => Shortcut::Start(SHORTCUTS),
        Action::Lock => Shortcut::Lock,
        Action::Hold => Shortcut::Start(LOCK_INPUT),
        Action::Close => Shortcut::CloseWindow,
        Action::Maximize => Shortcut::Fill(State::Maximized),
        Action::Fullscreen => Shortcut::Fill(State::Fullscreen),
        Action::Switch => Shortcut::Cycle(if back { -1 } else { 1 }, held.without_shift()),
        Action::Look => Shortcut::Look(side?),
        Action::Push => Shortcut::Push(side?),
        Action::Desk => Shortcut::Desk(goal),
        Action::CarryToDesk => Shortcut::CarryToDesk(goal),
        Action::StepDesk => Shortcut::Desk(Goal::Step(side?.y)),
        Action::CarryAcross => Shortcut::CarryToDesk(Goal::Step(side?.y)),
        Action::Screen => Shortcut::VisitScreen(side?.x),
        Action::Throw => Shortcut::ThrowWindow(side?.x),
    })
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

impl Euphony {
    pub fn handle_input<B: InputBackend>(&mut self, event: InputEvent<B>) {
        let slept = self.night.is_on();
        match event {
            InputEvent::Keyboard { event } => {
                self.press_key(event.key_code(), event.state(), event.time())
            }
            InputEvent::PointerButton { event } => {
                self.press_button(event.button_code(), event.state(), event.time())
            }
            InputEvent::DeviceAdded { .. } | InputEvent::DeviceRemoved { .. } => {}
            _ if slept => self.stir(),
            InputEvent::PointerMotion { event } => {
                self.idle.touched();
                self.nudge_pointer(event.delta(), event.delta_unaccel(), event.time());
            }
            InputEvent::PointerAxis { event } => {
                self.idle.touched();
                self.scroll::<B>(event);
            }
            _ => self.idle.touched(),
        }
    }

    pub fn press_key(&mut self, code: Keycode, key_state: KeyState, time: InputTime) {
        if self.swallows(code.raw(), key_state == KeyState::Pressed) {
            return;
        }
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let locked = self.lock.is_on();
        if locked && key_state == KeyState::Pressed {
            self.cursor = CursorImageStatus::Hidden;
            self.redraw_all();
        }
        let commanded = locked || self.commanding_panel().is_some();
        let cycling = self.cycling();
        let filming = self.film.is_some();
        let before = keyboard.modifier_state();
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
                let certain = always(modifiers, key.modified_sym(), plain);
                if state.learner.is_some() && !commanded && certain.is_none() {
                    state.super_alone = false;
                    if key.modified_sym().is_modifier_key() || plain.is_modifier_key() {
                        return FilterResult::Forward;
                    }
                    state.held_shortcuts.push(code);
                    return FilterResult::Intercept(Some(Shortcut::Learned(Chord {
                        held: held(modifiers),
                        key: Key::One(plain),
                    })));
                }
                if state.carries.holding() && plain == Keysym::Escape {
                    state.held_shortcuts.push(code);
                    return FilterResult::Intercept(Some(Shortcut::StopCarrying));
                }
                if cycling && plain == Keysym::Escape {
                    state.held_shortcuts.push(code);
                    return FilterResult::Intercept(Some(Shortcut::StopCycling));
                }
                let allowed = |action: &Shortcut| {
                    if state.login.is_some() {
                        return matches!(action, Shortcut::Quit | Shortcut::Terminal(_));
                    }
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
                        || matches!(action, Shortcut::Film if filming)
                };
                let action = certain.or_else(|| chosen(&state.shortcuts, held(modifiers), plain));
                match action.filter(allowed) {
                    Some(action) => {
                        state.held_shortcuts.push(code);
                        FilterResult::Intercept(Some(action))
                    }
                    None => FilterResult::Forward,
                }
            },
        );
        if key_state == KeyState::Pressed {
            self.typed = (action.is_none() && !commanded)
                .then(|| self.active_window())
                .flatten()
                .map(|window| (Instant::now(), window));
        }
        if let Some(timer) = self.repeating.take() {
            self.handle.remove(timer);
        }
        if let Some(Some(action)) = action {
            if repeats(&action) {
                self.repeat(action);
            }
            self.perform(action);
        }
        if self.carries.holding() && keyboard.modifier_state() != before {
            self.refresh_pointer();
        }
        if !self.cycle_held.within(held(&keyboard.modifier_state())) {
            self.finish_cycling();
        }
    }

    fn start_own(&self, index: usize) {
        match self.shortcuts.own().get(index).map(|own| &own.start) {
            Some(Start::App(id)) => self.launch_with(START_APP, &[id]),
            Some(Start::Command(command)) => self.launch_with(START_COMMAND, &[command]),
            None => {}
        }
    }

    fn repeat(&mut self, action: Shortcut) {
        let first = Duration::from_millis(self.choices.repeat_delay.into());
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
            Shortcut::Cycle(step, held) => {
                self.cycle_held = held;
                self.cycle_windows(step);
            }
            Shortcut::Own(index) => self.start_own(index),
            Shortcut::Learned(chord) => {
                self.learner = None;
                self.watchers.tell(&format!("learned\t{}\n", chord.words()));
            }
            Shortcut::Launcher => self.open_launcher(),
            Shortcut::Camera => self.open_camera(),
            Shortcut::Film => self.toggle_film(),
            Shortcut::StopCycling => self.cancel_cycling(),
            Shortcut::StopCarrying => self.stop_carrying(SERIAL_COUNTER.next_serial()),
            Shortcut::Lock => self.lock_screen(),
            Shortcut::Media(key) => self.watchers.tell(&format!("key\t{key}\n")),
            Shortcut::CloseWindow => {
                if let Some(window) = self.active_window() {
                    match inlay::typing(&window) {
                        Some((surface, _)) => {
                            if let Err(error) = surface.close() {
                                eprintln!("cannot close an X11 window: {error}");
                            }
                        }
                        None => self.ask_to_close(&window),
                    }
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
        self.carries.follow(location);
        if !pointer.is_grabbed() {
            let covered = self.lock.is_on()
                || self.panel_under(location, ABOVE).is_some()
                || self.x11.menu_under(location).is_some();
            self.point_at_titles(location, covered);
        }
        if !pointer.is_grabbed() {
            let owner = |surface: &WlSurface| surface.client().map(|client| client.id());
            let next = under.as_ref().and_then(|(surface, _)| owner(surface));
            let changed = if self.lock.is_on() {
                location != pointer.current_location()
            } else {
                next != pointer.current_focus().as_ref().and_then(owner)
            };
            if changed {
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
        if self.swallows(button, state == ButtonState::Pressed) {
            return;
        }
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
            if let (Some(window), Some(Hit::Content(surface, _))) = (&window, &hit) {
                inlay::type_into(window, surface);
            }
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
        let speed = match event.source() {
            AxisSource::Wheel => self.choices.wheel_speed,
            _ => 1.0,
        };
        let mut frame = AxisFrame::new(event.time()).source(event.source());
        for axis in [Axis::Horizontal, Axis::Vertical] {
            let notches = event.amount_v120(axis).map(|notches| notches * speed);
            let amount = event
                .amount(axis)
                .map(|amount| amount * speed)
                .or_else(|| notches.map(|notches| notches * WHEEL_STEP / 120.0));
            match amount {
                Some(0.0) if event.source() == AxisSource::Finger => frame = frame.stop(axis),
                Some(amount) if amount != 0.0 => {
                    frame = frame.value(axis, amount);
                    if let Some(notches) = notches {
                        frame = frame.v120(axis, notches.round() as i32);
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

    fn usual(ctrl: bool, alt: bool, logo: bool, shift: bool, key: Keysym) -> Option<Shortcut> {
        let held = Held {
            logo,
            control: ctrl,
            alt,
            shift,
        };
        chosen(&Shortcuts::default(), held, key)
    }

    #[test]
    fn media_keys_work_with_any_modifier() {
        let key = Keysym::XF86_AudioRaiseVolume;
        for held in [holding(false, false, false), holding(true, false, true)] {
            assert_eq!(always(&held, key, key), Some(Shortcut::Media("louder")));
        }
        assert!(repeats(&Shortcut::Media("dimmer")));
        assert!(!repeats(&Shortcut::Media("mute")));
    }

    #[test]
    fn the_emergency_exit_needs_ctrl_and_alt() {
        let back = Keysym::BackSpace;
        let held = |ctrl, alt| holding(ctrl, alt, false);
        assert_eq!(always(&held(true, true), back, back), Some(Shortcut::Quit));
        assert_eq!(always(&held(true, false), back, back), None);
        assert_eq!(always(&held(false, false), back, back), None);
    }

    #[test]
    fn terminal_switching_keeps_the_number() {
        let key = Keysym::XF86_Switch_VT_3;
        assert_eq!(
            always(&holding(true, true, false), key, Keysym::F3),
            Some(Shortcut::Terminal(3))
        );
    }

    #[test]
    fn the_usual_keys_do_what_they_always_did() {
        use Keysym as K;
        let (left, up) = (Side { x: -1, y: 0 }, Side { x: 0, y: -1 });
        let only = |held| Held {
            logo: held,
            alt: !held,
            ..Held::default()
        };
        for (held, key, expected) in [
            ("s", K::t, Shortcut::Start(TERMINAL)),
            ("sS", K::t, Shortcut::Start(SPARE_TERMINAL)),
            ("s", K::b, Shortcut::Start(BROWSER)),
            ("sa", K::_1, Shortcut::Start(LOCK_INPUT)),
            ("s", K::slash, Shortcut::Start(SHORTCUTS)),
            ("s", K::Escape, Shortcut::Lock),
            ("s", K::q, Shortcut::CloseWindow),
            ("a", K::F4, Shortcut::CloseWindow),
            ("s", K::m, Shortcut::Fill(State::Maximized)),
            ("s", K::F11, Shortcut::Fill(State::Fullscreen)),
            ("sa", K::Left, Shortcut::VisitScreen(-1)),
            ("sa", K::l, Shortcut::VisitScreen(1)),
            ("saS", K::h, Shortcut::ThrowWindow(-1)),
            ("s", K::Tab, Shortcut::Cycle(1, only(true))),
            ("aS", K::Tab, Shortcut::Cycle(-1, only(false))),
            ("sc", K::s, Shortcut::Camera),
            ("sc", K::r, Shortcut::Film),
            ("sc", K::k, Shortcut::Desk(Goal::Step(-1))),
            ("scS", K::Down, Shortcut::CarryToDesk(Goal::Step(1))),
            ("s", K::_0, Shortcut::Desk(Goal::Last)),
            ("s", K::_1, Shortcut::Desk(Goal::Number(0))),
            ("sS", K::_9, Shortcut::CarryToDesk(Goal::Number(8))),
            ("s", K::Left, Shortcut::Look(left)),
            ("sS", K::k, Shortcut::Push(up)),
        ] {
            let on = |letter| held.contains(letter);
            let found = usual(on('c'), on('a'), on('s'), on('S'), key);
            assert_eq!(found, Some(expected), "{held} {key:?}");
        }
        assert_eq!(usual(true, false, true, false, K::Left), None);
        assert_eq!(usual(false, false, false, false, K::t), None);
        assert_eq!(usual(true, false, false, false, K::c), None);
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
