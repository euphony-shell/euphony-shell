use std::{
    collections::HashMap,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Instant,
};

use zbus::{
    Connection, MatchRule, Message, OwnedObjectPath, OwnedVariant, Variant, connection::Builder,
    message::Type,
};

use crate::{
    agent::Secret,
    bus::{self, Objects, Properties},
    config::{RADIO_PATIENCE, RADIO_SETTLES, WIFI_SCAN},
    music::hear,
};

const SERVICE: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop";
const MANAGER: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const RADIO: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const KNOWN: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const WIRELESS: &str = "802-11-wireless";
const SECURITY: &str = "802-11-wireless-security";

const PRIVATE: u32 = 0x1;
const BY_PASSWORD: u32 = 0x100;
const BY_COMPANY: u32 = 0x200;
const BY_NEW_PASSWORD: u32 = 0x400;

const PREPARES: u32 = 40;
const ACTIVATED: u32 = 100;
const FAILED: u32 = 120;
const NO_SECRETS: u32 = 7;
const OUT_OF_REACH: u32 = 53;
const JOINED: u32 = 2;
const ENDED: u32 = 4;
const ENDED_WITHOUT_SECRETS: [u32; 2] = [9, 10];

type Settings = HashMap<String, Properties>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guard {
    Open,
    Password,
    NewPassword,
    Company,
    Old,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Idle,
    Joining,
    Joined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Password,
    Reach,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    pub ssid: Vec<u8>,
    pub strength: u32,
    pub frequency: u32,
    pub guard: Guard,
    pub known: Option<String>,
    pub stage: Stage,
    point: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Air {
    pub on: Option<bool>,
    pub networks: Vec<Network>,
    pub trouble: Option<(Vec<u8>, Trouble)>,
    pub speed: u32,
    device: Option<String>,
}

pub enum Wish {
    Look(bool),
    Switch(bool),
    Join(Vec<u8>, Option<Secret>),
    Leave,
}

enum Heard {
    Wish(Wish),
    Signal(Message),
    Over,
}

struct Attempt {
    ssid: Vec<u8>,
    active: String,
    made: Option<String>,
    reason: u32,
    over: Option<bool>,
}

struct Desk {
    connection: Connection,
    names: HashMap<String, Vec<u8>>,
    air: Air,
    attempt: Option<Attempt>,
    trouble: Option<(Vec<u8>, Trouble)>,
}

impl Guard {
    fn of(point: &Properties) -> Self {
        let number = |name| bus::number(point, name).unwrap_or(0);
        let ways = number("WpaFlags") | number("RsnFlags");
        if ways & BY_PASSWORD != 0 {
            Self::Password
        } else if ways & BY_NEW_PASSWORD != 0 {
            Self::NewPassword
        } else if ways & BY_COMPANY != 0 {
            Self::Company
        } else if number("Flags") & PRIVATE != 0 {
            Self::Old
        } else {
            Self::Open
        }
    }

    fn method(self) -> Option<&'static str> {
        match self {
            Self::Password => Some("wpa-psk"),
            Self::NewPassword => Some("sae"),
            Self::Open | Self::Company | Self::Old => None,
        }
    }

    pub fn wants_password(self) -> bool {
        self.method().is_some()
    }
}

impl Network {
    pub fn name(&self) -> String {
        String::from_utf8_lossy(&self.ssid).into_owned()
    }

    pub fn level(&self) -> usize {
        match self.strength {
            0..30 => 0,
            30..55 => 1,
            55..75 => 2,
            _ => 3,
        }
    }

    pub fn band(&self) -> &'static str {
        match self.frequency {
            0..3000 => "2.4 GHz",
            3000..5925 => "5 GHz",
            _ => "6 GHz",
        }
    }

    fn place(&self) -> (u8, usize, String) {
        let stage = match self.stage {
            Stage::Joined => 0,
            Stage::Joining => 1,
            Stage::Idle if self.known.is_some() => 2,
            Stage::Idle => 3,
        };
        (stage, 3 - self.level(), self.name().to_lowercase())
    }
}

