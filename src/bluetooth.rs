use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Instant,
};

use zbus::{
    Connection, DBusError, MatchRule, OwnedObjectPath, connection::Builder, interface,
    message::Type,
};

use crate::{
    bus::{self, Objects, Properties},
    config::{RADIO_PATIENCE, RADIO_SETTLES},
    later::Later,
    music::hear,
};

const SERVICE: &str = "org.bluez";
const ROOT: &str = "/";
const AGENTS: &str = "/org/bluez";
const AGENT: &str = "/org/euphony/pairing";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const KEEPER: &str = "org.bluez.AgentManager1";
const ABILITY: &str = "DisplayYesNo";
const CANCELED: [&str; 2] = [
    "org.bluez.Error.AuthenticationCanceled",
    "org.bluez.Error.AuthenticationRejected",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Ears,
    Keys,
    Mouse,
    Screen,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub sort: Sort,
    pub paired: bool,
    pub connected: bool,
    pub busy: bool,
    pub battery: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    pub path: String,
    pub digits: String,
    pub asks: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ether {
    pub on: Option<bool>,
    pub devices: Vec<Device>,
    pub trouble: Option<(String, bool)>,
    pub code: Option<Code>,
    adapter: Option<String>,
}

pub enum Wish {
    Look(bool),
    Switch(bool),
    Tap(String),
    Answer(bool),
}

enum Heard {
    Wish(Wish),
    Changed,
    Code(Option<Code>),
    Done(String, bool, zbus::Result<()>),
    Over,
}

#[derive(Debug, DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum Refusal {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
}

#[derive(Default)]
struct Talk {
    with: Option<String>,
    answer: Option<Later<bool>>,
    refused: bool,
}

struct Agent {
    talk: Arc<Mutex<Talk>>,
    tell: mpsc::Sender<Heard>,
}

struct Desk {
    connection: Connection,
    tell: mpsc::Sender<Heard>,
    talk: Arc<Mutex<Talk>>,
    ether: Ether,
    busy: Vec<String>,
    looks: bool,
    searching: bool,
}

impl Agent {
    fn show(&self, device: &OwnedObjectPath, digits: String, asks: bool) -> Result<(), Refusal> {
        let talk = self.talk.lock().unwrap();
        if talk.with.as_deref() != Some(device.as_str()) {
            return Err(Refusal::Rejected("nobody asked for this device".into()));
        }
        let _ = self.tell.send(Heard::Code(Some(Code {
            path: device.to_string(),
            digits,
            asks,
        })));
        Ok(())
    }

    async fn ask(&self, device: &OwnedObjectPath, digits: String) -> Result<(), Refusal> {
        self.show(device, digits, true)?;
        let answer = Later::default();
        self.talk.lock().unwrap().answer = Some(answer.clone());
        let allowed = answer.await;
        let _ = self.tell.send(Heard::Code(None));
        if allowed {
            Ok(())
        } else {
            Err(Refusal::Rejected("the code was not confirmed".into()))
        }
    }
}

#[interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {}

    fn display_pin_code(&self, device: OwnedObjectPath, code: String) -> Result<(), Refusal> {
        self.show(&device, code, false)
    }

    fn display_passkey(
        &self,
        device: OwnedObjectPath,
        code: u32,
        _entered: u16,
    ) -> Result<(), Refusal> {
        self.show(&device, format!("{code:06}"), false)
    }

    async fn request_confirmation(
        &self,
        device: OwnedObjectPath,
        code: u32,
    ) -> Result<(), Refusal> {
        self.ask(&device, format!("{code:06}")).await
    }

    async fn request_authorization(&self, device: OwnedObjectPath) -> Result<(), Refusal> {
        self.ask(&device, String::new()).await
    }

    fn authorize_service(&self, device: OwnedObjectPath, _service: String) -> Result<(), Refusal> {
        let talk = self.talk.lock().unwrap();
        if talk.with.as_deref() == Some(device.as_str()) {
            Ok(())
        } else {
            Err(Refusal::Rejected("nobody asked for this device".into()))
        }
    }

    fn cancel(&self) {
        if let Some(answer) = self.talk.lock().unwrap().answer.take() {
            answer.finish(false);
        }
        let _ = self.tell.send(Heard::Code(None));
    }
}

fn sort_of(icon: &str) -> Sort {
    match icon {
        "input-keyboard" => Sort::Keys,
        "input-mouse" | "input-tablet" => Sort::Mouse,
        "phone" | "computer" | "video-display" => Sort::Screen,
        _ if icon.starts_with("audio-") => Sort::Ears,
        _ => Sort::Other,
    }
}

