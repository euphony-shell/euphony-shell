use std::{
    collections::HashMap,
    ffi::c_int,
    fs, io,
    path::{Path, PathBuf},
    thread,
};

use zbus::{
    Connection, MatchRule, Message, OwnedVariant, connection::Builder, message::Type,
    names::BusName,
};

use crate::{config::PLAYER_PATIENCE, music::hear, scout::Eyes};

const DEVICES: &str = "/dev";
const SOUND: &str = "snd";
const CARDS: &str = "/proc/asound";
const OPENED: u32 = 0x20;
const CLOSED: u32 = 0x18;
const APPEARED: u32 = 0x100;
const DEVICE: &str = "org.bluez.Device1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Used {
    pub microphone: bool,
    pub camera: bool,
}

pub enum Event {
    Used(Used),
    Joined(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sense {
    Microphone,
    Camera,
}

struct Watch {
    path: PathBuf,
    sense: Sense,
    users: u32,
}

struct Guard {
    devices: PathBuf,
    cards: PathBuf,
    eyes: Eyes,
    watches: HashMap<c_int, Watch>,
}

impl Used {
    pub fn words(self) -> Option<&'static str> {
        match (self.camera, self.microphone) {
            (true, true) => Some("Camera and mic on"),
            (true, false) => Some("Camera on"),
            (false, true) => Some("Mic on"),
            (false, false) => None,
        }
    }
}

fn sense_of(name: &str) -> Option<Sense> {
    let numbered = |rest: &str| !rest.is_empty() && rest.bytes().all(|it| it.is_ascii_digit());
    if name.strip_prefix("video").is_some_and(numbered) {
        return Some(Sense::Camera);
    }
    let card = name.strip_prefix("pcmC")?;
    card.ends_with('c').then_some(Sense::Microphone)
}

impl Guard {
    fn open(devices: &Path, cards: &Path) -> io::Result<Self> {
        let mut guard = Self {
            devices: devices.into(),
            cards: cards.into(),
            eyes: Eyes::open()?,
            watches: HashMap::new(),
        };
        for folder in [devices, &devices.join(SOUND)] {
            guard.eyes.look_at(folder, APPEARED);
        }
        guard.look_around();
        Ok(guard)
    }

    fn look_around(&mut self) {
        for folder in [self.devices.clone(), self.devices.join(SOUND)] {
            let names = fs::read_dir(folder).into_iter().flatten().flatten();
            for entry in names {
                let name = entry.file_name();
                let Some(sense) = name.to_str().and_then(sense_of) else {
                    continue;
                };
                let path = entry.path();
                if self.watches.values().any(|watch| watch.path == path) {
                    continue;
                }
                if let Some(id) = self.eyes.look_at(&path, OPENED | CLOSED) {
                    let users = u32::from(sense == Sense::Microphone && self.records(&path));
                    self.watches.insert(id, Watch { path, sense, users });
                }
            }
        }
    }

    fn records(&self, path: &Path) -> bool {
        let state = || {
            let name = path.file_name()?.to_str()?.strip_prefix("pcmC")?;
            let (card, device) = name.split_once('D')?;
            let place = format!("card{card}/pcm{device}/sub0/status");
            fs::read_to_string(self.cards.join(place)).ok()
        };
        state().is_some_and(|state| state.trim() != "closed")
    }

    fn used(&self) -> Used {
        let by = |sense: Sense| {
            let mut watches = self.watches.values();
            watches.any(|watch| watch.sense == sense && watch.users > 0)
        };
        Used {
            microphone: by(Sense::Microphone),
            camera: by(Sense::Camera),
        }
    }

