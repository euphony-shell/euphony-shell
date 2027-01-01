use std::os::fd::OwnedFd;

use smithay::{
    backend::{allocator::dmabuf::Dmabuf, renderer::utils::on_commit_buffer_handler},
    desktop::{
        PopupKeyboardGrab, PopupKind, PopupPointerGrab, PopupUngrabStrategy, Window,
        find_popup_root_surface, get_popup_toplevel_coords,
    },
    input::{
        Seat, SeatHandler, SeatState,
        dnd::{DnDGrab, DndGrabHandler, DndTarget, GrabType, Source},
        keyboard::LedState,
        pointer::{CursorImageStatus, Focus},
    },
    output::Output,
    reexports::{
        calloop::Interest,
        wayland_protocols::xdg::{
            decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode,
            shell::server::xdg_toplevel::{ResizeEdge, State},
        },
        wayland_server::{
            Client, Resource,
            protocol::{
                wl_buffer::WlBuffer, wl_data_device_manager::DndAction, wl_output::WlOutput,
                wl_seat::WlSeat, wl_surface::WlSurface,
            },
        },
    },
    utils::{Logical, Point, Serial},
    wayland::{
        background_effect::ExtBackgroundEffectHandler,
        buffer::BufferHandler,
        compositor::{
            BufferAssignment, CompositorClientState, CompositorHandler, CompositorState,
            SurfaceAttributes, add_blocker, add_pre_commit_hook, get_parent, is_sync_subsurface,
            with_states,
        },
        dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier, get_dmabuf},
        output::OutputHandler,
        selection::{
            SelectionHandler, SelectionSource, SelectionTarget,
            data_device::{
                DataDeviceHandler, DataDeviceState, WaylandDndGrabHandler, default_action_chooser,
                set_data_device_focus,
            },
            primary_selection::{
                PrimarySelectionHandler, PrimarySelectionState, set_primary_focus,
            },
        },
        shell::xdg::{
            PopupSurface, PositionerState, ShellClient, ToplevelSurface, XdgShellHandler,
            XdgShellState, XdgToplevelSurfaceData, decoration::XdgDecorationHandler,
        },
        shm::{ShmHandler, ShmState},
    },
};

use crate::{
    clients::has_picture,
    clip::{self, Clip},
    drag::{Drag, Edges},
    focus::KeyFocus,
    state::{Euphony, surfaces_of},
    titles::has_own_buttons,
};

impl CompositorHandler for Euphony {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        surfaces_of(client)
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |state, _, surface| {
            wait_until_drawn(state, surface);
        });
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.carries.committed(surface);
        self.popups.commit(surface);
        greet_popup(self, surface);
        if is_sync_subsurface(surface) {
            return;
        }
        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        if let Some(popup) = self.popups.find_popup(&root)
            && let Ok(owner) = find_popup_root_surface(&popup)
        {
            root = owner;
        }
        let Some(window) = self.window_of(&root) else {
            if !self.commit_panel(&root) {
                self.redraw_all();
            }
            return;
        };
        window.on_commit();
        if self.arriving.contains(&window) {
            self.welcome(window);
            return;
        }
        if self.space.element_location(&window).is_none() {
            return;
        }
        if !self.keep_resize_anchor(&window) {
            self.fit_window(&window);
        }
        let outputs: Vec<Output> = self.space.outputs_for_element(&window);
        self.redraw(&outputs);
    }
}

impl Euphony {
    pub fn welcome(&mut self, window: Window) {
        let ready = match window.toplevel() {
            Some(toplevel) => {
                if !toplevel.is_initial_configure_sent() {
                    self.choose_buttons(&window);
                }
                greet_toplevel(toplevel) && !window.geometry().is_empty()
            }
            None => has_picture(&window),
        };
        if ready {
            self.arriving.retain(|other| other != &window);
            self.arrive(window);
        }
    }
}

fn wait_until_drawn(state: &Euphony, surface: &WlSurface) {
    let picture = with_states(surface, |states| {
        match &states
            .cached_state
            .get::<SurfaceAttributes>()
            .pending()
            .buffer
        {
            Some(BufferAssignment::NewBuffer(buffer)) => get_dmabuf(buffer).cloned().ok(),
            _ => None,
        }
    });
    let Some((unfinished, drawn)) =
        picture.and_then(|picture| picture.generate_blocker(Interest::READ).ok())
    else {
        return;
    };
    let Some(client) = surface.client() else {
        return;
    };
    let planned = state.handle.insert_source(drawn, move |(), _, state| {
        let display = state.display.clone();
        surfaces_of(&client).blocker_cleared(state, &display);
        Ok(())
    });
    match planned {
        Ok(_) => add_blocker(surface, unfinished),
        Err(error) => log!("cannot wait for a picture: {error}"),
    }
}

fn greet_toplevel(toplevel: &ToplevelSurface) -> bool {
    let greeted = with_states(toplevel.wl_surface(), |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .is_some_and(|data| data.lock().unwrap().initial_configure_sent)
    });
    if !greeted {
        toplevel.send_configure();
    }
    greeted
}

