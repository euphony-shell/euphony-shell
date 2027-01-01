use std::{
    error::Error,
    fs::{self, File},
    io::{self, Write},
    os::{
        fd::{AsFd, AsRawFd, OwnedFd},
        unix::net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    process::Stdio,
    sync::Mutex,
    time::{Duration, Instant},
};

use smithay::{
    desktop::{Window, WindowSurfaceType, utils::under_from_surface_tree},
    output::Output,
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, Mode, PostAction, RegistrationToken,
            generic::Generic,
            timer::{TimeoutAction, Timer},
        },
        rustix::{
            io::{FdFlags, fcntl_setfd},
            process::{Signal, pidfd_send_signal},
        },
        wayland_protocols::xdg::shell::server::xdg_toplevel::{ResizeEdge, State},
        wayland_server::{Client, protocol::wl_surface::WlSurface},
    },
    utils::{Logical, Point, Rectangle, Size},
    wayland::{
        selection::{
            SelectionTarget,
            data_device::{
                clear_data_device_selection, current_data_device_selection_userdata,
                request_data_device_client_selection, set_data_device_selection,
            },
            primary_selection::{
                clear_primary_selection, current_primary_selection_userdata,
                request_primary_client_selection, set_primary_selection,
            },
        },
        xwayland_shell::{XWaylandShellHandler, XWaylandShellState},
    },
    xwayland::{
        X11Surface, X11Wm, XWayland, XWaylandClientData, XWaylandEvent, XwmHandler,
        xwm::{Reorder, ResizeEdge as X11Edge, WmWindowProperty, WmWindowType, XwmId},
    },
};

use crate::{
    clients::{
        ask_size, asked_size, is_always_whole, is_filled, is_fullscreen, keep_whole, x11_of,
    },
    clip::{self, Clip},
    config::{X11_FAILURES, X11_REST, X11_SHORT_LIFE, X11_START},
    cursor,
    drag::{Drag, Edges},
    focus::KeyFocus,
    inlay,
    snap::snapped,
    state::Euphony,
};

const DISPLAYS: u32 = 33;

pub struct X11 {
    door: Option<Door>,
    session: Option<RegistrationToken>,
    pub events: Option<RegistrationToken>,
    server: Option<Client>,
    started: Option<Instant>,
    failures: u32,
    resting: Option<RegistrationToken>,
    wm: Option<X11Wm>,
    main_screen: Option<Output>,
    pub menus: Vec<X11Surface>,
}

struct Door {
    number: u32,
    listener: UnixListener,
}

fn lock_path(number: u32) -> PathBuf {
    format!("/tmp/.X{number}-lock").into()
}

fn socket_path(number: u32) -> PathBuf {
    format!("/tmp/.X11-unix/X{number}").into()
}

fn owner_is_gone(number: u32) -> bool {
    let owner = fs::read_to_string(lock_path(number))
        .ok()
        .and_then(|owner| owner.trim().parse::<u32>().ok());
    owner.is_some_and(|owner| !PathBuf::from(format!("/proc/{owner}")).exists())
}

impl Door {
    fn build() -> io::Result<Self> {
        for number in 0..DISPLAYS {
            let abandoned = owner_is_gone(number);
            if lock_path(number).exists() && !abandoned
                || UnixStream::connect(socket_path(number)).is_ok()
            {
                continue;
            }
            if abandoned {
                let _ = fs::remove_file(lock_path(number));
            }
            let Ok(mut lock) = File::create_new(lock_path(number)) else {
                continue;
            };
            writeln!(lock, "{:>10}", std::process::id())?;
            let _ = fs::remove_file(socket_path(number));
            match UnixListener::bind(socket_path(number)) {
                Ok(listener) => return Ok(Self { number, listener }),
                Err(_) => {
                    let _ = fs::remove_file(lock_path(number));
                }
            }
        }
        Err(io::Error::other("every X11 display is taken"))
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = fs::remove_file(socket_path(self.number));
        let _ = fs::remove_file(lock_path(self.number));
    }
}

impl X11 {
    pub fn new(handle: &LoopHandle<'static, Euphony>) -> Self {
        let door = Door::build()
            .inspect_err(|error| eprintln!("X11 applications cannot open: {error}"))
            .ok();
        let x11 = Self {
            door,
            ..Self::absent()
        };
        x11.wait(handle);
        x11
    }