fn read(objects: &Objects, busy: &[String]) -> Ether {
    let adapters = objects
        .iter()
        .filter_map(|(path, parts)| Some((path.as_str(), parts.get(ADAPTER)?)));
    let Some((adapter, radio)) = adapters.min_by_key(|(path, _)| *path) else {
        return Ether::default();
    };
    let on = bus::flag(radio, "Powered");
    let device = |path: &OwnedObjectPath, facts: &Properties, battery: Option<u32>| {
        let is = |name| bus::flag(facts, name);
        let (paired, connected) = (is("Paired"), is("Connected"));
        let near = facts.contains_key("Name") && facts.contains_key("RSSI");
        let shown = !is("Blocked") && (paired || connected || near);
        shown.then(|| Device {
            path: path.to_string(),
            name: bus::words(facts, "Alias").unwrap_or_default(),
            sort: sort_of(&bus::words(facts, "Icon").unwrap_or_default()),
            paired,
            connected,
            busy: busy.iter().any(|other| other == path.as_str()),
            battery: battery.filter(|_| connected),
        })
    };
    let ours = |facts: &Properties| bus::path(facts, "Adapter").as_deref() == Some(adapter);
    let mut devices: Vec<Device> = objects
        .iter()
        .filter_map(|(path, parts)| {
            let facts = parts.get(DEVICE).filter(|facts| on && ours(facts))?;
            let battery = parts.get(BATTERY);
            let battery = battery.and_then(|battery| bus::number(battery, "Percentage"));
            device(path, facts, battery)
        })
        .collect();
    devices.sort_by_cached_key(|it| {
        let place = (!it.connected, !it.paired, it.name.to_lowercase());
        (place, it.path.clone())
    });
    Ether {
        on: Some(on),
        devices,
        trouble: None,
        code: None,
        adapter: Some(adapter.to_owned()),
    }
}

async fn tap(
    connection: &Connection,
    path: &str,
    connected: bool,
    paired: bool,
) -> zbus::Result<()> {
    let call = async |method: &str| {
        connection
            .call_method(Some(SERVICE), path, Some(DEVICE), method, &())
            .await
            .map(drop)
    };
    if connected {
        return call("Disconnect").await;
    }
    if !paired {
        call("Pair").await?;
        bus::set(connection, SERVICE, path, (DEVICE, "Trusted"), true).await?;
    }
    call("Connect").await
}

fn was_canceled(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::MethodError(name, _, _) if CANCELED.contains(&name.as_str()))
}

impl Desk {
    async fn open(tell: &mpsc::Sender<Heard>) -> zbus::Result<Self> {
        let talk = Arc::<Mutex<Talk>>::default();
        let agent = Agent {
            talk: talk.clone(),
            tell: tell.clone(),
        };
        let connection = Builder::system()
            .serve_at(AGENT, agent)
            .method_timeout(RADIO_PATIENCE)
            .build()
            .await?;
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(SERVICE)
            .build()?;
        let mut messages = hear(&connection, &[rule]).await?;
        let teller = tell.clone();
        thread::spawn(move || {
            while zbus::block_on(messages.next()).is_some() {
                if teller.send(Heard::Changed).is_err() {
                    return;
                }
            }
        });
        let agent = (OwnedObjectPath::try_from(AGENT)?, ABILITY);
        connection
            .call_method(Some(SERVICE), AGENTS, Some(KEEPER), "RegisterAgent", &agent)
            .await?;
        Ok(Self {
            connection,
            tell: tell.clone(),
            talk,
            ether: Ether::default(),
            busy: Vec::new(),
            looks: false,
            searching: false,
        })
    }

    async fn refresh(&mut self) -> zbus::Result<()> {
        let objects = bus::objects(&self.connection, SERVICE, ROOT).await?;
        let (trouble, code) = (self.ether.trouble.take(), self.ether.code.take());
        self.ether = Ether {
            trouble,
            code,
            ..read(&objects, &self.busy)
        };
        Ok(())
    }

    async fn search(&mut self) {
        let wanted = self.looks && self.ether.on == Some(true);
        let Some(adapter) = self.ether.adapter.as_deref() else {
            self.searching = false;
            return;
        };
        if wanted == self.searching {
            return;
        }
        self.searching = wanted;
        if self.ether.on != Some(true) {
            return;
        }
        let method = if wanted {
            "StartDiscovery"
        } else {
            "StopDiscovery"
        };
        let asked = self
            .connection
            .call_method(Some(SERVICE), adapter, Some(ADAPTER), method, &())
            .await;
        if let Err(error) = asked {
            eprintln!("cannot look for Bluetooth devices: {error}");
        }
    }

    fn tap(&mut self, path: String) {
        let device = self.ether.devices.iter().find(|it| it.path == path);
        let Some(device) = device.filter(|_| !self.busy.contains(&path)) else {
            return;
        };
        let (connected, paired) = (device.connected, device.paired);
        self.ether.trouble = None;
        self.busy.push(path.clone());
        if !paired {
            self.talk.lock().unwrap().with = Some(path.clone());
        }
        let (connection, tell) = (self.connection.clone(), self.tell.clone());
        thread::spawn(move || {
            let done = zbus::block_on(tap(&connection, &path, connected, paired));
            let _ = tell.send(Heard::Done(path, paired, done));
        });
    }