fn greet_popup(state: &Euphony, surface: &WlSurface) {
    if let Some(PopupKind::Xdg(popup)) = state.popups.find_popup(surface)
        && !popup.is_initial_configure_sent()
        && let Err(error) = popup.send_configure()
    {
        log!("cannot open a popup: {error}");
    }
}

impl XdgShellHandler for Euphony {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn client_pong(&mut self, client: ShellClient) {
        self.guard.client_answered(&client);
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        self.arriving.push(Window::new_wayland_window(surface));
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_of(surface.wl_surface()) {
            self.window_gone(&window);
        }
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_of(surface.wl_surface()) {
            self.fill(&window, State::Maximized, true, None);
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_of(surface.wl_surface()) {
            self.fill(&window, State::Maximized, false, None);
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<WlOutput>) {
        let output = output.and_then(|output| Output::from_resource(&output));
        if let Some(window) = self.window_of(surface.wl_surface()) {
            self.fill(&window, State::Fullscreen, true, output);
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_of(surface.wl_surface()) {
            self.fill(&window, State::Fullscreen, false, None);
        }
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_of(surface.wl_surface()) {
            self.rename_window(&window);
        }
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.title_changed(surface);
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_of(surface.wl_surface()) {
            self.minimize(&window);
        }
    }

    fn move_request(&mut self, surface: ToplevelSurface, _seat: WlSeat, serial: Serial) {
        self.drag_from_client(&surface, serial, Drag::Move);
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        _seat: WlSeat,
        serial: Serial,
        edges: ResizeEdge,
    ) {
        let edges = Edges::from_client(edges);
        self.drag_from_client(&surface, serial, Drag::Resize(edges));
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        self.fit_popup(&surface, positioner);
        if let Err(error) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            log!("cannot follow a popup: {error}");
        }
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        self.fit_popup(&surface, positioner);
        surface.send_repositioned(token);
    }

    fn grab(&mut self, surface: PopupSurface, _seat: WlSeat, serial: Serial) {
        let popup = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&popup) else {
            return;
        };
        if self.lock.is_on() {
            return;
        }
        let (Some(keyboard), Some(pointer)) = (self.seat.get_keyboard(), self.seat.get_pointer())
        else {
            return;
        };
        let seat = self.seat.clone();
        let Ok(mut grab) =
            self.popups
                .grab_popup::<Self>(KeyFocus::Surface(root), popup, &seat, serial)
        else {
            return;
        };
        let earlier = grab.previous_serial().unwrap_or(serial);
        let foreign = |grabbed: bool, ours: bool| grabbed && !ours;
        if foreign(
            keyboard.is_grabbed(),
            keyboard.has_grab(serial) || keyboard.has_grab(earlier),
        ) || foreign(
            pointer.is_grabbed(),
            pointer.has_grab(serial) || pointer.has_grab(earlier),
        ) {
            grab.ungrab(PopupUngrabStrategy::All);
            return;
        }
        keyboard.set_focus(self, grab.current_grab(), serial);
        keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
    }
}

impl Euphony {
    pub fn window_gone(&mut self, window: &Window) {
        self.arriving.retain(|other| other != window);
        self.homes.retain(|home| &home.window != window);
        self.close_door(window);
        self.motions.forget(window);
        self.titles.forget(window);
        self.guard.forget(window);
        self.drop_card(window);
        self.stars.forget(window);
        self.unlist_window(window);
        self.focused.take_if(|focused| focused == window);
        self.desks.forget(window);
        self.resizing.take_if(|resizing| resizing.window == *window);
        self.space.unmap_elem(window);
        if self.active_window().is_none() {
            let next = self
                .active_output()
                .and_then(|output| self.top_window_on(&output));
            self.focus(next);
        }
        self.refresh_pointer();
    }

    fn drag_from_client(&mut self, surface: &ToplevelSurface, serial: Serial, drag: Drag) {
        let start = self
            .seat
            .get_pointer()
            .filter(|pointer| pointer.has_grab(serial))
            .and_then(|pointer| pointer.grab_start_data());
        let (Some(start), Some(window)) = (start, self.window_of(surface.wl_surface())) else {
            return;
        };
        let same_client = start
            .focus
            .is_some_and(|(focus, _)| focus.id().same_client_as(&surface.wl_surface().id()));
        if same_client {
            self.drag(&window, drag, start.button);
        }
    }

    fn fit_popup(&self, popup: &PopupSurface, positioner: PositionerState) {
        let kind = PopupKind::Xdg(popup.clone());
        let room = find_popup_root_surface(&kind)
            .ok()
            .and_then(|root| self.window_of(&root))
            .and_then(|window| {
                let place = self.space.element_geometry(&window)?;
                let output = self.screen_of(&window)?;
                let mut room = self.space.output_geometry(&output)?;
                room.loc -= get_popup_toplevel_coords(&kind) + place.loc;
                Some(room)
            });
        popup.with_pending_state(|state| {
            state.geometry = match room {
                Some(room) => positioner.get_unconstrained_geometry(room),
                None => positioner.get_geometry(),
            };
            state.positioner = positioner;
        });
    }
}

impl XdgDecorationHandler for Euphony {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        self.decorate_window(&toplevel);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: Mode) {
        self.decorate_window(&toplevel);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.decorate_window(&toplevel);
    }

