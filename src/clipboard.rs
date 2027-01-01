use std::{
    io::{Read, Write},
    thread,
};

use crate::clip::{Errand, Piece, TEXT};
use crate::remote::Remote;
use smithay_client_toolkit::{
    data_device_manager::{
        DataDeviceManagerState, ReadPipe, WritePipe,
        data_device::{DataDevice, DataDeviceHandler},
        data_offer::{DataOfferHandler, DragOffer},
        data_source::{CopyPasteSource, DataSourceHandler, DragSource},
    },
    primary_selection::{
        PrimarySelectionManagerState,
        device::{PrimarySelectionDevice, PrimarySelectionDeviceHandler},
        selection::{PrimarySelectionSource, PrimarySelectionSourceHandler},
    },
    reexports::{
        calloop::PostAction,
        client::{
            Connection, QueueHandle,
            globals::GlobalList,
            protocol::{
                wl_data_device::WlDataDevice, wl_data_device_manager::DndAction,
                wl_data_source::WlDataSource, wl_seat::WlSeat, wl_surface::WlSurface,
            },
        },
        protocols::wp::primary_selection::zv1::client::{
            zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1,
            zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1,
        },
    },
};

use crate::app_window::AppWindow;

const MOST: usize = 4 << 20;

pub struct Clipboard {
    pub serial: u32,
    manager: Option<DataDeviceManagerState>,
    device: Option<DataDevice>,
    offered: Option<(CopyPasteSource, Vec<Piece>)>,
    chooser: Option<PrimarySelectionManagerState>,
    chosen: Option<PrimarySelectionDevice>,
    chosen_words: Option<(PrimarySelectionSource, String)>,
}

impl Clipboard {
    pub fn new(globals: &GlobalList, queue: &QueueHandle<AppWindow>) -> Self {
        Self {
            serial: 0,
            manager: DataDeviceManagerState::bind(globals, queue).ok(),
            device: None,
            offered: None,
            chooser: PrimarySelectionManagerState::bind(globals, queue).ok(),
            chosen: None,
            chosen_words: None,
        }
    }

    pub fn sit(&mut self, queue: &QueueHandle<AppWindow>, seat: &WlSeat) {
        let manager = self.manager.as_ref();
        self.device = manager.map(|manager| manager.get_data_device(queue, seat));
        let chooser = self.chooser.as_ref();
        self.chosen = chooser.map(|chooser| chooser.get_selection_device(queue, seat));
    }

    fn offer_chosen(&mut self, queue: &QueueHandle<AppWindow>, words: String) {
        if let Some((chooser, device)) = self.chooser.as_ref().zip(self.chosen.as_ref()) {
            let source = chooser.create_selection_source(queue, TEXT);
            source.set_selection(device, self.serial);
            self.chosen_words = Some((source, words));
        }
    }

    pub fn drag(
        &self,
        queue: &QueueHandle<AppWindow>,
        kinds: impl Iterator<Item = &'static str>,
        (origin, icon): (&WlSurface, &WlSurface),
        serial: u32,
    ) -> Option<DragSource> {
        let (manager, device) = (self.manager.as_ref()?, self.device.as_ref()?);
        let actions = DndAction::Copy | DndAction::Move;
        let source = manager.create_drag_and_drop_source(queue, kinds, actions);
        source.start_drag(device, origin, Some(icon), serial);
        Some(source)
    }

    pub fn drag_offer(&self) -> Option<DragOffer> {
        self.device.as_ref()?.data().drag_offer()
    }

    fn offer(&mut self, queue: &QueueHandle<AppWindow>, pieces: Vec<Piece>) {
        if let Some((manager, device)) = self.manager.as_ref().zip(self.device.as_ref()) {
            let kinds = pieces.iter().map(|(kind, _)| *kind);
            let source = manager.create_copy_paste_source(queue, kinds);
            source.set_selection(device, self.serial);
            self.offered = Some((source, pieces));
        }
    }
}

impl AppWindow {
    pub fn run_errand(&mut self, errand: Errand) {
        match errand {
            Errand::Offer(pieces) => self.clipboard.offer(&self.queue, pieces),
            Errand::OfferChosen(words) => self.clipboard.offer_chosen(&self.queue, words),
            Errand::Tell(request) => {
                let told = Remote::connect().and_then(|mut remote| remote.ask(&request));
                if let Err(error) = told {
                    eprintln!("the shell does not hear this window: {error}");
                }
            }
            Errand::Fetch(kinds) => {
                let fetched = self.fetch(kinds);
                self.fetched(fetched);
            }
            Errand::FetchChosen => {
                let fetched = self.fetch_chosen();
                self.fetched(fetched);
            }
        }
    }