    pub fn absent() -> Self {
        Self {
            door: None,
            session: None,
            events: None,
            server: None,
            started: None,
            failures: 0,
            resting: None,
            wm: None,
            main_screen: None,
            menus: Vec::new(),
        }
    }

    pub fn display(&self) -> Option<String> {
        self.door.as_ref().map(|door| format!(":{}", door.number))
    }

    pub fn is_running(&self) -> bool {
        self.wm.is_some()
    }

    fn wait(&self, handle: &LoopHandle<'static, Euphony>) {
        let Some(door) = &self.door else {
            return;
        };
        let knock = door.listener.try_clone().map_err(Into::into);
        let waiting = knock.and_then(|listener| {
            handle
                .insert_source(
                    Generic::new(listener, Interest::READ, Mode::Level),
                    |_, _, state| {
                        if let Err(error) = state.start_x11() {
                            eprintln!("cannot start Xwayland: {error}");
                            state.x11.door = None;
                        }
                        Ok(PostAction::Remove)
                    },
                )
                .map_err(|error| Box::<dyn Error>::from(error.to_string()))
        });
        if let Err(error) = waiting {
            eprintln!("X11 applications cannot open: {error}");
        }
    }

    pub fn wm(&mut self) -> Option<&mut X11Wm> {
        self.wm.as_mut()
    }

    pub fn menu_under(&self, at: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        self.menus.iter().rev().find_map(|menu| {
            let corner = menu.last_configure().loc;
            let surface = menu.wl_surface()?;
            let (surface, corner) =
                under_from_surface_tree(&surface, at, corner, WindowSurfaceType::ALL)?;
            Some((surface, corner.to_f64()))
        })
    }
}

#[derive(Default)]
struct EarlyWish(Mutex<Option<Rectangle<i32, Logical>>>);

fn early_wish(surface: &X11Surface) -> &Mutex<Option<Rectangle<i32, Logical>>> {
    let wish = surface
        .user_data()
        .get_or_insert_threadsafe(EarlyWish::default);
    &wish.0
}

fn is_note(surface: &X11Surface) -> bool {
    match surface.window_type() {
        Some(WmWindowType::Notification) => true,
        Some(WmWindowType::Utility) => surface.is_decorated(),
        _ => false,
    }
}

fn visitors(table: &str, path: &str) -> usize {
    const CONNECTED: &str = "03";
    table
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .filter(|fields| fields.last() == Some(&path) && fields.get(5) == Some(&CONNECTED))
        .count()
}

impl Euphony {
    pub fn rest_x11_soon(&mut self) {
        if self.x11.resting.is_some() {
            return;
        }
        let timer = Timer::from_duration(X11_REST);
        self.x11.resting = self
            .handle
            .insert_source(timer, |_, _, state| {
                if state.x11_is_wanted() || !state.end_unused_server() {
                    TimeoutAction::ToDuration(X11_REST)
                } else {
                    state.x11.resting = None;
                    state.stop_x11();
                    TimeoutAction::Drop
                }
            })
            .ok();
    }

    fn end_unused_server(&self) -> bool {
        if !self.x11.is_running() {
            return true;
        }
        let signal = |signal| {
            let data = self.x11.server.as_ref()?.get_data::<XWaylandClientData>()?;
            pidfd_send_signal(data.pidfd()?, signal).ok()
        };
        if signal(Signal::STOP).is_none() {
            return true;
        }
        let unused = !self.x11_is_wanted();
        signal(if unused { Signal::KILL } else { Signal::CONT });
        unused
    }

    fn stop_x11(&mut self) {
        match self.x11.session.take() {
            Some(session) if self.x11.is_running() => self.handle.remove(session),
            session => {
                self.x11.session = session;
                self.end_x11();
            }
        }
    }

    fn x11_is_wanted(&self) -> bool {
        if !self.x11.is_running() {
            return self
                .x11
                .started
                .is_some_and(|started| started.elapsed() < X11_START);
        }
        if self.every_window().any(|window| window.is_x11()) || !self.x11.menus.is_empty() {
            return true;
        }
        let Some(door) = &self.x11.door else {
            return false;
        };
        let path = socket_path(door.number);
        fs::read_to_string("/proc/net/unix")
            .is_ok_and(|table| visitors(&table, &path.to_string_lossy()) > 0)
    }

