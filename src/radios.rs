use std::sync::mpsc;

use crate::{
    agent::Secret,
    app::{Key, Waker},
    bluetooth::{self, Ether, Sort},
    book::Sketch,
    config::Rgba,
    form::Kind,
    roster::{Drawer, Entry, Part, Roster, Sign, Typed},
    sheet::Sheet,
    widgets::Icon,
    wifi::{self, Air, Guard, Network, Stage, Trouble},
};

const SHORTEST: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Band {
    Wifi,
    Bluetooth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Id {
    Switch(Band),
    Part(Band, Part),
}

enum Found {
    Air(Air),
    Ether(Ether),
}

pub struct Radios {
    wake: Waker,
    air: Option<Air>,
    ether: Option<Ether>,
    wifi: Option<mpsc::Sender<wifi::Wish>>,
    bluetooth: Option<mpsc::Sender<bluetooth::Wish>>,
    rosters: [Roster; 2],
    asked: Option<Vec<u8>>,
    secret: Secret,
    sender: mpsc::Sender<Found>,
    found: mpsc::Receiver<Found>,
    #[cfg(test)]
    pub still: bool,
}

impl Band {
    pub const ALL: [Self; 2] = [Self::Wifi, Self::Bluetooth];

    fn label(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::Bluetooth => "Bluetooth",
        }
    }

    fn missing(self) -> &'static str {
        match self {
            Self::Wifi => "This computer has no Wi-Fi",
            Self::Bluetooth => "This computer has no Bluetooth",
        }
    }

    fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Wifi => ("Networks", "Looking for networks"),
            Self::Bluetooth => ("Devices", "Looking for devices that are on and nearby"),
        }
    }
}

fn describe(network: &Network, trouble: Option<Trouble>, speed: u32) -> String {
    let saved = network.known.is_some();
    match (network.stage, trouble) {
        (Stage::Joined, _) if speed > 0 => {
            format!("Connected, {}, {speed} Mbit/s", network.band())
        }
        (Stage::Joined, _) => format!("Connected, {}", network.band()),
        (Stage::Joining, _) => "Connecting".into(),
        (_, Some(Trouble::Password)) => "The password was not accepted".into(),
        (_, Some(Trouble::Reach)) => "Out of reach, move closer and try again".into(),
        (_, Some(Trouble::Other)) => "Could not connect, try again".into(),
        _ if saved => "Saved".into(),
        _ => match network.guard {
            Guard::Open => "Open, without a password".into(),
            Guard::Password | Guard::NewPassword => "Needs a password".into(),
            Guard::Company => "Needs a user name, which cannot be entered here yet".into(),
            Guard::Old => "Uses a protection that is too old to be safe".into(),
        },
    }
}

fn icon_of(sort: Sort) -> Icon {
    match sort {
        Sort::Ears => Icon::Ears,
        Sort::Keys => Icon::Keys,
        Sort::Mouse => Icon::Mouse,
        Sort::Screen => Icon::Screens,
        Sort::Other => Icon::Rune,
    }
}

impl Radios {
    pub fn new(wake: Waker) -> Self {
        let (sender, found) = mpsc::channel();
        Self {
            wake,
            air: None,
            ether: None,
            wifi: None,
            bluetooth: None,
            rosters: Default::default(),
            asked: None,
            secret: Secret::default(),
            sender,
            found,
            #[cfg(test)]
            still: false,
        }
    }