    async fn obey(&mut self, wish: Wish) {
        match wish {
            Wish::Look(looks) => self.looks = looks,
            Wish::Switch(on) => {
                let Some(adapter) = self.ether.adapter.clone() else {
                    return;
                };
                let name = (ADAPTER, "Powered");
                if let Err(error) = bus::set(&self.connection, SERVICE, &adapter, name, on).await {
                    eprintln!("Bluetooth did not change: {error}");
                }
            }
            Wish::Tap(path) => self.tap(path),
            Wish::Answer(yes) => {
                let answer = {
                    let mut talk = self.talk.lock().unwrap();
                    talk.refused = !yes;
                    talk.answer.take()
                };
                match (answer, &self.ether.code) {
                    (Some(answer), _) => answer.finish(yes),
                    (None, Some(code)) if !yes => {
                        let path = code.path.as_str();
                        let _ = self
                            .connection
                            .call_method(Some(SERVICE), path, Some(DEVICE), "CancelPairing", &())
                            .await;
                    }
                    _ => {}
                }
                self.ether.code = None;
            }
        }
    }

    fn finish(&mut self, path: String, paired: bool, done: zbus::Result<()>) {
        self.busy.retain(|other| *other != path);
        let mut talk = self.talk.lock().unwrap();
        let mut refused = false;
        if talk.with.as_ref() == Some(&path) {
            refused = std::mem::take(&mut *talk).refused;
            self.ether.code = None;
        }
        if let Err(error) = done
            && !refused
            && !was_canceled(&error)
        {
            eprintln!("a Bluetooth device refused: {error}");
            self.ether.trouble = Some((path, paired));
        }
    }

    fn follow(mut self, heard: &mpsc::Receiver<Heard>, report: impl Fn(Ether)) {
        let mut due: Option<Instant> = None;
        loop {
            let event = match due.map(|due| due.saturating_duration_since(Instant::now())) {
                Some(rest) => heard.recv_timeout(rest),
                None => heard.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let now = Instant::now();
            match event {
                Ok(Heard::Changed) => {
                    if self.looks || !self.busy.is_empty() {
                        due.get_or_insert(now + RADIO_SETTLES);
                    }
                }
                Ok(Heard::Wish(wish)) => {
                    zbus::block_on(self.obey(wish));
                    due = Some(now);
                }
                Ok(Heard::Code(code)) => {
                    self.ether.code = code;
                    due = Some(now);
                }
                Ok(Heard::Done(path, paired, done)) => {
                    self.finish(path, paired, done);
                    due = Some(now);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Heard::Over) | Err(RecvTimeoutError::Disconnected) => return,
            }
            if due.is_some_and(|due| due <= Instant::now()) {
                due = None;
                if let Err(error) = zbus::block_on(self.refresh()) {
                    eprintln!("the Bluetooth devices are unknown: {error}");
                    self.ether = Ether::default();
                }
                zbus::block_on(self.search());
                report(self.ether.clone());
            }
        }
    }
}

pub fn serve(report: impl Fn(Ether) + Send + 'static) -> mpsc::Sender<Wish> {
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
            eprintln!("Bluetooth cannot be reached: {error}");
            report(Ether::default());
        }
    });
    wishes
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use zbus::{OwnedVariant, Variant};

    use super::*;

    fn value<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
        OwnedVariant::try_from(value.into()).unwrap()
    }

    #[test]
    fn devices_in_use_come_first_and_strangers_need_a_name() {
        let path = |path: &str| OwnedObjectPath::try_from(path).unwrap();
        let radio = path("/hci0");
        let device = |name: &str, icon: &str, facts: &[&str]| {
            let mut all = HashMap::from([
                ("Alias".to_owned(), value(name.to_owned())),
                ("Icon".to_owned(), value(icon.to_owned())),
                ("Adapter".to_owned(), value(path("/hci0").into_inner())),
            ]);
            all.extend(facts.iter().map(|fact| (fact.to_string(), value(true))));
            HashMap::from([(DEVICE.to_owned(), all)])
        };
        let mut buds = device("Buds", "audio-headset", &["Paired", "Connected"]);
        let battery = HashMap::from([("Percentage".to_owned(), value(70_u8))]);
        buds.insert(BATTERY.into(), battery);
        let mut objects = HashMap::from([
            (path("/hci0/a"), device("Zed", "phone", &["Name", "RSSI"])),
            (path("/hci0/b"), device("11-22", "", &["RSSI"])),
            (path("/hci0/c"), device("Mouse", "input-mouse", &["Paired"])),
            (path("/hci0/d"), buds),
        ]);
        assert_eq!(read(&objects, &[]), Ether::default());
        let powered = HashMap::from([("Powered".to_owned(), value(true))]);
        objects.insert(radio, HashMap::from([(ADAPTER.to_owned(), powered)]));
        let ether = read(&objects, &["/hci0/c".into()]);
        let seen: Vec<_> = ether
            .devices
            .iter()
            .map(|it| (it.name.as_str(), it.sort, it.busy, it.battery))
            .collect();
        assert_eq!(
            seen,
            [
                ("Buds", Sort::Ears, false, Some(70)),
                ("Mouse", Sort::Mouse, true, None),
                ("Zed", Sort::Screen, false, None),
            ]
        );
    }
}