fn read(objects: &Objects, names: &HashMap<String, Vec<u8>>) -> Air {
    let part = |path: &str, interface: &str| {
        let found = objects.iter().find(|(other, _)| other.as_str() == path);
        found.and_then(|(_, parts)| parts.get(interface))
    };
    let mut radios = objects
        .iter()
        .filter_map(|(path, parts)| Some((path.as_str(), parts.get(RADIO)?, parts.get(DEVICE)?)));
    let manager = part(MANAGER, SERVICE);
    let Some((path, radio, device)) = radios.next() else {
        return Air::default();
    };
    let on = manager.is_some_and(|manager| {
        bus::flag(manager, "WirelessEnabled") && bus::flag(manager, "WirelessHardwareEnabled")
    });
    let state = bus::number(device, "State").unwrap_or(0);
    let used = bus::path(radio, "ActiveAccessPoint");
    let stage = match state {
        ACTIVATED => Stage::Joined,
        PREPARES..ACTIVATED => Stage::Joining,
        _ => Stage::Idle,
    };
    let fitting = bus::paths(device, "AvailableConnections");
    let known = |ssid: &[u8]| {
        let mut same: Vec<&String> = names
            .iter()
            .filter(|(_, name)| name.as_slice() == ssid)
            .map(|(path, _)| path)
            .collect();
        same.sort_by_key(|path| (!fitting.contains(path), path.to_string()));
        same.first().map(ToString::to_string)
    };
    let mut networks: Vec<Network> = Vec::new();
    for point in bus::paths(radio, "AccessPoints") {
        let Some(facts) = part(&point, POINT).filter(|_| on) else {
            continue;
        };
        let ssid = bus::bytes(facts, "Ssid");
        if ssid.iter().all(|byte| *byte == 0) {
            continue;
        }
        let here = used.as_ref() == Some(&point);
        let network = Network {
            strength: bus::number(facts, "Strength").unwrap_or(0),
            frequency: bus::number(facts, "Frequency").unwrap_or(0),
            guard: Guard::of(facts),
            known: known(&ssid),
            stage: if here { stage } else { Stage::Idle },
            ssid,
            point,
        };
        let same = |other: &&mut Network| other.ssid == network.ssid;
        match networks.iter_mut().find(same) {
            Some(other) => {
                let better = other.stage == Stage::Idle && network.strength > other.strength;
                if better || network.stage != Stage::Idle {
                    *other = network;
                }
            }
            None => networks.push(network),
        }
    }
    networks.sort_by_cached_key(Network::place);
    Air {
        on: Some(on),
        networks,
        trouble: None,
        speed: bus::number(radio, "Bitrate").unwrap_or(0) / 1000,
        device: Some(path.to_owned()),
    }
}

fn verdict(reason: u32) -> Trouble {
    match reason {
        NO_SECRETS => Trouble::Password,
        OUT_OF_REACH => Trouble::Reach,
        _ => Trouble::Other,
    }
}

impl Attempt {
    fn hear(&mut self, message: &Message, device: Option<&str>) {
        let header = message.header();
        let is = |member: &str| header.member().is_some_and(|name| name.as_str() == member);
        let Some(path) = header.path().filter(|_| is("StateChanged")) else {
            return;
        };
        if path.as_str() == self.active {
            let Ok((state, reason)) = message.body().deserialize::<(u32, u32)>() else {
                return;
            };
            if state == ENDED && ENDED_WITHOUT_SECRETS.contains(&reason) {
                self.reason = NO_SECRETS;
            }
            match state {
                JOINED => self.over = Some(true),
                ENDED => self.over = Some(false),
                _ => {}
            }
        } else if Some(path.as_str()) == device
            && let Ok((FAILED, _, reason)) = message.body().deserialize::<(u32, u32, u32)>()
        {
            self.reason = reason;
        }
    }
}