    fn reporter(&self) -> impl Fn(Found) + Send + 'static {
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        move |found| {
            if sender.send(found).is_ok() {
                wake();
            }
        }
    }

    pub fn look_at(&mut self, band: Option<Band>) {
        #[cfg(test)]
        if self.still {
            return;
        }
        self.forget();
        if band == Some(Band::Wifi) && self.wifi.is_none() {
            let tell = self.reporter();
            self.wifi = Some(wifi::serve(move |air| tell(Found::Air(air))));
        }
        if band == Some(Band::Bluetooth) && self.bluetooth.is_none() {
            let tell = self.reporter();
            self.bluetooth = Some(bluetooth::serve(move |ether| tell(Found::Ether(ether))));
        }
        self.ask_wifi(wifi::Wish::Look(band == Some(Band::Wifi)));
        self.ask_bluetooth(bluetooth::Wish::Look(band == Some(Band::Bluetooth)));
    }

    fn ask_wifi(&self, wish: wifi::Wish) {
        if let Some(wifi) = &self.wifi {
            let _ = wifi.send(wish);
        }
    }

    fn ask_bluetooth(&self, wish: bluetooth::Wish) {
        if let Some(bluetooth) = &self.bluetooth {
            let _ = bluetooth.send(wish);
        }
    }

    fn forget(&mut self) {
        self.asked = None;
        self.secret = Secret::default();
    }

    pub fn on(&self, band: Band) -> Option<bool> {
        match band {
            Band::Wifi => self.air.as_ref()?.on,
            Band::Bluetooth => self.ether.as_ref()?.on,
        }
    }

    fn network(&self, ssid: &[u8]) -> Option<&Network> {
        let air = self.air.as_ref()?;
        air.networks.iter().find(|network| network.ssid == ssid)
    }

    fn asked(&self) -> Option<&Network> {
        let network = self.network(self.asked.as_deref()?)?;
        (network.stage == Stage::Idle).then_some(network)
    }

    pub fn is_writing(&self) -> bool {
        self.asked().is_some()
    }

    fn is_ready(&self) -> bool {
        self.asked().is_some_and(|network| match network.guard {
            Guard::NewPassword => !self.secret.is_empty(),
            _ => self.secret.letters() >= SHORTEST,
        })
    }

    pub fn learn(&mut self) -> bool {
        let mut news = false;
        while let Ok(found) = self.found.try_recv() {
            news = true;
            match found {
                Found::Air(air) => self.learn_air(air),
                Found::Ether(ether) => self.ether = Some(ether),
            }
        }
        news
    }

    fn learn_air(&mut self, air: Air) {
        let known = self.air.as_ref().and_then(|air| air.trouble.as_ref());
        let fresh = air.trouble.clone().filter(|now| Some(now) != known);
        self.air = Some(air);
        if let Some((ssid, trouble)) = fresh
            && trouble != Trouble::Reach
            && self
                .network(&ssid)
                .is_some_and(|network| network.guard.wants_password())
        {
            self.forget();
            self.asked = Some(ssid);
        }
    }

    fn entries(&self, band: Band) -> Option<Vec<Entry>> {
        if self.on(band) != Some(true) {
            return None;
        }
        match band {
            Band::Wifi => {
                let air = self.air.as_ref()?;
                let asked = self.asked().map(|network| &network.ssid);
                let entry = |network: &Network| {
                    let trouble = air.trouble.as_ref();
                    let trouble = trouble.filter(|(ssid, _)| *ssid == network.ssid);
                    Entry {
                        id: network.name(),
                        title: network.name(),
                        detail: describe(network, trouble.map(|(_, it)| *it), air.speed),
                        sign: Sign::Waves(network.level()),
                        on: network.stage == Stage::Joined,
                        busy: network.stage == Stage::Joining,
                        drawer: if asked == Some(&network.ssid) {
                            Drawer::Secret
                        } else {
                            Drawer::Shut
                        },
                    }
                };
                Some(air.networks.iter().map(entry).collect())
            }
            Band::Bluetooth => {
                let ether = self.ether.as_ref()?;
                Some(
                    ether
                        .devices
                        .iter()
                        .map(|it| device_entry(ether, it))
                        .collect(),
                )
            }
        }
    }

    pub fn is_open(&self, id: Id) -> bool {
        match id {
            Id::Switch(band) => self.on(band).is_some(),
            Id::Part(band, part) => {
                let ready = part != Part::Go || band != Band::Wifi || self.is_ready();
                ready && self.rosters[band as usize].is_open(part)
            }
        }
    }

    pub fn act(&mut self, id: Id, value: f32) {
        match id {
            Id::Switch(Band::Wifi) => self.ask_wifi(wifi::Wish::Switch(value > 0.5)),
            Id::Switch(Band::Bluetooth) => {
                self.ask_bluetooth(bluetooth::Wish::Switch(value > 0.5));
            }
            Id::Part(Band::Wifi, part) => self.act_wifi(part),
            Id::Part(Band::Bluetooth, part) => match part {
                Part::Line(key) | Part::Leave(key) => {
                    if let Some(path) = self.rosters[Band::Bluetooth as usize].id_of(key) {
                        self.ask_bluetooth(bluetooth::Wish::Tap(path.into()));
                    }
                }
                Part::Go => self.ask_bluetooth(bluetooth::Wish::Answer(true)),
                Part::Stop => self.ask_bluetooth(bluetooth::Wish::Answer(false)),
                Part::Field => {}
            },
        }
    }

    fn act_wifi(&mut self, part: Part) {
        match part {
            Part::Leave(_) => self.ask_wifi(wifi::Wish::Leave),
            Part::Go => self.send_secret(),
            Part::Field | Part::Stop => {}
            Part::Line(key) => {
                let Some(name) = self.rosters[Band::Wifi as usize].id_of(key) else {
                    return;
                };
                let air = self.air.as_ref();
                let mut networks = air.iter().flat_map(|air| &air.networks);
                let Some(network) = networks.find(|network| network.name() == name) else {
                    return;
                };
                if network.stage != Stage::Idle {
                    return;
                }
                let ssid = network.ssid.clone();
                let open = self.asked.as_ref() == Some(&ssid);
                let ready = network.known.is_some() || network.guard == Guard::Open;
                let asks = network.guard.wants_password();
                self.forget();
                if open {
                    return;
                }
                if ready {
                    self.ask_wifi(wifi::Wish::Join(ssid, None));
                } else if asks {
                    self.asked = Some(ssid);
                }
            }
        }
    }

    fn send_secret(&mut self) {
        if self.is_ready()
            && let Some(ssid) = self.asked.take()
        {
            let secret = std::mem::take(&mut self.secret);
            self.ask_wifi(wifi::Wish::Join(ssid, Some(secret)));
        }
    }

    pub fn write(&mut self, words: &str) {
        self.secret.push(words);
    }

    pub fn key(&mut self, key: Key) -> bool {
        if !self.is_writing() {
            return false;
        }
        match key {
            Key::Letter(letter) => self.write(letter.encode_utf8(&mut [0; 4])),
            Key::Space => self.write(" "),
            Key::Erase => self.secret.erase(),
            Key::Press if !self.secret.is_empty() => self.send_secret(),
            Key::Close => self.forget(),
            _ => return false,
        }
        true
    }

    pub fn sketch<Outer: Copy>(
        &mut self,
        sketch: &mut Sketch<Outer>,
        band: Band,
        lift: impl Fn(Id) -> Outer,
    ) {
        let known = match band {
            Band::Wifi => self.air.is_some(),
            Band::Bluetooth => self.ether.is_some(),
        };
        if known {
            let on = self.on(band);
            sketch.card(|sketch| match on {
                Some(_) => {
                    let id = lift(Id::Switch(band));
                    sketch.setting(id, Kind::Switch, band.label(), "");
                }
                None => sketch.fact(band.missing(), "", true),
            });
        }
        let entries = self.entries(band);
        let roster = &mut self.rosters[band as usize];
        roster.sketch(sketch, entries, |part| lift(Id::Part(band, part)));
    }

    pub fn step(&mut self, elapsed: f32) {
        for roster in &mut self.rosters {
            roster.step(elapsed);
        }
    }

    pub fn settled(&self, band: Option<Band>) -> bool {
        band.is_none_or(|band| self.rosters[band as usize].settled())
    }

    pub fn draw(&self, sheet: &mut Sheet, band: Band, heat: impl Fn(Id) -> f32, around: Rgba) {
        let typed = Typed {
            letters: self.secret.letters(),
            ready: self.is_ready(),
        };
        let heat = |part| heat(Id::Part(band, part)).clamp(0.0, 1.0);
        self.rosters[band as usize].draw(sheet, heat, around, band.words(), typed);
    }

    #[cfg(test)]
    pub fn pretend(&mut self, air: Air, ether: Ether) -> [mpsc::Receiver<String>; 2] {
        self.sender.send(Found::Air(air)).unwrap();
        self.sender.send(Found::Ether(ether)).unwrap();
        let (wifi, wishes) = mpsc::channel();
        let (told, first) = mpsc::channel();
        self.wifi = Some(wifi);
        std::thread::spawn(move || {
            for wish in wishes {
                let words = match wish {
                    wifi::Wish::Look(_) => continue,
                    wifi::Wish::Switch(on) => format!("switch {on}"),
                    wifi::Wish::Join(ssid, secret) => format!(
                        "join {} {}",
                        String::from_utf8_lossy(&ssid),
                        secret.map_or(String::new(), |secret| secret.words().into())
                    ),
                    wifi::Wish::Leave => "leave".into(),
                };
                told.send(words).unwrap();
            }
        });
        let (bluetooth, wishes) = mpsc::channel();
        let (told, second) = mpsc::channel();
        self.bluetooth = Some(bluetooth);
        std::thread::spawn(move || {
            for wish in wishes {
                let words = match wish {
                    bluetooth::Wish::Look(_) => continue,
                    bluetooth::Wish::Switch(on) => format!("switch {on}"),
                    bluetooth::Wish::Tap(path) => format!("tap {path}"),
                    bluetooth::Wish::Answer(yes) => format!("answer {yes}"),
                };
                told.send(words).unwrap();
            }
        });
        [first, second]
    }
}

