use smithay_client_toolkit::{
    compositor::FrameCallbackData,
    data_device_manager::{data_offer::DragOffer, data_source::DragSource},
    reexports::client::{
        Proxy,
        protocol::{
            wl_data_device_manager::DndAction, wl_data_source::WlDataSource, wl_surface::WlSurface,
        },
    },
    shell::WaylandSurface,
};

use crate::{
    app::Point,
    app_window::AppWindow,
    clip::{CARRIED, DROPPED, Load, Piece},
    clipboard::best,
    drag::{Grab, Token, Visit, Way, Wish, settle},
    frames::Frames,
    sheet::{Sheet, Target},
    spring::FrameClock,
};

const OFFSETS: u32 = 5;

pub struct Carrying {
    source: DragSource,
    pieces: Vec<Piece>,
    surface: WlSurface,
    frames: Frames,
    token: Box<dyn Token>,
    clock: FrameClock,
    waiting: bool,
}

pub struct Guest {
    offer: DragOffer,
    kind: &'static str,
    visit: Visit,
    told: Option<Option<Wish>>,
    answer: Option<Way>,
    moved: bool,
    known: bool,
    dropped: bool,
}

impl Drop for Carrying {
    fn drop(&mut self) {
        self.surface.destroy();
    }
}

impl Carrying {
    pub fn is(&self, source: &WlDataSource) -> bool {
        self.source.inner() == source
    }

    pub fn words(&self, kind: &str) -> Option<String> {
        let mut pieces = self.pieces.iter();
        let piece = pieces.find(|(known, _)| *known == kind);
        piece.map(|(_, words)| words.clone())
    }
}

impl Guest {
    pub fn answered(&mut self, action: DndAction) {
        self.answer = way(action);
    }
}

fn way(action: DndAction) -> Option<Way> {
    match action {
        DndAction::Copy => Some(Way::Copy),
        DndAction::Move => Some(Way::Move),
        _ => None,
    }
}

fn action(way: Way) -> DndAction {
    match way {
        Way::Copy => DndAction::Copy,
        Way::Move => DndAction::Move,
    }
}

impl AppWindow {
    pub fn start_drag(&mut self, grab: Grab) {
        self.app.release();
        self.pressed = None;
        self.dirty = true;
        let (width, height) = grab.size;
        let frames = match Frames::new(&self.shm, width, height) {
            Ok(frames) => frames,
            Err(error) => return eprintln!("nothing can be dragged: {error}"),
        };
        let surface = self.compositor.create_surface(&self.queue);
        let origin = self.window.wl_surface();
        let kinds = grab.pieces.iter().map(|(kind, _)| *kind);
        let source = self
            .clipboard
            .drag(&self.queue, kinds, (origin, &surface), self.held_since);
        let Some(source) = source else {
            return surface.destroy();
        };
        if surface.version() >= OFFSETS {
            let (across, down) = grab.offset;
            surface.offset(across, down);
        }
        self.carrying = Some(Carrying {
            source,
            pieces: grab.pieces,
            surface,
            frames,
            token: grab.token,
            clock: FrameClock::default(),
            waiting: false,
        });
        self.draw_token();
    }

    fn draw_token(&mut self) {
        let Some(carrying) = &mut self.carrying else {
            return;
        };
        let Carrying {
            surface,
            frames,
            token,
            clock,
            waiting,
            ..
        } = carrying;
        let size = frames.size();
        let drawn = frames.present(surface, |canvas| {
            let target = Target::Canvas(canvas);
            token.draw(&mut Sheet::new(
                target,
                &mut self.text,
                &mut self.lines,
                size,
            ));
        });
        if drawn && token.settled() {
            clock.reset();
        } else {
            surface.frame(&self.queue, FrameCallbackData(surface.clone()));
            *waiting = true;
        }
        surface.commit();
    }

    pub fn step_token(&mut self, surface: &WlSurface, time: u32) -> bool {
        let carrying = self.carrying.as_mut();
        let Some(carrying) = carrying.filter(|carrying| carrying.surface == *surface) else {
            return false;
        };
        carrying.waiting = false;
        let elapsed = carrying.clock.elapsed(time);
        carrying.token.step(elapsed);
        self.draw_token();
        true
    }

