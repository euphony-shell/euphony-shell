use std::borrow::Cow;

use smithay::{
    backend::input::{InputTime, KeyState},
    desktop::{PopupKind, Window},
    input::{
        Seat,
        keyboard::{KeyboardTarget, KeysymHandle, ModifiersState},
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{IsAlive, Serial},
    wayland::seat::WaylandFocus,
    xwayland::X11Surface,
};

use crate::{clients::surface_of, inlay, state::Euphony};

#[derive(Debug, Clone, PartialEq)]
pub enum KeyFocus {
    Surface(WlSurface),
    X11(Box<X11Surface>, WlSurface),
}

impl KeyFocus {
    pub fn of(window: &Window) -> Option<Self> {
        if let Some((x11, surface)) = inlay::typing(window) {
            return Some(Self::X11(Box::new(x11), surface));
        }
        let surface = surface_of(window)?;
        Some(match window.x11_surface() {
            Some(x11) => Self::X11(Box::new(x11.clone()), surface),
            None => Self::Surface(surface),
        })
    }

    pub fn surface(&self) -> &WlSurface {
        match self {
            Self::Surface(surface) | Self::X11(_, surface) => surface,
        }
    }

    fn target(&self) -> &dyn KeyboardTarget<Euphony> {
        match self {
            Self::Surface(surface) => surface,
            Self::X11(x11, _) => x11.as_ref(),
        }
    }
}

impl From<PopupKind> for KeyFocus {
    fn from(popup: PopupKind) -> Self {
        Self::Surface(popup.wl_surface().clone())
    }
}

impl From<KeyFocus> for WlSurface {
    fn from(focus: KeyFocus) -> Self {
        focus.surface().clone()
    }
}

impl IsAlive for KeyFocus {
    fn alive(&self) -> bool {
        self.surface().alive()
    }
}

impl WaylandFocus for KeyFocus {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        Some(Cow::Borrowed(self.surface()))
    }
}

impl KeyboardTarget<Euphony> for KeyFocus {
    fn enter(
        &self,
        seat: &Seat<Euphony>,
        state: &mut Euphony,
        keys: Vec<KeysymHandle<'_>>,
        serial: Serial,
    ) {
        self.target().enter(seat, state, keys, serial);
    }

    fn leave(&self, seat: &Seat<Euphony>, state: &mut Euphony, serial: Serial) {
        self.target().leave(seat, state, serial);
    }

    fn key(
        &self,
        seat: &Seat<Euphony>,
        state: &mut Euphony,
        key: KeysymHandle<'_>,
        key_state: KeyState,
        serial: Serial,
        time: InputTime,
    ) {
        self.target().key(seat, state, key, key_state, serial, time);
    }

    fn key_repeat(
        &self,
        seat: &Seat<Euphony>,
        state: &mut Euphony,
        key: KeysymHandle<'_>,
        serial: Serial,
        time: InputTime,
    ) {
        self.target().key_repeat(seat, state, key, serial, time);
    }

    fn modifiers(
        &self,
        seat: &Seat<Euphony>,
        state: &mut Euphony,
        modifiers: ModifiersState,
        serial: Serial,
    ) {
        self.target().modifiers(seat, state, modifiers, serial);
    }
}
