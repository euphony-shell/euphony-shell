use std::cell::Cell;

use smithay::{
    backend::renderer::utils::with_renderer_surface_state,
    desktop::{Window, WindowSurface},
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::State,
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{Logical, Size},
    wayland::{compositor::with_states, seat::WaylandFocus, shell::xdg::SurfaceCachedState},
    xwayland::X11Surface,
};

type Area = Size<i32, Logical>;

#[derive(Default)]
struct Wish {
    maximized: Cell<bool>,
    fullscreen: Cell<bool>,
    always_whole: Cell<bool>,
    size: Cell<Option<Area>>,
}

fn wish(window: &Window) -> &Wish {
    window.user_data().get_or_insert(Wish::default)
}

fn report<E: std::fmt::Display>(result: Result<(), E>) {
    if let Err(error) = result {
        eprintln!("cannot reach an X11 window: {error}");
    }
}

pub fn surface_of(window: &Window) -> Option<WlSurface> {
    window.wl_surface().map(|surface| surface.into_owned())
}

pub fn has_picture(window: &Window) -> bool {
    surface_of(window)
        .and_then(|surface| with_renderer_surface_state(&surface, |state| state.buffer().is_some()))
        .unwrap_or(false)
}

pub fn has_state(window: &Window, state: State) -> bool {
    match window.underlying_surface() {
        WindowSurface::Wayland(toplevel) => {
            toplevel.with_pending_state(|pending| pending.states.contains(state))
        }
        WindowSurface::X11(_) => match state {
            State::Maximized => wish(window).maximized.get(),
            State::Fullscreen => wish(window).fullscreen.get(),
            _ => false,
        },
    }
}

pub fn change_state(window: &Window, state: State, on: bool) {
    match window.underlying_surface() {
        WindowSurface::Wayland(toplevel) => toplevel.with_pending_state(|pending| {
            if on {
                pending.states.set(state);
            } else {
                pending.states.unset(state);
            }
        }),
        WindowSurface::X11(surface) => {
            let wish = wish(window);
            if state == State::Maximized && wish.maximized.replace(on) != on {
                report(surface.set_maximized(on));
            }
            if state == State::Fullscreen && wish.fullscreen.replace(on) != on {
                report(surface.set_fullscreen(on));
            }
        }
    }
}

pub fn is_fullscreen(window: &Window) -> bool {
    has_state(window, State::Fullscreen)
}

pub fn is_filled(window: &Window) -> bool {
    has_state(window, State::Maximized) || is_fullscreen(window)
}

pub fn is_always_whole(window: &Window) -> bool {
    window.is_x11() && is_fullscreen(window) && wish(window).always_whole.get()
}

pub fn keep_whole(window: &Window, on: bool) {
    let frameless = window
        .x11_surface()
        .is_some_and(|surface| surface.is_decorated());
    wish(window).always_whole.set(on && frameless);
}

pub fn ask_size(window: &Window, size: Area) {
    match window.toplevel() {
        Some(toplevel) => toplevel.with_pending_state(|pending| pending.size = Some(size)),
        None => wish(window).size.set(Some(size)),
    }
}

pub fn asked_size(window: &Window) -> Option<Area> {
    match window.toplevel() {
        Some(toplevel) => toplevel.with_pending_state(|pending| pending.size),
        None => wish(window).size.get(),
    }
}

pub fn unanswered_size(window: &Window) -> Option<Area> {
    let asked = asked_size(window);
    let answered = match window.toplevel() {
        Some(toplevel) => toplevel.with_committed_state(|state| state.and_then(|state| state.size)),
        None => Some(window.geometry().size),
    };
    asked.filter(|_| asked != answered)
}

pub fn tell(window: &Window) {
    if let Some(toplevel) = window.toplevel() {
        toplevel.send_pending_configure();
    }
}

pub fn answer(window: &Window) {
    if let Some(toplevel) = window
        .toplevel()
        .filter(|toplevel| toplevel.is_initial_configure_sent())
    {
        toplevel.send_configure();
    }
}

pub fn close(window: &Window) {
    match window.underlying_surface() {
        WindowSurface::Wayland(toplevel) => toplevel.send_close(),
        WindowSurface::X11(surface) => report(surface.close()),
    }
}

pub fn hide(window: &Window, hidden: bool) {
    if let Some(surface) = window.x11_surface() {
        report(surface.set_hidden(hidden));
    }
}

pub fn size_limits(window: &Window) -> (Area, Area) {
    match window.underlying_surface() {
        WindowSurface::Wayland(toplevel) => with_states(toplevel.wl_surface(), |states| {
            let mut cached = states.cached_state.get::<SurfaceCachedState>();
            let limits = cached.current();
            (limits.min_size, limits.max_size)
        }),
        WindowSurface::X11(surface) => (
            surface.min_size().unwrap_or_default(),
            surface.max_size().unwrap_or_default(),
        ),
    }
}

pub fn draws_its_own_frame(window: &Window) -> bool {
    use smithay::xwayland::xwm::WmWindowType::{Dock, Notification, Splash};
    window.x11_surface().is_some_and(|surface| {
        surface.is_decorated()
            || matches!(surface.window_type(), Some(Splash | Dock | Notification))
    })
}

pub fn x11_of(window: &Window, surface: &X11Surface) -> bool {
    window.x11_surface() == Some(surface)
}
