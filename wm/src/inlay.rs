use std::{cell::RefCell, collections::VecDeque};

use smithay::{
    desktop::{Window, WindowSurfaceType, utils::under_from_surface_tree},
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, Rectangle, Size},
    xwayland::{X11Surface, xwm::WmWindowType},
};

use crate::config::INLAY_TRAIL;

#[derive(Debug, Clone)]
pub struct Inlay {
    pub surface: X11Surface,
    offset: Point<i32, Logical>,
    size: Size<i32, Logical>,
    trail: VecDeque<Point<i32, Logical>>,
    typing: bool,
}

#[derive(Default)]
struct Inlays(RefCell<Vec<Inlay>>);

fn inlays(window: &Window) -> &RefCell<Vec<Inlay>> {
    &window.user_data().get_or_insert(Inlays::default).0
}

pub fn fits(host: &Window, surface: &X11Surface) -> bool {
    let Some(host) = host.x11_surface() else {
        return false;
    };
    surface.window_type() == Some(WmWindowType::Utility)
        && surface.is_decorated()
        && surface.is_transient_for() == Some(host.window_id())
        && surface.pid().is_some()
        && surface.pid() != host.pid()
}

pub fn put(host: &Window, surface: X11Surface) {
    let Some(outer) = host.x11_surface() else {
        return;
    };
    remove(host, &surface);
    let place = surface.last_configure();
    inlays(host).borrow_mut().push(Inlay {
        surface,
        offset: place.loc - outer.last_configure().loc,
        size: place.size,
        trail: VecDeque::new(),
        typing: true,
    });
}

pub fn follow(host: &Window, surface: &X11Surface, place: Rectangle<i32, Logical>) -> bool {
    let Some(outer) = host.x11_surface() else {
        return false;
    };
    let mut inlays = inlays(host).borrow_mut();
    let Some(inlay) = inlays.iter_mut().find(|inlay| inlay.surface == *surface) else {
        return false;
    };
    let late = inlay.size == place.size && inlay.trail.contains(&(place.loc - inlay.offset));
    if !late {
        inlay.offset = place.loc - outer.last_configure().loc;
        inlay.size = place.size;
    }
    true
}

pub fn remove(host: &Window, surface: &X11Surface) -> bool {
    let mut inlays = inlays(host).borrow_mut();
    let before = inlays.len();
    inlays.retain(|inlay| inlay.surface != *surface);
    inlays.len() < before
}

pub fn type_into(host: &Window, pressed: &WlSurface) {
    for inlay in inlays(host).borrow_mut().iter_mut() {
        inlay.typing = inlay.surface.wl_surface().as_ref() == Some(pressed);
    }
}

pub fn typing(host: &Window) -> Option<(X11Surface, WlSurface)> {
    let inlays = inlays(host).borrow();
    let inlay = inlays.iter().rev().find(|inlay| inlay.typing)?;
    Some((inlay.surface.clone(), inlay.surface.wl_surface()?))
}

pub fn surfaces(host: &Window) -> Vec<(WlSurface, Point<i32, Logical>)> {
    let inlays = inlays(host).borrow();
    let shown = inlays.iter().rev();
    shown
        .filter_map(|inlay| Some((inlay.surface.wl_surface()?, inlay.offset)))
        .collect()
}

pub fn under(
    host: &Window,
    corner: Point<i32, Logical>,
    at: Point<f64, Logical>,
) -> Option<(WlSurface, Point<i32, Logical>)> {
    surfaces(host).into_iter().find_map(|(surface, offset)| {
        under_from_surface_tree(&surface, at, corner + offset, WindowSurfaceType::ALL)
    })
}

pub fn carry(host: &Window, corner: Point<i32, Logical>) {
    for inlay in inlays(host).borrow_mut().iter_mut() {
        if inlay.trail.back() != Some(&corner) {
            inlay.trail.push_back(corner);
            if inlay.trail.len() > INLAY_TRAIL {
                inlay.trail.pop_front();
            }
        }
        let last = inlay.surface.last_configure();
        let wanted = Rectangle::new(corner + inlay.offset, last.size);
        if last != wanted
            && let Err(error) = inlay.surface.configure(wanted)
        {
            eprintln!("cannot carry an X11 window: {error}");
        }
    }
}

pub fn each(host: &Window) -> Vec<X11Surface> {
    let inlays = inlays(host).borrow();
    inlays.iter().map(|inlay| inlay.surface.clone()).collect()
}
