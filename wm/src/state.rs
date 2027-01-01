use std::{
    error::Error,
    ffi::OsString,
    os::fd::RawFd,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use smithay::{
    backend::{
        input::InputTime,
        renderer::element::{Id, memory::MemoryRenderBuffer},
    },
    desktop::{PopupManager, Space, Window, layer_map_for_output, utils::send_frames_surface_tree},
    input::{
        Seat, SeatState,
        keyboard::{Keycode, XkbConfig},
        pointer::CursorImageStatus,
    },
    output::Output,
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction, RegistrationToken,
            generic::Generic,
            timer::{TimeoutAction, Timer},
        },
        rustix::net::sockopt::socket_peercred,
        wayland_protocols::xdg::shell::server::xdg_toplevel::{State, WmCapabilities},
        wayland_server::{
            Client, Display, DisplayHandle, Resource,
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::wl_surface::WlSurface,
        },
    },
    utils::{Clock, IsAlive, Logical, Monotonic, Point, Rectangle, SERIAL_COUNTER},
    wayland::{
        alpha_modifier::AlphaModifierState,
        background_effect::BackgroundEffectState,
        compositor::{CompositorClientState, CompositorState},
        dmabuf::DmabufState,
        foreign_toplevel_list::ForeignToplevelListState,
        image_capture_source::{OutputCaptureSourceState, ToplevelCaptureSourceState},
        image_copy_capture::{ImageCopyCaptureState, Session},
        output::OutputManagerState,
        pointer_constraints::PointerConstraintsState,
        relative_pointer::RelativePointerManagerState,
        selection::{data_device::DataDeviceState, primary_selection::PrimarySelectionState},
        shell::wlr_layer::WlrLayerShellState,
        shell::xdg::{XdgShellState, decoration::XdgDecorationState},
        shm::ShmState,
        single_pixel_buffer::SinglePixelBufferState,
        socket::ListeningSocketSource,
        viewporter::ViewporterState,
        xwayland_shell::XWaylandShellState,
    },
    xwayland::XWaylandClientData,
};

use euphony_ui::{
    material, places,
    settings::{self, Choices},
    shortcuts::{self, Held, Shortcuts},
    style::{self, Style},
    vitals::is_plugged,
    wallpaper,
};

use crate::{
    anchor::Anchor,
    carry::Carries,
    choices,
    clients::{ask_size, change_state, keep_whole, surface_of, tell, unanswered_size},
    config::{DRIVER_RECORD, KEY_OPTIONS, TYPING_PAUSE, UNTRUSTED_CLIENTS},
    cursor,
    desks::Desks,
    doors::Doors,
    drag::Resizing,
    film::{Film, Stock},
    focus::KeyFocus,
    frame::Scene,
    guard::Guard,
    hardware::Hardware,
    idle::Idle,
    inlay,
    lock::Lock,
    login::{Login, Purpose},
    looks::Looks,
    motion::Motions,
    night::Night,
    panels::{ABOVE, BELOW},
    previews::Photo,
    rank::{sacrifice, step_down},
    remote::{Remote, Watchers},
    settings::Settings,
    snap::Preview,
    sprites::Gallery,
    stars::Stars,
    sway::Sway,
    switcher::{Parallax, Recent},
    themes::Themes,
    titles::{Hit, Titles, below_title},
    trust::{is_ours, learn_own_programs},
    wallpaper::Wall,
    windows::shift_memory,
    x11::X11,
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
    pub motions: Motions,
    pub resizing: Option<Resizing>,
    pub preview: Option<Preview>,
    pub desks: Desks,
    pub active_screen: Option<Output>,
    pub recent: Recent,
    pub parallax: Option<Parallax>,
    pub shade: Id,
    pub stars: Stars,
    pub gallery: Gallery,
    pub x11: X11,
    pub guard: Guard,
    pub lock: Lock,
    pub login: Option<Login>,
    pub dressing: Option<RegistrationToken>,
    pub idle: Idle,
    pub anchor: Anchor,
    pub night: Night,
    pub xwayland_shell_state: XWaylandShellState,
    pub themes: Themes,
    pub wall: Wall,
    pub mantle: Wall,
    pub sway: Sway,
    pub style: Style,
    pub choices: Choices,
    pub shortcuts: Shortcuts,
    pub learner: Option<RawFd>,
    pub cycle_held: Held,
    pub plugged: bool,
    pub looks: Looks,
    pub doors: Doors,
    pub titles: Titles,
    pub settings: Option<Settings>,
    pub focused: Option<Window>,
    pub launching: Option<Instant>,
    pub super_alone: bool,
    pub photos: Vec<Photo>,
    pub film: Option<Film>,
    pub used_stock: Option<Stock>,
    pub capture_sessions: Vec<Session>,
    pub watchers: Watchers,
    pub popups: PopupManager,
    pub cursor: CursorImageStatus,
    pub arrow: MemoryRenderBuffer,
    pub carries: Carries,
    pub held_shortcuts: Vec<Keycode>,
    pub repeating: Option<RegistrationToken>,
    pub typed: Option<(Instant, Window)>,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub layer_shell_state: WlrLayerShellState,
    pub window_list: ForeignToplevelListState,
    pub capture_sources: ToplevelCaptureSourceState,
    pub screen_sources: OutputCaptureSourceState,
    pub captures: ImageCopyCaptureState,
    _viewporter: ViewporterState,
    _single_pixels: SinglePixelBufferState,
    _alpha: AlphaModifierState,
    _glass: BackgroundEffectState,
    _remote: Remote,
    pub shm_state: ShmState,
    pub seat_state: SeatState<Euphony>,
    pub dmabuf_state: DmabufState,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    pub seat: Seat<Euphony>,
    _output_state: OutputManagerState,
    _decoration_state: XdgDecorationState,
    _pointer_holds: PointerConstraintsState,
    _pointer_turns: RelativePointerManagerState,

    pub hardware: Option<Hardware>,
}