    pub fn token_heads_to(&mut self, source: &WlDataSource, action: DndAction) {
        let carrying = self.carrying.as_mut();
        if let Some(carrying) = carrying.filter(|carrying| carrying.is(source)) {
            carrying.token.head_to(way(action));
            if !carrying.waiting {
                self.draw_token();
            }
        }
    }

    pub fn guest_enters(&mut self, at: Point) {
        self.guest = None;
        self.app.visited(None);
        self.dirty = true;
        let Some(offer) = self.clipboard.drag_offer() else {
            return;
        };
        let kind = offer.with_mime_types(|known| best(DROPPED, known));
        let Some(kind) = kind.filter(|_| self.app.welcomes()) else {
            offer.accept_mime_type(offer.serial, None);
            offer.set_actions(DndAction::None, DndAction::None);
            return;
        };
        let visit = Visit {
            at,
            own: offer
                .with_mime_types(|known| best(&[CARRIED], known))
                .is_some(),
            moves: offer.source_actions.contains(DndAction::Move),
        };
        let pipe = offer.receive(kind.into()).ok();
        self.visits += 1;
        self.guest = Some(Guest {
            offer,
            kind,
            visit,
            told: None,
            answer: None,
            moved: false,
            known: false,
            dropped: false,
        });
        self.app.visited(Some(visit));
        let visits = self.visits;
        let read = pipe.and_then(|pipe| {
            self.read_piece(kind, pipe, move |window, piece| {
                if window.visits == visits {
                    window.guest_unpacks(piece.as_ref());
                }
            })
        });
        if read.is_none() {
            self.guest_unpacks(None);
        }
    }

    fn guest_unpacks(&mut self, piece: Option<&Piece>) {
        let Some(guest) = &mut self.guest else { return };
        guest.known = true;
        let dropped = guest.dropped;
        self.app.unpacked(piece.and_then(Load::read));
        if dropped {
            self.welcome();
        }
    }

    pub fn guest_moves(&mut self, at: Point) {
        if let Some(guest) = self.guest.as_mut().filter(|guest| !guest.dropped) {
            guest.visit.at = at;
            guest.moved = true;
            self.app.visited(Some(guest.visit));
            self.dirty = true;
        }
    }

    pub fn guest_leaves(&mut self) {
        if self.guest.take_if(|guest| !guest.dropped).is_some() {
            self.app.visited(None);
            self.dirty = true;
        }
    }

    pub fn guest_drops(&mut self) {
        let Some(guest) = &mut self.guest else { return };
        guest.dropped = true;
        if guest.known {
            self.welcome();
        }
    }

    pub fn forget_guest(&mut self) {
        if let Some(guest) = self.guest.take_if(|guest| guest.dropped) {
            guest.offer.destroy();
            self.app.visited(None);
        }
    }

    pub fn negotiate(&mut self) {
        let Some(guest) = self.guest.as_mut().filter(|guest| !guest.dropped) else {
            return;
        };
        let wish = self.app.wish();
        if !std::mem::take(&mut guest.moved) && guest.told == Some(wish) {
            return;
        }
        guest.told = Some(wish);
        let kind = wish.map(|_| guest.kind.to_owned());
        guest.offer.accept_mime_type(guest.offer.serial, kind);
        let (possible, first) = match wish {
            None => (DndAction::None, DndAction::None),
            Some(Wish { way, firm: true }) => (action(way), action(way)),
            Some(Wish { way, .. }) => (DndAction::Copy | DndAction::Move, action(way)),
        };
        guest.offer.set_actions(possible, first);
    }

    fn welcome(&mut self) {
        let Some(guest) = self.guest.take() else {
            return;
        };
        let told = guest.told.flatten();
        if let Some(wish) = self.app.wish().filter(|_| told.is_some()) {
            let answer = guest.answer.filter(|_| !wish.firm).unwrap_or(wish.way);
            self.app.receive(settle(wish.way, told, answer));
            guest.offer.finish();
        }
        guest.offer.destroy();
        self.app.visited(None);
        self.dirty = true;
    }
}