    fn start_x11(&mut self) -> Result<(), Box<dyn Error>> {
        let Some(door) = &self.x11.door else {
            return Ok(());
        };
        let listener = door.listener.as_raw_fd().to_string();
        fcntl_setfd(&door.listener, FdFlags::empty())?;
        let spawned = XWayland::spawn(
            &self.display,
            None,
            std::iter::empty::<(String, String)>(),
            ["-listenfd", &listener],
            false,
            Stdio::null(),
            Stdio::null(),
            |_| (),
        );
        fcntl_setfd(&door.listener, FdFlags::CLOEXEC)?;
        let (server, client) = spawned?;
        self.x11.started = Some(Instant::now());
        let own = client.clone();
        let token = self
            .handle
            .insert_source(server, move |event, _, state| {
                let ready = match event {
                    XWaylandEvent::Ready { x11_socket, .. } => {
                        state.manage_x11(x11_socket, client.clone())
                    }
                    XWaylandEvent::Error => Err("it stopped while starting".into()),
                };
                if let Err(error) = ready {
                    eprintln!("cannot manage X11 windows: {error}");
                }
            })
            .map_err(|error| error.to_string())?;
        self.x11.session = Some(token);
        self.x11.server = Some(own);
        self.rest_x11_soon();
        Ok(())
    }

    fn manage_x11(&mut self, socket: UnixStream, client: Client) -> Result<(), Box<dyn Error>> {
        let mut events = EventLoop::<Self>::try_new()?;
        let mut wm = X11Wm::start_wm::<Self>(events.handle(), &self.display, socket, client)?;
        let (pixels, (width, height)) = cursor::pixels();
        let size = Size::from((width as u16, height as u16));
        wm.set_cursor(&pixels, size, Point::from((0, 0)))?;
        let waiting = events.as_fd().try_clone_to_owned()?;
        let listen = move |_, _: &mut _, state: &mut Self| {
            if let Err(error) = events.dispatch(Some(Duration::ZERO), state) {
                eprintln!("X11 windows are no longer managed: {error}");
                state.end_x11();
            }
            Ok(PostAction::Continue)
        };
        let source = Generic::new(waiting, Interest::READ, Mode::Level);
        let token = self.handle.insert_source(source, listen);
        self.x11.events = Some(token.map_err(|error| error.to_string())?);
        self.x11.wm = Some(wm);
        Ok(())
    }

    fn end_x11(&mut self) {
        self.x11.wm = None;
        self.x11.server = None;
        self.x11.main_screen = None;
        self.x11.menus.clear();
        if let Some(resting) = self.x11.resting.take() {
            self.handle.remove(resting);
        }
        let windows: Vec<Window> = self
            .every_window()
            .filter(|window| window.is_x11())
            .collect();
        for window in windows {
            self.window_gone(&window);
        }
        for token in [self.x11.session.take(), self.x11.events.take()] {
            token.inspect(|token| self.handle.remove(*token));
        }
        let brief = self
            .x11
            .started
            .take()
            .is_some_and(|started| started.elapsed() < X11_SHORT_LIFE);
        self.x11.failures = if brief { self.x11.failures + 1 } else { 0 };
        if self.x11.failures < X11_FAILURES {
            self.x11.wait(&self.handle.clone());
        } else {
            eprintln!("Xwayland keeps stopping, X11 applications stay off");
            self.x11.door = None;
        }
        self.redraw_all();
    }

    fn x11_window(&self, surface: &X11Surface) -> Option<Window> {
        self.every_window().find(|window| x11_of(window, surface))
    }

    pub fn place_x11_windows(&self) {
        if !self.x11.is_running() {
            return;
        }
        for window in self.space.elements() {
            let (Some(surface), Some(corner)) =
                (window.x11_surface(), self.space.element_location(window))
            else {
                continue;
            };
            let (shown, whole) = (window.geometry(), window.bbox());
            let shadow = whole.size - shown.size;
            let last = surface.last_configure();
            let size = asked_size(window).map_or(last.size, |asked| asked + shadow);
            let wanted = Rectangle::new(corner - shown.loc, size);
            if last != wanted
                && let Err(error) = surface.configure(wanted)
            {
                eprintln!("cannot place an X11 window: {error}");
            }
            inlay::carry(window, wanted.loc);
        }
    }