fn device_entry(ether: &Ether, device: &bluetooth::Device) -> Entry {
    let trouble = ether.trouble.as_ref();
    let trouble = trouble.filter(|(path, _)| *path == device.path);
    let code = ether.code.as_ref().filter(|code| code.path == device.path);
    let detail = match (device.busy, device.connected, trouble) {
        (true, true, _) => "Disconnecting".into(),
        (true, false, _) if device.paired => "Connecting".into(),
        (true, false, _) => "Pairing".into(),
        (_, true, _) => match device.battery {
            Some(battery) => format!("Connected, battery {battery}%"),
            None => "Connected".into(),
        },
        (_, _, Some((_, true))) => "Could not connect, is it on and nearby?".into(),
        (_, _, Some((_, false))) => "Could not pair, is it in pairing mode?".into(),
        _ if device.paired => "Paired".into(),
        _ => "New".into(),
    };
    let drawer = code.map_or(Drawer::Shut, |code| Drawer::Code {
        words: match (code.asks, code.digits.as_str()) {
            (true, "") => "Pair with this device?".into(),
            (true, digits) => format!("Does it show {digits}?"),
            (false, digits) => format!("Type {digits} on it, then press Enter"),
        },
        asks: code.asks,
    });
    Entry {
        id: device.path.clone(),
        title: device.name.clone(),
        detail,
        sign: Sign::Icon(icon_of(device.sort)),
        on: device.connected,
        busy: device.busy,
        drawer,
    }
}
