use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

use zbus::{
    Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Variant, connection::Builder,
    fdo::ObjectManager,
};

const MANAGER: &str = "/org/freedesktop/NetworkManager";
const RADIO: &str = "/org/freedesktop/NetworkManager/Devices/3";
const ADAPTER: &str = "/org/bluez/hci0";
const BUDS: &str = "/org/bluez/hci0/dev_1";
const PHONE: &str = "/org/bluez/hci0/dev_2";
const SOON: Duration = Duration::from_millis(600);

pub const PASSWORD: &str = "ssllssllss";

type Settings = HashMap<String, HashMap<String, OwnedVariant>>;

#[derive(Default)]
struct World {
    calls: Vec<String>,
    on: bool,
    state: u32,
    used: usize,
    saved: Vec<usize>,
    attempts: usize,
}

type Shared = Arc<Mutex<World>>;

pub struct Pretended {
    world: Shared,
    _networks: Connection,
    _bluetooth: Connection,
}

const NETWORKS: [(&str, u8, u32, u32); 5] = [
    ("Studio", 88, 5180, 0x100),
    ("Harbour Cafe", 71, 2437, 0),
    ("Neighbour", 58, 5500, 0x100),
    ("Campus", 44, 5220, 0x200),
    ("Attic", 21, 2412, 0x400),
];

fn path(path: String) -> OwnedObjectPath {
    OwnedObjectPath::try_from(path).unwrap()
}

fn point(index: usize) -> OwnedObjectPath {
    path(format!("{MANAGER}/AccessPoint/{index}"))
}

fn saved(index: usize) -> OwnedObjectPath {
    path(format!("{MANAGER}/Settings/{index}"))
}

fn index_of(path: &ObjectPath<'_>) -> usize {
    let last = path.as_str().rsplit('/').next();
    last.and_then(|last| last.parse().ok()).unwrap()
}

struct Manager(Shared);
struct Device(Shared);
struct Wireless(Shared);
struct Access(usize);
struct Saved(Shared, usize);