impl Desk {
    async fn open(tell: &mpsc::Sender<Heard>) -> zbus::Result<Self> {
        let connection = Builder::system()
            .method_timeout(RADIO_PATIENCE)
            .build()
            .await?;
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(SERVICE)
            .build()?;
        let mut messages = hear(&connection, &[rule]).await?;
        let tell = tell.clone();
        thread::spawn(move || {
            while let Some(message) = zbus::block_on(messages.next()) {
                if tell.send(Heard::Signal(message)).is_err() {
                    return;
                }
            }
        });
        Ok(Self {
            connection,
            names: HashMap::new(),
            air: Air::default(),
            attempt: None,
            trouble: None,
        })
    }

    async fn call<Body>(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        body: &Body,
    ) -> zbus::Result<Message>
    where
        Body: zbus::export::serde::Serialize + zbus::DynamicType,
    {
        let service = Some(SERVICE);
        self.connection
            .call_method(service, path, Some(interface), method, body)
            .await
    }

    async fn refresh(&mut self) -> zbus::Result<()> {
        let objects = bus::objects(&self.connection, SERVICE, ROOT).await?;
        let saved = objects
            .iter()
            .filter(|(_, parts)| parts.contains_key(KNOWN));
        let saved: Vec<String> = saved.map(|(path, _)| path.to_string()).collect();
        self.names.retain(|path, _| saved.contains(path));
        for path in saved {
            if !self.names.contains_key(&path) {
                let name = self.settings_of(&path).await.map(|settings| {
                    let wireless = settings.get(WIRELESS);
                    wireless.map_or_else(Vec::new, |wireless| bus::bytes(wireless, "ssid"))
                });
                self.names.insert(path, name.unwrap_or_default());
            }
        }
        self.air = read(&objects, &self.names);
        Ok(())
    }

    async fn settings_of(&self, path: &str) -> zbus::Result<Settings> {
        let answer = self.call(path, KNOWN, "GetSettings", &()).await?;
        answer.body().deserialize()
    }

    async fn scan(&self) {
        let nothing = HashMap::<&str, Variant<'_>>::new();
        if let Some(device) = &self.air.device
            && let Err(error) = self.call(device, RADIO, "RequestScan", &nothing).await
        {
            eprintln!("cannot look for networks now: {error}");
        }
    }

    async fn join(&mut self, ssid: Vec<u8>, secret: Option<Secret>) -> zbus::Result<()> {
        self.trouble = None;
        let network = self.air.networks.iter().find(|it| it.ssid == ssid);
        let (Some(network), Some(device)) = (network.cloned(), self.air.device.clone()) else {
            return Ok(());
        };
        let device = OwnedObjectPath::try_from(device)?;
        let point = OwnedObjectPath::try_from(network.point.as_str())?;
        let lock = |secret: &Secret, method: &str| -> zbus::Result<Properties> {
            Ok(HashMap::from([
                (
                    "key-mgmt".into(),
                    OwnedVariant::try_from(Variant::from(method))?,
                ),
                (
                    "psk".into(),
                    OwnedVariant::try_from(Variant::from(secret.words()))?,
                ),
            ]))
        };
        let (active, made) = match &network.known {
            Some(known) => {
                if let (Some(secret), Some(method)) = (&secret, network.guard.method()) {
                    let mut settings = self.settings_of(known).await?;
                    let security = settings.entry(SECURITY.into()).or_default();
                    security.extend(lock(secret, method)?);
                    self.call(known, KNOWN, "Update", &settings).await?;
                }
                let known = OwnedObjectPath::try_from(known.as_str())?;
                let wish = (known, device, point);
                let answer = self
                    .call(MANAGER, SERVICE, "ActivateConnection", &wish)
                    .await?;
                (bus::made(&answer)?.to_string(), None)
            }
            None => {
                let mut settings = Settings::new();
                if let (Some(secret), Some(method)) = (&secret, network.guard.method()) {
                    settings.insert(SECURITY.into(), lock(secret, method)?);
                }
                let wish = (settings, device, point);
                let answer = self
                    .call(MANAGER, SERVICE, "AddAndActivateConnection", &wish)
                    .await?;
                let (made, active): (OwnedObjectPath, OwnedObjectPath) =
                    answer.body().deserialize()?;
                (active.to_string(), Some(made.to_string()))
            }
        };
        self.attempt = Some(Attempt {
            ssid,
            active,
            made,
            reason: 0,
            over: None,
        });
        Ok(())
    }