    pub fn choose_x11_screen(&mut self) {
        if !self.x11.is_running() {
            return;
        }
        let used = self
            .recent
            .latest()
            .filter(|window| window.is_x11())
            .find_map(|window| self.screen_of(window));
        let kept = self.x11.main_screen.as_ref();
        let Some(screen) = used.or_else(|| kept.cloned().or_else(|| self.active_output())) else {
            return;
        };
        if kept != Some(&screen)
            && let Some(wm) = &mut self.x11.wm
            && wm.set_randr_primary_output(Some(&screen)).is_ok()
        {
            self.x11.main_screen = Some(screen);
        }
    }

    pub fn raise_x11(&mut self, window: &Window) {
        let (Some(surface), Some(wm)) = (window.x11_surface(), self.x11.wm.as_mut()) else {
            return;
        };
        for surface in std::iter::once(surface.clone()).chain(inlay::each(window)) {
            if let Err(error) = wm.raise_window(&surface) {
                eprintln!("cannot raise an X11 window: {error}");
            }
        }
    }

    fn asks_whole_screen(&self, surface: &X11Surface, size: Size<i32, Logical>) -> bool {
        surface.is_decorated()
            && self
                .space
                .outputs()
                .filter_map(|output| self.space.output_geometry(output))
                .any(|screen| screen.size == size)
    }

    pub fn wants_whole_screen(&self, window: &Window) -> bool {
        window
            .x11_surface()
            .is_some_and(|surface| self.asks_whole_screen(surface, surface.last_configure().size))
    }

    fn fill_x11(&mut self, surface: &X11Surface, state: State, on: bool) {
        if let Some(window) = self.x11_window(surface) {
            if state == State::Fullscreen {
                keep_whole(&window, on);
            }
            self.fill(&window, state, on, None);
        }
    }

    fn show_x11_menu(&mut self, surface: X11Surface) {
        self.x11.menus.retain(|menu| menu != &surface);
        self.x11.menus.push(surface);
        self.redraw_all();
    }

    fn refresh_inlays(&mut self) {
        self.refresh_keyboard();
        self.refresh_pointer();
        self.redraw_all();
    }

    fn drop_inlay(&mut self, surface: &X11Surface) {
        let mut windows = self.every_window();
        if windows.any(|window| inlay::remove(&window, surface)) {
            drop(windows);
            self.refresh_inlays();
        }
    }

    fn drag_x11(&mut self, surface: &X11Surface, drag: Drag) {
        let start = self
            .seat
            .get_pointer()
            .and_then(|pointer| pointer.grab_start_data());
        if let (Some(start), Some(window)) = (start, self.x11_window(surface)) {
            self.drag(&window, drag, start.button);
        }
    }
}

impl XWaylandShellHandler for Euphony {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.xwayland_shell_state
    }

    fn surface_associated(&mut self, _xwm: XwmId, _picture: WlSurface, surface: X11Surface) {
        match self.x11_window(&surface) {
            Some(window) if self.arriving.contains(&window) => {
                window.on_commit();
                self.welcome(window);
            }
            _ => self.refresh_inlays(),
        }
    }
}

impl XwmHandler for Euphony {
    fn xwm_state(&mut self, _xwm: XwmId) -> &mut X11Wm {
        self.x11
            .wm
            .as_mut()
            .expect("X11 events only arrive while its window manager runs")
    }

    fn new_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn ping_acked(&mut self, _xwm: XwmId, surface: X11Surface, _timestamp: u32) {
        self.guard.x11_answered(&surface);
    }

    fn new_override_redirect_window(&mut self, _xwm: XwmId, _window: X11Surface) {}

