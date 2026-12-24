use std::{
    error::Error,
    ffi::OsString,
    process::{Command, Stdio},
    sync::Arc,
};

use smithay::{
    backend::{input::InputTime, renderer::element::memory::MemoryRenderBuffer},
    desktop::{PopupManager, Space, Window, WindowSurfaceType},
    input::{Seat, SeatState, keyboard::Keycode, pointer::CursorImageStatus},
    output::Output,
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction, generic::Generic,
        },
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_server::{
            Client, Display, DisplayHandle,
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::wl_surface::WlSurface,
        },
    },
    utils::{Clock, Logical, Monotonic, Point, Rectangle, SERIAL_COUNTER},
    wayland::{
        compositor::{CompositorClientState, CompositorState},
        output::OutputManagerState,
        selection::data_device::DataDeviceState,
        shell::xdg::{XdgShellState, decoration::XdgDecorationState},
        shm::ShmState,
        socket::ListeningSocketSource,
    },
};

use crate::{
    config::{KEY_REPEAT_DELAY, KEY_REPEAT_RATE},
    cursor,
    frame::Scene,
    hardware::Hardware,
};

pub struct Home {
    pub window: Window,
    screen: String,
    offset: Point<i32, Logical>,
}

pub struct Euphony {
    pub handle: LoopHandle<'static, Euphony>,
    pub signal: LoopSignal,
    pub display: DisplayHandle,
    pub socket: OsString,
    pub clock: Clock<Monotonic>,
    pub failed: bool,

    pub space: Space<Window>,
    pub arriving: Vec<Window>,
    pub homes: Vec<Home>,
    pub popups: PopupManager,
    pub cursor: CursorImageStatus,
    pub arrow: MemoryRenderBuffer,
    pub held_shortcuts: Vec<Keycode>,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub shm_state: ShmState,
    pub seat_state: SeatState<Euphony>,
    pub data_device_state: DataDeviceState,
    pub seat: Seat<Euphony>,
    _output_state: OutputManagerState,
    _decoration_state: XdgDecorationState,

    pub hardware: Option<Hardware>,
}

#[derive(Default)]
pub struct Visitor {
    pub compositor_state: CompositorClientState,
}

impl ClientData for Visitor {
    fn initialized(&self, _client: ClientId) {}
    fn disconnected(&self, _client: ClientId, _reason: DisconnectReason) {}
}

impl Euphony {
    pub fn new(
        event_loop: &EventLoop<'static, Self>,
        seat_name: &str,
    ) -> Result<Self, Box<dyn Error>> {
        let display = Display::<Self>::new()?;
        let dh = display.handle();
        let handle = event_loop.handle();

        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&dh, seat_name);
        seat.add_keyboard(Default::default(), KEY_REPEAT_DELAY, KEY_REPEAT_RATE)?;
        seat.add_pointer();