    async fn conclude(&mut self) {
        let Some(attempt) = self.attempt.take_if(|attempt| attempt.over.is_some()) else {
            return;
        };
        if attempt.over == Some(true) {
            return;
        }
        if let Some(made) = attempt.made
            && let Err(error) = self.call(&made, KNOWN, "Delete", &()).await
        {
            eprintln!("a network that failed is still remembered: {error}");
        }
        self.trouble = Some((attempt.ssid, verdict(attempt.reason)));
    }

    async fn leave(&self) -> zbus::Result<()> {
        if let Some(device) = &self.air.device {
            self.call(device, DEVICE, "Disconnect", &()).await?;
        }
        Ok(())
    }

    async fn obey(&mut self, wish: Wish) {
        let done = match wish {
            Wish::Look(_) => Ok(()),
            Wish::Switch(on) => {
                let name = (SERVICE, "WirelessEnabled");
                bus::set(&self.connection, SERVICE, MANAGER, name, on).await
            }
            Wish::Join(ssid, secret) => {
                let wanted = ssid.clone();
                let begun = self.join(ssid, secret).await;
                if begun.is_err() {
                    self.trouble = Some((wanted, Trouble::Other));
                }
                begun
            }
            Wish::Leave => {
                self.trouble = None;
                self.leave().await
            }
        };
        if let Err(error) = done {
            eprintln!("the Wi-Fi did not change: {error}");
        }
    }

    fn seen(&self) -> Air {
        let mut air = self.air.clone();
        air.trouble.clone_from(&self.trouble);
        if let Some(attempt) = &self.attempt {
            for network in &mut air.networks {
                if network.ssid == attempt.ssid && network.stage == Stage::Idle {
                    network.stage = Stage::Joining;
                }
            }
            air.networks.sort_by_cached_key(Network::place);
        }
        air
    }