    fn fetched(&mut self, fetched: Option<()>) {
        if fetched.is_none() {
            self.app.paste(None);
            self.dirty = true;
        }
    }

    fn fetch_chosen(&mut self) -> Option<()> {
        let offer = self.clipboard.chosen.as_ref()?.data().selection_offer()?;
        let kind = offer.with_mime_types(|known| best(TEXT, known))?;
        let pipe = offer.receive(kind.into()).ok()?;
        self.paste_piece(kind, pipe)
    }

    fn fetch(&mut self, kinds: &[&'static str]) -> Option<()> {
        let offer = self.clipboard.device.as_ref()?.data().selection_offer()?;
        let kind = offer.with_mime_types(|known| best(kinds, known))?;
        let pipe = offer.receive(kind.into()).ok()?;
        self.paste_piece(kind, pipe)
    }

    fn paste_piece(&mut self, kind: &'static str, pipe: ReadPipe) -> Option<()> {
        self.read_piece(kind, pipe, |window, piece| window.app.paste(piece))
    }

    pub fn read_piece(
        &mut self,
        kind: &'static str,
        pipe: ReadPipe,
        done: impl Fn(&mut Self, Option<Piece>) + 'static,
    ) -> Option<()> {
        let mut words = Vec::new();
        let read = self
            .events
            .insert_source(pipe, move |(), file, window: &mut Self| {
                let mut piece = [0; 16 << 10];
                let file = unsafe { file.get_mut() };
                match file.read(&mut piece) {
                    Ok(count) if count > 0 && words.len() < MOST => {
                        words.extend_from_slice(&piece[..count]);
                        return PostAction::Continue;
                    }
                    Ok(0) => {
                        let words = String::from_utf8_lossy(&words).into_owned();
                        done(window, Some((kind, words)));
                    }
                    _ => done(window, None),
                }
                window.dirty = true;
                PostAction::Remove
            });
        read.is_ok().then_some(())
    }
}

pub fn best(kinds: &[&'static str], known: &[String]) -> Option<&'static str> {
    let known = |kind: &&&str| known.iter().any(|known| known == **kind);
    kinds.iter().find(known).copied()
}

fn hand_over(words: String, mut pipe: WritePipe) {
    thread::spawn(move || {
        let _ = pipe.write_all(words.as_bytes());
    });
}

impl PrimarySelectionDeviceHandler for AppWindow {
    fn selection(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &ZwpPrimarySelectionDeviceV1,
    ) {
    }
}

impl PrimarySelectionSourceHandler for AppWindow {
    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        source: &ZwpPrimarySelectionSourceV1,
        _: String,
        pipe: WritePipe,
    ) {
        let own = self.clipboard.chosen_words.as_ref();
        if let Some((_, words)) = own.filter(|(own, _)| own.inner() == source) {
            hand_over(words.clone(), pipe);
        }
    }

    fn cancelled(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        source: &ZwpPrimarySelectionSourceV1,
    ) {
        self.clipboard
            .chosen_words
            .take_if(|(own, _)| own.inner() == source);
    }
}

impl DataSourceHandler for AppWindow {
    fn accept_mime(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: Option<String>,
    ) {
    }

    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        source: &WlDataSource,
        kind: String,
        pipe: WritePipe,
    ) {
        let own = self.clipboard.offered.as_ref();
        let own = own.filter(|(own, _)| own.inner() == source);
        let piece = own.and_then(|(_, pieces)| pieces.iter().find(|(known, _)| *known == kind));
        let words = piece.map(|(_, words)| words.clone());
        let carried = self
            .carrying
            .as_ref()
            .filter(|carrying| carrying.is(source));
        if let Some(words) = words.or_else(|| carried?.words(&kind)) {
            hand_over(words, pipe);
        }
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        self.clipboard
            .offered
            .take_if(|(own, _)| own.inner() == source);
        self.carrying.take_if(|carrying| carrying.is(source));
    }

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        self.carrying.take_if(|carrying| carrying.is(source));
    }

    fn action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        source: &WlDataSource,
        action: DndAction,
    ) {
        self.token_heads_to(source, action);
    }
}

impl DataDeviceHandler for AppWindow {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataDevice,
        x: f64,
        y: f64,
        _: &WlSurface,
    ) {
        self.guest_enters((x as f32, y as f32));
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.guest_leaves();
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        self.guest_moves((x as f32, y as f32));
    }

    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.guest_drops();
    }
}

impl DataOfferHandler for AppWindow {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }

    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        action: DndAction,
    ) {
        if let Some(guest) = &mut self.guest {
            guest.answered(action);
        }
    }
}