        let socket = listen(&handle, display)?;
        Ok(Self {
            handle,
            signal: event_loop.get_signal(),
            socket,
            clock: Clock::new(),
            failed: false,
            space: Space::default(),
            arriving: Vec::new(),
            homes: Vec::new(),
            popups: PopupManager::default(),
            cursor: CursorImageStatus::default_named(),
            arrow: cursor::arrow(),
            held_shortcuts: Vec::new(),
            compositor_state: CompositorState::new::<Self>(&dh),
            xdg_shell_state: XdgShellState::new::<Self>(&dh),
            shm_state: ShmState::new::<Self>(&dh, Vec::new()),
            data_device_state: DataDeviceState::new::<Self>(&dh),
            _output_state: OutputManagerState::new_with_xdg_output::<Self>(&dh),
            _decoration_state: XdgDecorationState::new::<Self>(&dh),
            seat_state,
            seat,
            display: dh,
            hardware: None,
        })
    }

    pub fn after_events(&mut self) {
        self.space.refresh();
        self.popups.cleanup();
        if let Err(error) = self.display.flush_clients() {
            eprintln!("cannot send to applications: {error}");
        }
    }

    pub fn launch(&self, command: &str) {
        let child = Command::new("sh")
            .arg("-c")
            .arg(format!("{command} &"))
            .env("WAYLAND_DISPLAY", &self.socket)
            .env("XDG_SESSION_TYPE", "wayland")
            .env("XDG_CURRENT_DESKTOP", "Euphony")
            .env_remove("DISPLAY")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status();
        if let Err(error) = child {
            eprintln!("cannot start {command}: {error}");
        }
    }

    pub fn pointer_location(&self) -> Point<f64, Logical> {
        self.seat
            .get_pointer()
            .map(|pointer| pointer.current_location())
            .unwrap_or_default()
    }

    pub fn scene(&self) -> Scene<'_> {
        Scene {
            space: &self.space,
            pointer: self.pointer_location(),
            cursor: &self.cursor,
            arrow: &self.arrow,
        }
    }

    pub fn surface_under(
        &self,
        at: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let (window, corner) = self.space.element_under(at)?;
        let (surface, offset) =
            window.surface_under(at - corner.to_f64(), WindowSurfaceType::ALL)?;
        Some((surface, (offset + corner).to_f64()))
    }

    pub fn window_of(&self, surface: &WlSurface) -> Option<Window> {
        self.space
            .elements()
            .chain(&self.arriving)
            .find(|window| owns(window, surface))
            .cloned()
    }

    pub fn focus(&mut self, window: Option<Window>) {
        for other in self.space.elements() {
            other.set_activated(Some(other) == window.as_ref());
        }
        if let Some(window) = &window {
            self.space.raise_element(window, true);
        }
        for toplevel in self.space.elements().filter_map(|other| other.toplevel()) {
            toplevel.send_pending_configure();
        }
        let surface = window.and_then(|window| {
            window
                .toplevel()
                .map(|toplevel| toplevel.wl_surface().clone())
        });
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, surface, SERIAL_COUNTER.next_serial());
        }
        self.redraw_all();
    }

    pub fn place(&mut self, window: Window) {
        let area = self
            .output_under_pointer()
            .and_then(|output| self.space.output_geometry(&output))
            .unwrap_or_default();
        self.space
            .map_element(window.clone(), centered(area, window.geometry()), true);
        self.fit_window(&window);
        self.focus(Some(window));
    }

    pub fn screen_of(&self, window: &Window) -> Option<Output> {
        let place = self.space.element_geometry(window)?;
        self.space
            .outputs()
            .filter_map(|output| {
                let shared = self.space.output_geometry(output)?.intersection(place)?;
                Some((i64::from(shared.size.w) * i64::from(shared.size.h), output))
            })
            .max_by_key(|(area, _)| *area)
            .map(|(_, output)| output.clone())
    }

    pub fn fit_window(&mut self, window: &Window) {
        let area = self
            .screen_of(window)
            .and_then(|output| self.space.output_geometry(&output));
        let (Some(area), Some(toplevel)) = (area, window.toplevel()) else {
            return;
        };
        let size = window.geometry().size;
        let maximized = toplevel.with_pending_state(|state| {
            let maximized = state.states.contains(xdg_toplevel::State::Maximized);
            if maximized {
                state.size = Some(area.size);
            } else if size.w > area.size.w || size.h > area.size.h {
                state.size = Some((size.w.min(area.size.w), size.h.min(area.size.h)).into());
            }
            maximized
        });
        toplevel.send_pending_configure();
        if maximized && self.space.element_location(window) != Some(area.loc) {
            self.space.relocate_element(window, area.loc);
        }
    }

    pub fn fit_all_windows(&mut self) {
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        for window in windows {
            self.fit_window(&window);
        }
    }

    pub fn output_under_pointer(&self) -> Option<Output> {
        self.space
            .output_under(self.pointer_location())
            .next()
            .or_else(|| self.space.outputs().next())
            .cloned()
    }

    pub fn apply_layout(&mut self, layout: &[(Output, Point<i32, Logical>)]) {
        let mut pointer = self.pointer_location();
        let mut moved = Vec::new();
        for (output, corner) in layout {
            let Some(before) = self.space.output_geometry(output) else {
                continue;
            };
            let shift = *corner - before.loc;
            if before.to_f64().contains(self.pointer_location()) {
                pointer += shift.to_f64();
            }
            for window in self.space.elements() {
                if self.screen_of(window).as_ref() == Some(output)
                    && let Some(place) = self.space.element_location(window)
                {
                    moved.push((window.clone(), place + shift));
                }
            }
        }
        for (output, corner) in layout {
            output.change_current_state(None, None, None, Some(*corner));
            self.space.map_output(output, *corner);
        }
        for (window, place) in moved {
            self.space.relocate_element(&window, place);
        }
        self.space.refresh();
        self.move_pointer(pointer, InputTime::now());
    }

    pub fn remove_output(&mut self, output: &Output) {
        if let Some(area) = self.space.output_geometry(output) {
            for window in self.space.elements() {
                if self.screen_of(window).as_ref() == Some(output)
                    && !self.homes.iter().any(|home| &home.window == window)
                    && let Some(place) = self.space.element_location(window)
                {
                    self.homes.push(Home {
                        window: window.clone(),
                        screen: output.name(),
                        offset: place - area.loc,
                    });
                }
            }
        }
        output.leave_all();
        self.space.unmap_output(output);
    }

    pub fn bring_windows_home(&mut self) {
        let corners: Vec<_> = self
            .space
            .outputs()
            .filter_map(|output| Some((output.name(), self.space.output_geometry(output)?.loc)))
            .collect();
        let space = &mut self.space;
        self.homes.retain(|home| {
            let Some((_, corner)) = corners.iter().find(|(name, _)| *name == home.screen) else {
                return true;
            };
            space.relocate_element(&home.window, *corner + home.offset);
            false
        });
        self.space.refresh();
    }

    pub fn rescue_lost_windows(&mut self) {
        if self.space.outputs().next().is_none() {
            return;
        }
        let lost: Vec<Window> = self
            .space
            .elements()
            .filter(|window| self.space.outputs_for_element(window).is_empty())
            .cloned()
            .collect();
        for window in lost {
            self.place(window);
        }
        let pointer = self.pointer_location();
        self.move_pointer(pointer, InputTime::now());
    }

    pub fn send_frames(&self, output: &Output) {
        let now = self.clock.now();
        for window in self.space.elements_for_output(output) {
            if self.screen_of(window).as_ref() == Some(output) {
                window.send_frame(output, now, None, |_, _| Some(output.clone()));
            }
        }
        if let CursorImageStatus::Surface(surface) = &self.cursor {
            smithay::desktop::utils::send_frames_surface_tree(
                surface,
                output,
                now,
                None,
                |_, _| Some(output.clone()),
            );
        }
    }

    pub fn redraw_all(&mut self) {
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        self.redraw(&outputs);
    }

    pub fn quit(&mut self) {
        self.signal.stop();
        self.signal.wakeup();
    }
}