    fn follow(mut self, heard: &mpsc::Receiver<Heard>, report: impl Fn(Air)) {
        let mut due: Option<Instant> = None;
        let mut scan: Option<Instant> = None;
        loop {
            let next = [due, scan].into_iter().flatten().min();
            let rest = next.map(|next| next.saturating_duration_since(Instant::now()));
            let event = match rest {
                Some(rest) => heard.recv_timeout(rest),
                None => heard.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let soon = Instant::now() + RADIO_SETTLES;
            match event {
                Ok(Heard::Wish(wish)) => {
                    if let Wish::Look(looks) = wish {
                        scan = looks.then(|| Instant::now() + RADIO_SETTLES * 2);
                    }
                    zbus::block_on(self.obey(wish));
                    due = Some(Instant::now());
                }
                Ok(Heard::Signal(message)) => {
                    if let Some(attempt) = &mut self.attempt {
                        attempt.hear(&message, self.air.device.as_deref());
                    }
                    if scan.is_some() || self.attempt.is_some() {
                        due.get_or_insert(soon);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Heard::Over) | Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            if due.is_some_and(|due| due <= now) {
                due = None;
                zbus::block_on(self.conclude());
                if let Err(error) = zbus::block_on(self.refresh()) {
                    eprintln!("the networks are unknown: {error}");
                    self.air = Air::default();
                }
                report(self.seen());
            }
            if scan.is_some_and(|scan| scan <= now) {
                scan = Some(now + WIFI_SCAN);
                if self.air.on == Some(true) {
                    zbus::block_on(self.scan());
                }
            }
        }
    }
}

pub fn serve(report: impl Fn(Air) + Send + 'static) -> mpsc::Sender<Wish> {
    let (wishes, wished) = mpsc::channel();
    let (tell, heard) = mpsc::channel();
    let teller = tell.clone();
    thread::spawn(move || {
        for wish in wished {
            if teller.send(Heard::Wish(wish)).is_err() {
                return;
            }
        }
        let _ = teller.send(Heard::Over);
    });
    thread::spawn(move || match zbus::block_on(Desk::open(&tell)) {
        Ok(desk) => desk.follow(&heard, report),
        Err(error) => {
            eprintln!("the Wi-Fi cannot be reached: {error}");
            report(Air::default());
        }
    });
    wishes
}

#[cfg(test)]
impl Air {
    pub fn pretended(networks: &[Network]) -> Self {
        Self {
            on: Some(true),
            networks: networks.to_vec(),
            ..Self::default()
        }
    }
}

#[cfg(test)]
pub fn pretended(name: &str, strength: u32, guard: Guard, stage: Stage) -> Network {
    Network {
        ssid: name.into(),
        strength,
        frequency: 5180,
        guard,
        known: (stage != Stage::Idle).then(|| "/known".into()),
        stage,
        point: format!("/point/{name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
        OwnedVariant::try_from(value.into()).unwrap()
    }

    fn path(path: &str) -> OwnedObjectPath {
        OwnedObjectPath::try_from(path).unwrap()
    }

    fn list(paths: &[&str]) -> OwnedVariant {
        let paths: Vec<_> = paths.iter().map(|it| path(it).into_inner()).collect();
        value(paths)
    }

    fn point(name: &str, strength: u8, flags: (u32, u32)) -> HashMap<String, Properties> {
        let facts = HashMap::from([
            ("Ssid".into(), value(name.as_bytes().to_vec())),
            ("Strength".into(), value(strength)),
            ("Frequency".into(), value(5180_u32)),
            ("Flags".into(), value(flags.0)),
            ("WpaFlags".into(), value(0_u32)),
            ("RsnFlags".into(), value(flags.1)),
        ]);
        HashMap::from([(POINT.into(), facts)])
    }

    fn world(state: u32) -> Objects {
        let manager = HashMap::from([
            ("WirelessEnabled".into(), value(true)),
            ("WirelessHardwareEnabled".into(), value(true)),
        ]);
        let device = HashMap::from([
            ("State".into(), value(state)),
            ("AvailableConnections".into(), list(&["/saved/2"])),
        ]);
        let radio = HashMap::from([
            ("AccessPoints".into(), list(&["/a", "/b", "/c", "/d", "/e"])),
            ("ActiveAccessPoint".into(), value(path("/b").into_inner())),
            ("Bitrate".into(), value(866_000_u32)),
        ]);
        HashMap::from([
            (path(MANAGER), HashMap::from([(SERVICE.into(), manager)])),
            (
                path("/radio"),
                HashMap::from([(DEVICE.into(), device), (RADIO.into(), radio)]),
            ),
            (path("/a"), point("Home", 90, (1, 0x100))),
            (path("/b"), point("Home", 60, (1, 0x100))),
            (path("/c"), point("Cafe", 80, (0, 0))),
            (path("/d"), point("Office", 40, (1, 0x200))),
            (path("/e"), point("\0\0", 99, (0, 0))),
        ])
    }

    #[test]
    fn one_line_stands_for_a_network_with_many_radios() {
        let names = HashMap::from([
            ("/saved/1".to_owned(), b"Home".to_vec()),
            ("/saved/2".to_owned(), b"Home".to_vec()),
        ]);
        let air = read(&world(ACTIVATED), &names);
        let names: Vec<_> = air.networks.iter().map(Network::name).collect();
        assert_eq!(names, ["Home", "Cafe", "Office"]);
        let home = &air.networks[0];
        assert_eq!((home.stage, home.strength), (Stage::Joined, 60));
        assert_eq!(home.known.as_deref(), Some("/saved/2"));
        assert_eq!((home.band(), air.speed), ("5 GHz", 866));
        let guards: Vec<_> = air.networks.iter().map(|it| it.guard).collect();
        assert_eq!(guards, [Guard::Password, Guard::Open, Guard::Company]);
        let air = read(&world(50), &HashMap::new());
        assert_eq!(air.networks[0].stage, Stage::Joining);
        assert_eq!(read(&Objects::new(), &HashMap::new()), Air::default());
    }

    #[test]
    fn a_refused_password_is_told_apart() {
        assert_eq!(verdict(7), Trouble::Password);
        assert_eq!(verdict(53), Trouble::Reach);
        assert_eq!(verdict(5), Trouble::Other);
    }
}