    fn decoration_destroyed(&mut self, _toplevel: ToplevelSurface) {}
}

impl Euphony {
    fn decorate_window(&self, toplevel: &ToplevelSurface) {
        let window = self.window_of(toplevel.wl_surface());
        decorate(toplevel, window.as_ref().is_some_and(has_own_buttons));
    }
}

pub fn decorate(toplevel: &ToplevelSurface, own_buttons: bool) {
    let mode = if own_buttons {
        Mode::ClientSide
    } else {
        Mode::ServerSide
    };
    toplevel.with_pending_state(|state| state.decoration_mode = Some(mode));
    if toplevel.is_initial_configure_sent() {
        toplevel.send_pending_configure();
    }
}

impl SeatHandler for Euphony {
    type KeyboardFocus = KeyFocus;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seat_state
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        if !self.lock.is_on() {
            self.cursor = image;
            self.redraw_all();
        }
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&KeyFocus>) {
        let surface = focused.map(KeyFocus::surface);
        let client = surface.and_then(|surface| self.display.get_client(surface.id()).ok());
        set_data_device_focus(&self.display, seat, client.clone());
        set_primary_focus(&self.display, seat, client);
    }

    fn led_state_changed(&mut self, _seat: &Seat<Self>, lights: LedState) {
        if let Some(hardware) = &mut self.hardware {
            hardware.light_keys(lights);
        }
    }
}

impl DmabufHandler for Euphony {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        buffer: Dmabuf,
        notifier: ImportNotifier,
    ) {
        let usable = self
            .hardware
            .as_mut()
            .is_none_or(|hardware| hardware.accepts(&buffer));
        if !usable {
            notifier.failed();
        } else if let Err(error) = notifier.successful::<Self>() {
            log!("cannot accept a GPU buffer: {error}");
        }
    }
}

impl DataDeviceHandler for Euphony {
    fn data_device_state(&mut self) -> &mut DataDeviceState {
        &mut self.data_device_state
    }

    fn action_choice(&mut self, available: DndAction, preferred: DndAction) -> DndAction {
        let keyboard = self.seat.get_keyboard();
        let held = keyboard.map(|keyboard| keyboard.modifier_state());
        let wished = match held {
            Some(held) if held.ctrl => DndAction::Copy,
            Some(held) if held.shift => DndAction::Move,
            _ => preferred,
        };
        let known = available.contains(wished);
        default_action_chooser(available, if known { wished } else { preferred })
    }
}

impl PrimarySelectionHandler for Euphony {
    fn primary_selection_state(&mut self) -> &mut PrimarySelectionState {
        &mut self.primary_selection_state
    }
}

impl WaylandDndGrabHandler for Euphony {
    fn dnd_requested<S: Source>(
        &mut self,
        source: S,
        icon: Option<WlSurface>,
        seat: Seat<Self>,
        serial: Serial,
        kind: GrabType,
    ) {
        let start = seat
            .get_pointer()
            .filter(|_| matches!(kind, GrabType::Pointer))
            .and_then(|pointer| Some((pointer.grab_start_data()?, pointer)));
        let Some((start, pointer)) = start else {
            source.cancel();
            return;
        };
        let from = start.location;
        let grab = DnDGrab::new_pointer(&self.display, start, source, seat);
        pointer.set_grab(self, grab, serial, Focus::Keep);
        self.begin_carrying(icon, from);
    }
}

impl SelectionHandler for Euphony {
    type SelectionUserData = Clip;

    fn new_selection(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
        _seat: Seat<Self>,
    ) {
        if let Some(wm) = self.x11.wm()
            && let Err(error) = wm.new_selection(target, source.map(|source| source.mime_types()))
        {
            log!("X11 windows cannot see the clipboard: {error}");
        }
    }

    fn send_selection(
        &mut self,
        target: SelectionTarget,
        kind: String,
        output: OwnedFd,
        _seat: Seat<Self>,
        clip: &Clip,
    ) {
        if let Clip::Picture(path) = clip {
            clip::send(path.clone(), output);
            return;
        }
        if let Some(wm) = self.x11.wm()
            && let Err(error) = wm.send_selection(target, kind, output)
        {
            log!("cannot paste from an X11 window: {error}");
        }
    }
}

impl ShmHandler for Euphony {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl BufferHandler for Euphony {
    fn buffer_destroyed(&mut self, _buffer: &WlBuffer) {}
}

impl DndGrabHandler for Euphony {
    fn dropped(
        &mut self,
        _: Option<DndTarget<'_, Self>>,
        validated: bool,
        _: Seat<Self>,
        _: Point<f64, Logical>,
    ) {
        self.end_carrying(validated);
    }

    fn cancelled(&mut self, _: Seat<Self>, _: Point<f64, Logical>) {
        self.end_carrying(false);
    }
}

impl OutputHandler for Euphony {}
impl ExtBackgroundEffectHandler for Euphony {}

smithay::delegate_dispatch2!(Euphony);