    fn map_window_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Err(error) = surface.set_mapped(true) {
            eprintln!("cannot open an X11 window: {error}");
            return;
        }
        if let Some(wanted) = early_wish(&surface).lock().unwrap().take()
            && let Err(error) = surface.configure(wanted)
        {
            eprintln!("cannot size an X11 window: {error}");
        }
        let host = self
            .every_window()
            .find(|window| inlay::fits(window, &surface));
        if let Some(host) = host {
            inlay::put(&host, surface);
            self.raise_x11(&host);
            self.refresh_inlays();
        } else if is_note(&surface) {
            self.show_x11_menu(surface);
        } else if self.x11_window(&surface).is_none() {
            self.arriving.push(Window::new_x11_window(surface));
        }
    }

    fn mapped_override_redirect_window(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.show_x11_menu(surface);
    }

    fn unmapped_window(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.x11.menus.retain(|menu| menu != &surface);
        self.drop_inlay(&surface);
        if let Some(window) = self.x11_window(&surface) {
            self.window_gone(&window);
        }
        if !surface.is_override_redirect() {
            let _ = surface.set_mapped(false);
        }
        self.refresh_pointer();
        self.redraw_all();
    }

    fn destroyed_window(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.x11.menus.retain(|menu| menu != &surface);
        self.drop_inlay(&surface);
        if let Some(window) = self.x11_window(&surface) {
            self.window_gone(&window);
        }
    }

    fn configure_request(
        &mut self,
        _xwm: XwmId,
        surface: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        width: Option<u32>,
        height: Option<u32>,
        _reorder: Option<Reorder>,
    ) {
        let mut early = early_wish(&surface).lock().unwrap();
        let mut wanted = early.unwrap_or_else(|| surface.last_configure());
        wanted.size.w = width.map_or(wanted.size.w, |width| width as i32);
        wanted.size.h = height.map_or(wanted.size.h, |height| height as i32);
        if surface.is_override_redirect() {
            wanted.loc.x = x.unwrap_or(wanted.loc.x);
            wanted.loc.y = y.unwrap_or(wanted.loc.y);
            *early = Some(wanted);
            return;
        }
        drop(early);
        let placed = self
            .x11_window(&surface)
            .filter(|window| self.space.element_location(window).is_some());
        match placed {
            Some(window) => {
                if !is_fullscreen(&window) && self.asks_whole_screen(&surface, wanted.size) {
                    self.fill_x11(&surface, State::Fullscreen, true);
                } else if !is_filled(&window) && snapped(&window).is_none() {
                    let shadow = window.bbox().size - window.geometry().size;
                    ask_size(&window, wanted.size - shadow);
                }
                wanted = surface.last_configure();
            }
            None => {
                wanted.loc.x = x.unwrap_or(wanted.loc.x);
                wanted.loc.y = y.unwrap_or(wanted.loc.y);
            }
        }
        if let Err(error) = surface.configure(wanted) {
            eprintln!("cannot answer an X11 window: {error}");
        }
        let inlaid = self
            .every_window()
            .any(|window| inlay::follow(&window, &surface, wanted));
        if inlaid || self.x11.menus.contains(&surface) {
            self.redraw_all();
        }
    }

    fn configure_notify(
        &mut self,
        _xwm: XwmId,
        surface: X11Surface,
        _geometry: Rectangle<i32, Logical>,
        _above: Option<u32>,
    ) {
        if self.x11.menus.contains(&surface) {
            self.redraw_all();
        }
    }

    fn property_notify(&mut self, _xwm: XwmId, surface: X11Surface, property: WmWindowProperty) {
        if matches!(property, WmWindowProperty::Title | WmWindowProperty::Class)
            && let Some(window) = self.x11_window(&surface)
        {
            self.rename_window(&window);
        }
        if matches!(property, WmWindowProperty::MotifHints)
            && !surface.is_decorated()
            && let Some(window) = self.x11_window(&surface)
            && is_always_whole(&window)
        {
            self.choose_buttons(&window);
            self.fill_x11(&surface, State::Fullscreen, false);
        }
    }

    fn maximize_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.fill_x11(&surface, State::Maximized, true);
    }

    fn unmaximize_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.fill_x11(&surface, State::Maximized, false);
    }

    fn fullscreen_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.fill_x11(&surface, State::Fullscreen, true);
    }

    fn unfullscreen_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        self.fill_x11(&surface, State::Fullscreen, false);
    }

    fn minimize_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.minimize(&window);
        }
    }

    fn unminimize_request(&mut self, _xwm: XwmId, surface: X11Surface) {
        if let Some(window) = self.x11_window(&surface) {
            self.restore(&window);
        }
    }

    fn resize_request(&mut self, _xwm: XwmId, surface: X11Surface, _button: u32, edge: X11Edge) {
        let edge = match edge {
            X11Edge::Top => ResizeEdge::Top,
            X11Edge::Bottom => ResizeEdge::Bottom,
            X11Edge::Left => ResizeEdge::Left,
            X11Edge::Right => ResizeEdge::Right,
            X11Edge::TopLeft => ResizeEdge::TopLeft,
            X11Edge::TopRight => ResizeEdge::TopRight,
            X11Edge::BottomLeft => ResizeEdge::BottomLeft,
            X11Edge::BottomRight => ResizeEdge::BottomRight,
        };
        self.drag_x11(&surface, Drag::Resize(Edges::from_client(edge)));
    }

    fn move_request(&mut self, _xwm: XwmId, surface: X11Surface, _button: u32) {
        self.drag_x11(&surface, Drag::Move);
    }

    fn allow_selection_access(&mut self, _xwm: XwmId, _selection: SelectionTarget) -> bool {
        self.seat
            .get_keyboard()
            .and_then(|keyboard| keyboard.current_focus())
            .is_some_and(|focus| matches!(focus, KeyFocus::X11(..)))
    }

    fn send_selection(
        &mut self,
        _xwm: XwmId,
        selection: SelectionTarget,
        kind: String,
        target: OwnedFd,
    ) {
        let ours = current_data_device_selection_userdata::<Self>(&self.seat)
            .filter(|_| matches!(selection, SelectionTarget::Clipboard))
            .and_then(|clip| clip.picture());
        if let Some(path) = ours {
            clip::send(path, target);
            return;
        }
        let sent = match selection {
            SelectionTarget::Clipboard => {
                request_data_device_client_selection::<Self>(&self.seat, kind, target)
                    .map_err(|error| error.to_string())
            }
            SelectionTarget::Primary => {
                request_primary_client_selection::<Self>(&self.seat, kind, target)
                    .map_err(|error| error.to_string())
            }
        };
        if let Err(error) = sent {
            eprintln!("cannot paste into an X11 window: {error}");
        }
    }

    fn new_selection(&mut self, _xwm: XwmId, selection: SelectionTarget, kinds: Vec<String>) {
        match selection {
            SelectionTarget::Clipboard => {
                set_data_device_selection::<Self>(&self.display, &self.seat, kinds, Clip::X11);
            }
            SelectionTarget::Primary => {
                set_primary_selection::<Self>(&self.display, &self.seat, kinds, Clip::X11);
            }
        }
    }

    fn cleared_selection(&mut self, _xwm: XwmId, selection: SelectionTarget) {
        match selection {
            SelectionTarget::Clipboard => {
                if current_data_device_selection_userdata::<Self>(&self.seat).is_some() {
                    clear_data_device_selection::<Self>(&self.display, &self.seat);
                }
            }
            SelectionTarget::Primary => {
                if current_primary_selection_userdata::<Self>(&self.seat).is_some() {
                    clear_primary_selection::<Self>(&self.display, &self.seat);
                }
            }
        }
    }

    fn disconnected(&mut self, _xwm: XwmId) {
        self.end_x11();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, PoisonError};

    use super::*;

    static NUMBERS: Mutex<()> = Mutex::new(());

    #[test]
    fn looking_for_a_number_wakes_nobody() {
        let _turn = NUMBERS.lock().unwrap_or_else(PoisonError::into_inner);
        let first = Door::build().unwrap();
        let second = Door::build().unwrap();
        assert_ne!(first.number, second.number);
        first.listener.set_nonblocking(true).unwrap();
        let knock = first.listener.accept().map(|_| ());
        assert_eq!(knock.unwrap_err().kind(), io::ErrorKind::WouldBlock);
    }

    #[test]
    fn only_accepted_connections_count_as_visitors() {
        let table = "\
Num RefCount Protocol Flags Type St Inode Path
0: 00000002 00000000 00010000 0001 01 101 /tmp/.X11-unix/X3
0: 00000003 00000000 00000000 0001 03 102 /tmp/.X11-unix/X3
0: 00000003 00000000 00000000 0001 03 103 /tmp/.X11-unix/X31
0: 00000003 00000000 00000000 0001 03 104";
        assert_eq!(visitors(table, "/tmp/.X11-unix/X3"), 1);
        assert_eq!(visitors(table, "/tmp/.X11-unix/X9"), 0);
    }

    #[test]
    fn a_display_in_use_is_never_taken() {
        let _turn = NUMBERS.lock().unwrap_or_else(PoisonError::into_inner);
        let first = Door::build().unwrap();
        let second = Door::build().unwrap();
        assert_ne!(first.number, second.number);
        assert!(UnixStream::connect(socket_path(first.number)).is_ok());
        let (lock, socket) = (lock_path(second.number), socket_path(second.number));
        assert!(lock.exists() && socket.exists());
        drop(second);
        assert!(!lock.exists() && !socket.exists());
    }
}