static STRANGERS: AtomicUsize = AtomicUsize::new(0);
static STRANGERS_REFUSED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub struct Visitor {
    trusted: bool,
    locker: bool,
    stranger: bool,
    pub compositor_state: CompositorClientState,
}

impl Visitor {
    pub fn locker() -> Self {
        Self {
            locker: true,
            ..Self::default()
        }
    }
}

impl ClientData for Visitor {
    fn initialized(&self, _client: ClientId) {}
    fn disconnected(&self, _client: ClientId, _reason: DisconnectReason) {
        if self.stranger {
            STRANGERS.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Euphony {
    pub fn new(
        event_loop: &EventLoop<'static, Self>,
        seat_name: &str,
        purpose: Purpose,
    ) -> Result<Self, Box<dyn Error>> {
        learn_own_programs();
        let display = Display::<Self>::new()?;
        let dh = display.handle();
        let handle = event_loop.handle();

        let mut seat_state = SeatState::new();
        let mut seat = seat_state.new_wl_seat(&dh, seat_name);
        let keys = XkbConfig {
            layout: "us",
            options: Some(KEY_OPTIONS.into()),
            ..Default::default()
        };
        let choices = settings::load();
        let (delay, rate) = (choices.repeat_delay as i32, choices.repeat_rate as i32);
        seat.add_keyboard(keys, delay, rate)?;
        seat.add_pointer();

        let socket = listen(&handle, display)?;
        let remote = Remote::listen(&handle, &socket)?;
        let desktop = purpose == Purpose::Desktop;
        let x11 = if desktop {
            X11::new(&handle)
        } else {
            X11::absent()
        };
        material::welcome(Some(if desktop {
            material::Place::Windows
        } else {
            material::Place::Lock
        }));
        let themes = Themes::new();
        let mut wall = Wall::listen(&handle, wallpaper::place, |state| &mut state.wall);
        wall.look();
        let mantle = Wall::listen(&handle, wallpaper::lock_own, |state| &mut state.mantle);
        let style = style::wear();
        let mut titles = Titles::default();
        if style.font.is_some() {
            titles.write_with(style.font.as_ref());
        }
        if let Err(error) = choices::watch(&handle, purpose) {
            log!("theme and settings changes need a restart: {error}");
        }
        Ok(Self {
            handle,
            signal: event_loop.get_signal(),
            socket,
            clock: Clock::new(),
            failed: false,
            space: Space::default(),
            arriving: Vec::new(),
            homes: Vec::new(),
            motions: Motions::default(),
            resizing: None,
            preview: None,
            desks: Desks::default(),
            active_screen: None,
            recent: Recent::default(),
            parallax: None,
            shade: Id::new(),
            stars: Stars::default(),
            themes,
            wall,
            mantle,
            sway: Sway::default(),
            style,
            choices,
            shortcuts: shortcuts::load().0,
            learner: None,
            cycle_held: Held::default(),
            plugged: is_plugged(),
            gallery: Gallery::default(),
            x11,
            xwayland_shell_state: XWaylandShellState::new::<Self>(&dh),
            guard: Guard::default(),
            lock: if desktop {
                Lock::new(&dh)
            } else {
                Lock::shut(&dh)
            },
            login: (!desktop).then(Login::new),
            dressing: None,
            idle: Idle::new(&dh),
            anchor: Anchor::default(),
            night: Night::default(),
            looks: Looks::default(),
            doors: Doors::default(),
            titles,
            settings: desktop.then(Settings::prepare).and_then(|made| {
                made.inspect_err(|error| {
                    log!("applications keep their own buttons: {error}");
                })
                .ok()
            }),
            focused: None,
            launching: None,
            super_alone: false,
            photos: Vec::new(),
            film: None,
            used_stock: None,
            capture_sessions: Vec::new(),
            watchers: Watchers::default(),
            popups: PopupManager::default(),
            cursor: if desktop {
                CursorImageStatus::default_named()
            } else {
                CursorImageStatus::Hidden
            },
            arrow: cursor::arrow(),
            carries: Carries::default(),
            held_shortcuts: Vec::new(),
            repeating: None,
            typed: None,
            compositor_state: CompositorState::new::<Self>(&dh),
            layer_shell_state: WlrLayerShellState::new_with_filter::<Self, _>(&dh, is_trusted),
            window_list: ForeignToplevelListState::new_with_filter::<Self>(&dh, is_trusted),
            capture_sources: ToplevelCaptureSourceState::new_with_filter::<Self, _>(
                &dh, is_trusted,
            ),
            screen_sources: OutputCaptureSourceState::new_with_filter::<Self, _>(&dh, is_trusted),
            captures: ImageCopyCaptureState::new_with_filter::<Self, _>(&dh, is_trusted),
            _viewporter: ViewporterState::new::<Self>(&dh),
            _single_pixels: SinglePixelBufferState::new::<Self>(&dh),
            _alpha: AlphaModifierState::new::<Self>(&dh),
            _glass: BackgroundEffectState::new::<Self>(&dh),
            _remote: remote,
            xdg_shell_state: XdgShellState::new_with_capabilities::<Self>(
                &dh,
                [
                    WmCapabilities::Minimize,
                    WmCapabilities::Maximize,
                    WmCapabilities::Fullscreen,
                ],
            ),
            shm_state: ShmState::new::<Self>(&dh, Vec::new()),
            dmabuf_state: DmabufState::new(),
            data_device_state: DataDeviceState::new::<Self>(&dh),
            primary_selection_state: PrimarySelectionState::new::<Self>(&dh),
            _output_state: OutputManagerState::new_with_xdg_output::<Self>(&dh),
            _decoration_state: XdgDecorationState::new::<Self>(&dh),
            _pointer_holds: PointerConstraintsState::new::<Self>(&dh),
            _pointer_turns: RelativePointerManagerState::new::<Self>(&dh),
            seat_state,
            seat,
            display: dh,
            hardware: None,
        })
    }

    pub fn after_events(&mut self) {
        self.space.refresh();
        self.popups.cleanup();
        self.place_x11_windows();
        self.choose_x11_screen();
        self.settle_hold();
        self.keep_locked();
        self.finish_login();
        self.anchor_memory();
        self.develop_photos();
        self.go_on_filming();
        if self.night.is_dark() {
            self.darken_screens();
        }
        if self.night.has_just_fallen() && self.choices.lock_when_off {
            self.lock_screen();
        }
        self.inform_watchers();
        if let Err(error) = self.display.flush_clients() {
            log!("cannot send to applications: {error}");
        }
    }

    pub fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .env("WAYLAND_DISPLAY", &self.socket)
            .env("XDG_SESSION_TYPE", "wayland")
            .env("XDG_CURRENT_DESKTOP", "Euphony")
            .env_remove("DISPLAY")
            .env_remove(DRIVER_RECORD)
            .envs(self.x11.display().map(|display| ("DISPLAY", display)))
            .envs(
                self.settings
                    .iter()
                    .map(|settings| ("DCONF_PROFILE", &settings.profile)),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        step_down(&mut command);
        command
    }

    pub fn launch(&self, command: &str) {
        self.launch_with(&format!("{command} &"), &[]);
    }

    pub fn launch_with(&self, command: &str, words: &[&str]) {
        let mut shell = self.command("sh");
        sacrifice(&mut shell);
        match shell.args(["-c", command]).args(words).spawn() {
            Ok(mut child) => drop(thread::spawn(move || child.wait())),
            Err(error) => log!("cannot start {command}: {error}"),
        }
    }

    pub fn pointer_location(&self) -> Point<f64, Logical> {
        self.seat
            .get_pointer()
            .map(|pointer| pointer.current_location())
            .unwrap_or_default()
    }

    pub fn advance_motions(&mut self) {
        let space = &self.space;
        let now = self.clock.now().into();
        self.motions
            .advance(now, |window| space.element_geometry(window));
        self.desks.advance(now);
        self.advance_preview();
        self.advance_stars();
        self.advance_parallax();
        self.doors.advance(now);
        self.carries.advance(now);
        self.advance_theme();
        self.advance_wallpaper();
        self.titles.advance(now);
        self.advance_lock();
        self.advance_login();
        self.advance_sway();
        self.night.advance(now);
    }

    pub fn animating(&self) -> bool {
        !self.motions.is_empty()
            || self.lock.moving()
            || self.login.as_ref().is_some_and(Login::moving)
            || self.night.moving()
            || self.desks.sliding()
            || self.preview_moving()
            || self.stars.moving()
            || self.carries.moving()
            || self.titles.moving()
            || self.doors.moving()
            || self.themes.moving()
            || self.wall.moving()
            || self.mantle.moving()
            || self.sway.moving()
            || self.parallax.as_ref().is_some_and(Parallax::moving)
    }

    pub fn active_window(&self) -> Option<Window> {
        self.focused.clone().filter(|window| window.alive())
    }

    pub fn scene(&self) -> Scene<'_> {
        Scene {
            space: &self.space,
            pointer: self.pointer_location(),
            cursor: &self.cursor,
            arrow: &self.arrow,
            carries: &self.carries,
            motions: &self.motions,
            desks: &self.desks,
            preview: self.preview.as_ref(),
            stars: &self.stars,
            gallery: &self.gallery,
            wall: &self.wall,
            mantle: &self.mantle,
            sway: &self.sway,
            menus: &self.x11.menus,
            looks: &self.looks,
            doors: &self.doors,
            titles: &self.titles,
            parallax: self.parallax.as_ref(),
            shade: &self.shade,
            lock: &self.lock,
            night: &self.night,
            login: self.login.as_ref(),
            filmed: false,
        }
    }

    pub fn surface_under(
        &self,
        at: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        if self.lock.is_on() {
            return self.lock_under(at);
        }
        self.panel_under(at, ABOVE)
            .or_else(|| self.x11.menu_under(at))
            .or_else(|| match self.window_under(at) {
                Some((_, Hit::Content(surface, corner))) => Some((surface, corner)),
                Some(_) => None,
                None => self.panel_under(at, BELOW),
            })
    }

    pub fn every_window(&self) -> impl Iterator<Item = Window> {
        self.space
            .elements()
            .chain(&self.arriving)
            .chain(self.desks.parked())
            .chain(self.stars.hidden())
            .cloned()
    }

    pub fn window_of(&self, surface: &WlSurface) -> Option<Window> {
        self.every_window().find(|window| owns(window, surface))
    }

    pub fn focus(&mut self, window: Option<Window>) {
        if let Some(window) = &window {
            self.recent.used(window);
            self.active_screen = self.screen_of(window).or(self.active_screen.take());
        }
        for other in self.space.elements() {
            other.set_activated(Some(other) == window.as_ref());
        }
        if let Some(window) = &window {
            self.space.raise_element(window, true);
            self.raise_x11(&window.clone());
        }
        for other in self.space.elements() {
            tell(other);
        }
        self.focused = window;
        self.refresh_titles();
        self.refresh_keyboard();
        self.redraw_all();
    }

    pub fn refresh_keyboard(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let target = if self.lock.is_on() {
            self.lock_target().map(KeyFocus::Surface)
        } else {
            self.commanding_panel()
                .map(KeyFocus::Surface)
                .or_else(|| KeyFocus::of(&self.active_window()?))
        };
        if keyboard.current_focus() != target {
            keyboard.set_focus(self, target, SERIAL_COUNTER.next_serial());
        }
    }

    pub fn refresh_pointer(&mut self) {
        let pointer = self.pointer_location();
        self.move_pointer(pointer, InputTime::now());
    }

    pub fn place(&mut self, window: Window) {
        self.put_down(&window, true);
        self.focus(Some(window));
    }

    pub fn arrive(&mut self, window: Window) {
        let Some(typed) = self.typing_beside(&window) else {
            self.place(window);
            return;
        };
        self.put_down(&window, false);
        self.space.raise_element(&typed, false);
        self.raise_x11(&typed);
        tell(&window);
        self.redraw_all();
        let timer = Timer::from_duration(self.quiet_left());
        let waiting = self.handle.insert_source(timer, move |_, _, state| {
            let left = state.quiet_left();
            if !left.is_zero() {
                return TimeoutAction::ToDuration(left);
            }
            let shown = state.space.elements().any(|other| other == &window);
            if shown && state.active_window().as_ref() == Some(&typed) {
                state.focus(Some(window.clone()));
            }
            TimeoutAction::Drop
        });
        if let Err(error) = waiting {
            log!("cannot wait for typing to pause: {error}");
        }
    }

    fn typing_beside(&self, arriving: &Window) -> Option<Window> {
        let (when, typed) = self.typed.as_ref()?;
        let client = |window: &Window| surface_of(window)?.client();
        let theirs = client(arriving);
        let busy = when.elapsed() < TYPING_PAUSE
            && self.active_window().as_ref() == Some(typed)
            && client(typed) != theirs
            && !theirs.is_some_and(|client| is_trusted(&client));
        busy.then(|| typed.clone())
    }

    fn quiet_left(&self) -> Duration {
        self.typed.as_ref().map_or(Duration::ZERO, |(when, _)| {
            TYPING_PAUSE.saturating_sub(when.elapsed())
        })
    }

    fn put_down(&mut self, window: &Window, activate: bool) {
        let area = self
            .active_output()
            .and_then(|output| self.work_area(&output))
            .unwrap_or_default();
        self.choose_buttons(window);
        if self.wants_whole_screen(window) {
            keep_whole(window, true);
            change_state(window, State::Fullscreen, true);
        }
        let area = below_title(area, window);
        self.space
            .map_element(window.clone(), centered(area, window.geometry()), activate);
        self.fit_window(window);
        self.list_window(window);
        self.open_door(window);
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
        let Some(output) = self.screen_of(window) else {
            return;
        };
        let Some(room) = self.work_area(&output) else {
            return;
        };
        let room = below_title(room, window);
        let goal = self.arranged_place(window, &output);
        let size = window.geometry().size;
        let settled = unanswered_size(window).is_none();
        if let Some(goal) = goal {
            ask_size(window, goal.size);
        } else if settled && (size.w > room.size.w || size.h > room.size.h) {
            let smaller = (size.w.min(room.size.w), size.h.min(room.size.h));
            ask_size(window, smaller.into());
        }
        tell(window);
        if let Some(goal) = goal
            && self.space.element_location(window) != Some(goal.loc)
        {
            self.space.relocate_element(window, goal.loc);
        }
    }

    pub fn fit_all_windows(&mut self) {
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        for window in windows {
            self.fit_window(&window);
        }
    }

    pub fn active_output(&self) -> Option<Output> {
        self.active_screen
            .clone()
            .filter(|output| self.space.outputs().any(|other| other == output))
            .or_else(|| self.output_under_pointer())
    }

    pub fn main_output(&self) -> Option<Output> {
        let outputs: Vec<_> = self.space.outputs().collect();
        let names: Vec<_> = outputs.iter().map(|output| output.name()).collect();
        let main = places::main_screen(self.choices.main_screen.as_deref(), &names)?;
        outputs.get(main).map(|output| (*output).clone())
    }

    pub fn output_under_pointer(&self) -> Option<Output> {
        self.space
            .output_under(self.pointer_location())
            .next()
            .or_else(|| self.space.outputs().next())
            .cloned()
    }

    pub fn apply_layout(&mut self, layout: &[(Output, Point<i32, Logical>)]) {
        self.motions.clear();
        let mut pointer = self.pointer_location();
        let mut moved = Vec::new();
        let mut shifts = Vec::new();
        for (output, corner) in layout {
            let Some(before) = self.space.output_geometry(output) else {
                continue;
            };
            let shift = *corner - before.loc;
            shifts.push((before, shift));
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
        for window in self.every_window() {
            shift_memory(&window, &shifts);
        }
        for (output, corner) in layout {
            output.change_current_state(None, None, None, Some(*corner));
            self.space.map_output(output, *corner);
        }
        for (window, place) in moved {
            self.space.relocate_element(&window, place);
        }
        self.arrange_panels();
        self.fit_lock();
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
        self.screen_lost(output);
        self.close_panels(output);
        output.leave_all();
        self.space.unmap_output(output);
    }

    pub fn bring_windows_home(&mut self) {
        let corners: Vec<_> = self
            .space
            .outputs()
            .filter_map(|output| Some((output.name(), self.space.output_geometry(output)?.loc)))
            .collect();
        let (space, desks) = (&mut self.space, &mut self.desks);
        self.homes.retain(|home| {
            let Some((_, corner)) = corners.iter().find(|(name, _)| *name == home.screen) else {
                return true;
            };
            let place = *corner + home.offset;
            if desks.forget(&home.window) {
                space.map_element(home.window.clone(), place, false);
            } else {
                space.relocate_element(&home.window, place);
            }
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

    pub fn send_frames(&mut self, output: &Output) {
        self.count_covered(output);
        let now = self.clock.now();
        if let Some(surface) = self.lock.surface_on(output) {
            send_frames_surface_tree(surface, output, now, None, |_, _| Some(output.clone()));
        }
        if self.lock.hides_everything() {
            return;
        }
        for window in self.space.elements_for_output(output) {
            if self.screen_of(window).as_ref() == Some(output) {
                window.send_frame(output, now, None, |_, _| Some(output.clone()));
                for (inlay, _) in inlay::surfaces(window) {
                    send_frames_surface_tree(&inlay, output, now, None, |_, _| {
                        Some(output.clone())
                    });
                }
            }
        }
        let shown = self
            .parallax
            .as_ref()
            .filter(|parallax| parallax.output == *output);
        for window in shown.into_iter().flat_map(Parallax::windows) {
            if self.space.element_location(window).is_none() {
                window.send_frame(output, now, None, |_, _| Some(output.clone()));
            }
        }
        for menu in &self.x11.menus {
            if let Some(surface) = menu.wl_surface() {
                send_frames_surface_tree(&surface, output, now, None, |_, _| Some(output.clone()));
            }
        }
        for panel in layer_map_for_output(output).layers() {
            panel.send_frame(output, now, None, |_, _| Some(output.clone()));
        }
        for carry in self.carries.iter().filter(|carry| carry.icon.alive()) {
            send_frames_surface_tree(&carry.icon, output, now, None, |_, _| Some(output.clone()));
        }
        if let CursorImageStatus::Surface(surface) = &self.cursor {
            send_frames_surface_tree(surface, output, now, None, |_, _| Some(output.clone()));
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

pub fn is_trusted(client: &Client) -> bool {
    client
        .get_data::<Visitor>()
        .is_some_and(|visitor| visitor.trusted)
}

pub fn is_locker(client: &Client) -> bool {
    client
        .get_data::<Visitor>()
        .is_some_and(|visitor| visitor.locker)
}

pub fn owns(window: &Window, surface: &WlSurface) -> bool {
    surface_of(window).as_ref() == Some(surface)
}

pub fn surfaces_of(client: &Client) -> &CompositorClientState {
    client
        .get_data::<XWaylandClientData>()
        .map(|xwayland| &xwayland.compositor_state)
        .or_else(|| {
            let visitor = client.get_data::<Visitor>()?;
            Some(&visitor.compositor_state)
        })
        .expect("every client is accepted with its own data")
}

pub fn centered(
    area: Rectangle<i32, Logical>,
    window: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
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
        let trusted = socket_peercred(&stream).is_ok_and(|peer| is_ours(peer.pid.as_raw_pid()));
        if !trusted && STRANGERS.load(Ordering::Relaxed) >= UNTRUSTED_CLIENTS {
            if !STRANGERS_REFUSED.swap(true, Ordering::Relaxed) {
                log!("refused an application, too many are connected");
            }
            return;
        }
        let visitor = Visitor {
            trusted,
            stranger: !trusted,
            ..Visitor::default()
        };
        match state.display.insert_client(stream, Arc::new(visitor)) {
            Ok(_) if !trusted => {
                STRANGERS.fetch_add(1, Ordering::Relaxed);
            }
            Ok(_) => {}
            Err(error) => log!("cannot accept an application: {error}"),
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