async fn stir(connection: &Connection, path: &str, interface: &str) {
    let nothing = (interface, HashMap::<&str, Variant<'_>>::new(), [""; 0]);
    let properties = "org.freedesktop.DBus.Properties";
    connection
        .emit_signal(
            None::<&str>,
            path,
            properties,
            "PropertiesChanged",
            &nothing,
        )
        .await
        .unwrap();
}

fn attempt(
    world: &Shared,
    connection: &Connection,
    network: usize,
    allowed: bool,
) -> OwnedObjectPath {
    let number = {
        let mut world = world.lock().unwrap();
        world.attempts += 1;
        world.attempts
    };
    let active = path(format!("{MANAGER}/ActiveConnection/{number}"));
    let (world, connection, place) = (world.clone(), connection.clone(), active.clone());
    thread::spawn(move || {
        let before = {
            let mut world = world.lock().unwrap();
            let before = (world.state, world.used);
            (world.state, world.used) = (50, network);
            before
        };
        zbus::block_on(stir(
            &connection,
            RADIO,
            "org.freedesktop.NetworkManager.Device",
        ));
        thread::sleep(SOON);
        let device = "org.freedesktop.NetworkManager.Device";
        let active = "org.freedesktop.NetworkManager.Connection.Active";
        let (told, ended) = if allowed {
            let mut world = world.lock().unwrap();
            world.state = 100;
            world.saved.push(network);
            ((100_u32, 90_u32, 0_u32), (2_u32, 1_u32))
        } else {
            let mut world = world.lock().unwrap();
            (world.state, world.used) = before;
            ((120, 60, 7), (4, 3))
        };
        zbus::block_on(async {
            let nobody = None::<&str>;
            connection
                .emit_signal(nobody, RADIO, device, "StateChanged", &told)
                .await
                .unwrap();
            connection
                .emit_signal(nobody, &place, active, "StateChanged", &ended)
                .await
                .unwrap();
        });
    });
    active
}

#[zbus::interface(name = "org.freedesktop.NetworkManager")]
impl Manager {
    #[zbus(property)]
    fn wireless_enabled(&self) -> bool {
        self.0.lock().unwrap().on
    }

    #[zbus(property)]
    fn set_wireless_enabled(&mut self, on: bool) {
        let mut world = self.0.lock().unwrap();
        world.on = on;
        world.calls.push(format!("wifi {on}"));
    }

    #[zbus(property)]
    fn wireless_hardware_enabled(&self) -> bool {
        true
    }

    fn activate_connection(
        &self,
        known: OwnedObjectPath,
        _device: OwnedObjectPath,
        point: OwnedObjectPath,
        #[zbus(connection)] connection: &Connection,
    ) -> OwnedObjectPath {
        let call = format!("activate {} {}", index_of(&known), index_of(&point));
        self.0.lock().unwrap().calls.push(call);
        attempt(&self.0, connection, index_of(&point), true)
    }

    async fn add_and_activate_connection(
        &self,
        settings: Settings,
        _device: OwnedObjectPath,
        point: OwnedObjectPath,
        #[zbus(connection)] connection: &Connection,
    ) -> (OwnedObjectPath, OwnedObjectPath) {
        let network = index_of(&point);
        let mut allowed = NETWORKS[network].3 == 0;
        let mut words = format!("add {network}");
        if let Some(security) = settings.get("802-11-wireless-security") {
            let read = |name: &str| <&str>::try_from(&*security[name]).unwrap().to_owned();
            allowed = read("psk") == PASSWORD;
            words = format!("{words} {} {allowed}", read("key-mgmt"));
        }
        self.0.lock().unwrap().calls.push(words);
        let made = saved(network);
        let profile = Saved(self.0.clone(), network);
        connection.object_server().at(&made, profile).await.unwrap();
        (made, attempt(&self.0, connection, network, allowed))
    }
}

#[zbus::interface(name = "org.freedesktop.NetworkManager.Device")]
impl Device {
    #[zbus(property)]
    fn state(&self) -> u32 {
        self.0.lock().unwrap().state
    }

    #[zbus(property)]
    fn available_connections(&self) -> Vec<OwnedObjectPath> {
        let world = self.0.lock().unwrap();
        world.saved.iter().map(|index| saved(*index)).collect()
    }

    async fn disconnect(&self, #[zbus(connection)] connection: &Connection) {
        {
            let mut world = self.0.lock().unwrap();
            world.state = 30;
            world.calls.push("disconnect".into());
        }
        stir(connection, RADIO, "org.freedesktop.NetworkManager.Device").await;
    }
}

#[zbus::interface(name = "org.freedesktop.NetworkManager.Device.Wireless")]
impl Wireless {
    #[zbus(property)]
    fn access_points(&self) -> Vec<OwnedObjectPath> {
        (0..NETWORKS.len()).map(point).collect()
    }

    #[zbus(property)]
    fn active_access_point(&self) -> OwnedObjectPath {
        let world = self.0.lock().unwrap();
        match world.state {
            40.. => point(world.used),
            _ => path("/".into()),
        }
    }

    #[zbus(property)]
    fn bitrate(&self) -> u32 {
        866_700
    }

    fn request_scan(&self, _options: HashMap<String, OwnedVariant>) {
        self.0.lock().unwrap().calls.push("scan".into());
    }
}

#[zbus::interface(name = "org.freedesktop.NetworkManager.AccessPoint")]
impl Access {
    #[zbus(property)]
    fn ssid(&self) -> Vec<u8> {
        NETWORKS[self.0].0.into()
    }

    #[zbus(property)]
    fn strength(&self) -> u8 {
        NETWORKS[self.0].1
    }

    #[zbus(property)]
    fn frequency(&self) -> u32 {
        NETWORKS[self.0].2
    }

    #[zbus(property)]
    fn flags(&self) -> u32 {
        u32::from(NETWORKS[self.0].3 != 0)
    }

    #[zbus(property)]
    fn wpa_flags(&self) -> u32 {
        0
    }

    #[zbus(property)]
    fn rsn_flags(&self) -> u32 {
        NETWORKS[self.0].3
    }
}

#[zbus::interface(name = "org.freedesktop.NetworkManager.Settings.Connection")]
impl Saved {
    fn get_settings(&self) -> Settings {
        let name = NETWORKS[self.1].0.as_bytes().to_vec();
        let ssid = OwnedVariant::try_from(Variant::from(name)).unwrap();
        HashMap::from([(
            "802-11-wireless".into(),
            HashMap::from([("ssid".into(), ssid)]),
        )])
    }

    async fn delete(&self, #[zbus(connection)] connection: &Connection) {
        let index = self.1;
        self.0.lock().unwrap().calls.push(format!("delete {index}"));
        let server = connection.object_server().clone();
        thread::spawn(move || {
            zbus::block_on(server.remove::<Self, _>(saved(index))).unwrap();
        });
    }
}

struct Radio(Shared);

struct Gadget {
    world: Shared,
    name: &'static str,
    icon: &'static str,
    paired: AtomicBool,
    connected: AtomicBool,
    digits: Option<u32>,
}

struct Agents;

#[zbus::interface(name = "org.bluez.AgentManager1")]
impl Agents {
    fn register_agent(&self, _agent: OwnedObjectPath, _ability: String) {}
}

#[zbus::interface(name = "org.bluez.Adapter1")]
impl Radio {
    #[zbus(property)]
    fn powered(&self) -> bool {
        true
    }

    fn start_discovery(&self) {
        self.0.lock().unwrap().calls.push("search".into());
    }

    fn stop_discovery(&self) {
        self.0.lock().unwrap().calls.push("rest".into());
    }
}

struct Battery;

#[zbus::interface(name = "org.bluez.Battery1")]
impl Battery {
    #[zbus(property)]
    fn percentage(&self) -> u8 {
        80
    }
}

impl Gadget {
    fn log(&self, what: &str) {
        let call = format!("{what} {}", self.name);
        self.world.lock().unwrap().calls.push(call);
    }
}

#[zbus::interface(name = "org.bluez.Device1")]
impl Gadget {
    #[zbus(property)]
    fn name(&self) -> String {
        self.name.into()
    }

    #[zbus(property)]
    fn alias(&self) -> String {
        self.name.into()
    }

    #[zbus(property)]
    fn icon(&self) -> String {
        self.icon.into()
    }

    #[zbus(property)]
    fn adapter(&self) -> OwnedObjectPath {
        path(ADAPTER.into())
    }

    #[zbus(property, name = "RSSI")]
    fn rssi(&self) -> i16 {
        -60
    }

    #[zbus(property)]
    fn paired(&self) -> bool {
        self.paired.load(Relaxed)
    }

    #[zbus(property)]
    fn connected(&self) -> bool {
        self.connected.load(Relaxed)
    }

    #[zbus(property)]
    fn trusted(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn set_trusted(&mut self, _on: bool) {
        self.log("trust");
    }

    async fn connect(&self, #[zbus(connection)] connection: &Connection) {
        self.log("connect");
        self.connected.store(true, Relaxed);
        stir(connection, ADAPTER, "org.bluez.Device1").await;
    }

    async fn disconnect(&self, #[zbus(connection)] connection: &Connection) {
        self.log("disconnect");
        self.connected.store(false, Relaxed);
        stir(connection, ADAPTER, "org.bluez.Device1").await;
    }

    async fn pair(
        &self,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> zbus::fdo::Result<()> {
        self.log("pair");
        if let (Some(digits), Some(asker)) = (self.digits, header.sender()) {
            let body = (path(PHONE.into()), digits);
            let agent = "/org/euphony/pairing";
            let asked = connection
                .call_method(
                    Some(asker.to_string()),
                    agent,
                    Some("org.bluez.Agent1"),
                    "RequestConfirmation",
                    &body,
                )
                .await;
            self.log(if asked.is_ok() {
                "confirmed"
            } else {
                "refused"
            });
            if asked.is_err() {
                return Err(zbus::fdo::Error::AuthFailed("no".into()));
            }
        }
        self.paired.store(true, Relaxed);
        Ok(())
    }
}

impl Pretended {
    pub fn start() -> zbus::Result<Self> {
        let world = Shared::new(Mutex::new(World {
            on: true,
            state: 100,
            saved: vec![0],
            ..World::default()
        }));
        let gadget = |name, icon, paired, digits| Gadget {
            world: world.clone(),
            name,
            icon,
            paired: AtomicBool::new(paired),
            connected: AtomicBool::new(paired),
            digits,
        };
        let networks = async {
            let mut builder = Builder::system()
                .serve_at("/org/freedesktop", ObjectManager)
                .serve_at(MANAGER, Manager(world.clone()))
                .serve_at(RADIO, Device(world.clone()))
                .serve_at(RADIO, Wireless(world.clone()))
                .serve_at(saved(0), Saved(world.clone(), 0));
            for index in 0..NETWORKS.len() {
                builder = builder.serve_at(point(index), Access(index));
            }
            builder.name("org.freedesktop.NetworkManager").build().await
        };
        let bluetooth = async {
            Builder::system()
                .serve_at("/", ObjectManager)
                .serve_at("/org/bluez", Agents)
                .serve_at(ADAPTER, Radio(world.clone()))
                .serve_at(BUDS, gadget("Quiet Buds", "audio-headset", true, None))
                .serve_at(BUDS, Battery)
                .serve_at(PHONE, gadget("Old Phone", "phone", false, Some(4821)))
                .name("org.bluez")
                .build()
                .await
        };
        Ok(Self {
            _networks: zbus::block_on(networks)?,
            _bluetooth: zbus::block_on(bluetooth)?,
            world,
        })
    }

    pub fn calls(&self) -> Vec<String> {
        self.world.lock().unwrap().calls.clone()
    }
}