pub fn owns(window: &Window, surface: &WlSurface) -> bool {
    window
        .toplevel()
        .is_some_and(|toplevel| toplevel.wl_surface() == surface)
}

pub fn visitor(client: &Client) -> &Visitor {
    client
        .get_data::<Visitor>()
        .expect("every client is accepted with visitor data")
}

fn centered(area: Rectangle<i32, Logical>, window: Rectangle<i32, Logical>) -> Point<i32, Logical> {
    let spare = area.size - window.size;
    area.loc + Point::from((spare.w.max(0) / 2, spare.h.max(0) / 2))
}

fn listen(
    handle: &LoopHandle<'static, Euphony>,
    display: Display<Euphony>,
) -> Result<OsString, Box<dyn Error>> {
    let source = ListeningSocketSource::new_auto()?;
    let socket = source.socket_name().to_os_string();
    handle.insert_source(source, |stream, _, state| {
        if let Err(error) = state
            .display
            .insert_client(stream, Arc::new(Visitor::default()))
        {
            eprintln!("cannot accept an application: {error}");
        }
    })?;
    handle.insert_source(
        Generic::new(display, Interest::READ, Mode::Level),
        |_, display, state| {
            unsafe { display.get_mut().dispatch_clients(state)? };
            Ok(PostAction::Continue)
        },
    )?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_windows_open_in_the_middle_of_their_screen() {
        let screen = Rectangle::new((1920, 0).into(), (1920, 1080).into());
        let window = Rectangle::from_size((800, 600).into());
        assert_eq!(centered(screen, window), (2480, 240).into());
    }

    #[test]
    fn windows_larger_than_the_screen_start_at_its_corner() {
        let screen = Rectangle::new((1920, 0).into(), (1920, 1080).into());
        let window = Rectangle::from_size((3000, 2000).into());
        assert_eq!(centered(screen, window), (1920, 0).into());
    }
}