    fn wait(&mut self) -> io::Result<Used> {
        for (id, notice) in self.eyes.notices()? {
            if notice & APPEARED != 0 {
                self.watches.retain(|_, watch| watch.path.exists());
                self.look_around();
            } else if let Some(watch) = self.watches.get_mut(&id) {
                if notice & OPENED != 0 {
                    watch.users += 1;
                } else if notice & CLOSED != 0 {
                    watch.users = watch.users.saturating_sub(1);
                }
            }
        }
        Ok(self.used())
    }
}

pub fn serve(report: impl Fn(Event) + Clone + Send + 'static) {
    let tell = report.clone();
    thread::spawn(move || {
        if let Err(error) = guard(&tell) {
            eprintln!("the use of the microphone and camera is not seen: {error}");
        }
    });
    thread::spawn(move || {
        if let Err(error) = zbus::block_on(follow_bluetooth(&report)) {
            eprintln!("Bluetooth devices are not followed: {error}");
        }
    });
}

fn guard(report: &impl Fn(Event)) -> io::Result<()> {
    let mut guard = Guard::open(Path::new(DEVICES), Path::new(CARDS))?;
    let mut known = Used::default();
    let mut used = guard.used();
    loop {
        if used != known {
            known = used;
            report(Event::Used(used));
        }
        used = guard.wait()?;
    }
}

async fn follow_bluetooth(report: &impl Fn(Event)) -> zbus::Result<()> {
    let connection = Builder::system()
        .method_timeout(PLAYER_PATIENCE)
        .build()
        .await?;
    let changes = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(PROPERTIES)
        .member("PropertiesChanged")
        .arg0ns(DEVICE)
        .build()?;
    let mut messages = hear(&connection, &[changes]).await?;
    while let Some(message) = messages.next().await {
        if let Some((owner, path)) = joined(&message) {
            match name_of(&connection, &owner, &path).await {
                Ok(name) => report(Event::Joined(name)),
                Err(error) => eprintln!("a Bluetooth device has no name: {error}"),
            }
        }
    }
    Ok(())
}

fn joined(message: &Message) -> Option<(String, String)> {
    let header = message.header();
    if header.member()?.as_str() != "PropertiesChanged" {
        return None;
    }
    let body = message.body();
    let (interface, mut changed, _): (String, HashMap<String, OwnedVariant>, Vec<String>) =
        body.deserialize().ok()?;
    let connected = changed.remove("Connected")?;
    let connected = interface == DEVICE && bool::try_from(connected).ok()?;
    connected.then_some((header.sender()?.to_string(), header.path()?.to_string()))
}

async fn name_of(connection: &Connection, owner: &str, path: &str) -> zbus::Result<String> {
    let owner = BusName::try_from(owner)?;
    let question = (DEVICE, "Alias");
    let answer = connection
        .call_method(Some(owner), path, Some(PROPERTIES), "Get", &question)
        .await?;
    let name: OwnedVariant = answer.body().deserialize()?;
    String::try_from(name)
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;

    #[test]
    fn only_microphones_and_cameras_are_followed() {
        assert_eq!(sense_of("video0"), Some(Sense::Camera));
        assert_eq!(sense_of("pcmC0D0c"), Some(Sense::Microphone));
        for other in ["pcmC0D0p", "video", "videos", "controlC0", "null"] {
            assert_eq!(sense_of(other), None, "{other}");
        }
    }

    #[test]
    fn opening_and_closing_is_counted_even_for_new_devices() {
        let root = std::env::temp_dir().join(format!("euphony-senses-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (devices, cards) = (root.join("dev"), root.join("cards"));
        fs::create_dir_all(devices.join(SOUND)).unwrap();
        fs::create_dir_all(cards.join("card0/pcm0c/sub0")).unwrap();
        fs::write(cards.join("card0/pcm0c/sub0/status"), "closed\n").unwrap();
        for name in ["snd/pcmC0D0c", "video0", "null"] {
            fs::write(devices.join(name), "").unwrap();
        }
        let mut guard = Guard::open(&devices, &cards).unwrap();
        assert_eq!(guard.used(), Used::default());
        let microphone = File::open(devices.join("snd/pcmC0D0c")).unwrap();
        assert_eq!(guard.wait().unwrap().words(), Some("Mic on"));
        let camera = File::open(devices.join("video0")).unwrap();
        assert_eq!(guard.wait().unwrap().words(), Some("Camera and mic on"));
        let second = File::open(devices.join("video0")).unwrap();
        guard.wait().unwrap();
        drop((microphone, camera));
        while guard.used().microphone {
            guard.wait().unwrap();
        }
        assert_eq!(guard.used().words(), Some("Camera on"));
        drop(second);
        while guard.used() != Used::default() {
            guard.wait().unwrap();
        }
        fs::write(devices.join("video7"), "").unwrap();
        guard.wait().unwrap();
        while guard.watches.len() < 3 {
            guard.wait().unwrap();
        }
        let _new = File::open(devices.join("video7")).unwrap();
        while !guard.used().camera {
            guard.wait().unwrap();
        }
        fs::write(cards.join("card0/pcm0c/sub0/status"), "state: RUNNING\n").unwrap();
        assert!(Guard::open(&devices, &cards).unwrap().used().microphone);
        fs::remove_dir_all(&root).unwrap();
    }
}
