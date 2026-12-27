use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};

use crate::{
    config::{DIMMEST, LEVEL_STEP, WIDEST_SCREEN},
    level::{Key, Level},
    live::Reach,
};

const SPEAKER: &str = "@DEFAULT_AUDIO_SINK@";
const MICROPHONE: &str = "@DEFAULT_AUDIO_SOURCE@";
const RADIOS: &str = "/sys/class/bluetooth";
const SCREENS: &str = "/sys/class/backlight";
const LAMPS: &str = "/sys/class/leds";
const SUPPLIES: &str = "/sys/class/power_supply";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Vitals {
    battery: Option<(u32, bool)>,
    network: Option<&'static str>,
    pub volume: Option<(u32, bool)>,
    pub brightness: Option<u32>,
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub joined: Option<String>,
    pub paired: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    Read,
    Volume(u32),
    Brightness(u32),
    Wifi(bool),
    Bluetooth(bool),
    Louder(i32),
    Brighter(i32),
    Mute,
    Microphone,
    Suspend,
    Restart,
    ShutDown,
    Open(&'static str),
    Film(String, Reach),
}

pub enum Event {
    Everything(Vitals),
    Level(Level),
}

pub fn serve(report: impl Fn(Event) + Send + 'static) -> mpsc::Sender<Order> {
    let (orders, inbox) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(first) = inbox.recv() {
            let waiting = latest([first].into_iter().chain(inbox.try_iter()));
            let wide =
                |order: &Order| matches!(order, Order::Read | Order::Wifi(_) | Order::Bluetooth(_));
            let reads = waiting.iter().any(wide);
            for order in waiting {
                match order.carry_out() {
                    Ok(level) => level.into_iter().map(Event::Level).for_each(&report),
                    Err(error) => eprintln!("failed to change a setting: {error}"),
                }
            }
            if reads {
                report(Event::Everything(Vitals::read()));
            }
        }
    });
    orders
}

fn latest(orders: impl Iterator<Item = Order>) -> Vec<Order> {
    let mut kept: Vec<Order> = Vec::new();
    for mut order in orders {
        let kind = std::mem::discriminant(&order);
        for other in &kept {
            match (&mut order, other) {
                (Order::Louder(step), Order::Louder(earlier))
                | (Order::Brighter(step), Order::Brighter(earlier)) => *step += earlier,
                _ => {}
            }
        }
        let toggles = matches!(order, Order::Mute | Order::Microphone);
        kept.retain(|other| toggles || std::mem::discriminant(other) != kind);
        kept.push(order);
    }
    kept
}

impl From<Key> for Order {
    fn from(key: Key) -> Self {
        match key {
            Key::Louder => Self::Louder(LEVEL_STEP),
            Key::Quieter => Self::Louder(-LEVEL_STEP),
            Key::Mute => Self::Mute,
            Key::Microphone => Self::Microphone,
            Key::Brighter => Self::Brighter(LEVEL_STEP),
            Key::Dimmer => Self::Brighter(-LEVEL_STEP),
        }
    }
}

fn loudness(device: &str) -> io::Result<(u32, bool)> {
    answer("wpctl", &["get-volume", device])
        .and_then(|text| parse_volume(&text))
        .ok_or_else(|| io::Error::other("there is no sound device"))
}

fn stepped(percent: u32, step: i32, least: u32) -> u32 {
    percent.saturating_add_signed(step).clamp(least, 100)
}

impl Order {
    fn carry_out(self) -> io::Result<Option<Level>> {
        match self {
            Self::Louder(step) => {
                let percent = stepped(loudness(SPEAKER)?.0, step, 0);
                Self::Volume(percent).change()?;
                Ok(Some(Level::Sound(percent, false)))
            }
            Self::Mute => {
                run("wpctl", &["set-mute", SPEAKER, "toggle"])?;
                let (percent, muted) = loudness(SPEAKER)?;
                Ok(Some(Level::Sound(percent, muted)))
            }
            Self::Microphone => {
                run("wpctl", &["set-mute", MICROPHONE, "toggle"])?;
                Ok(Some(Level::Microphone(loudness(MICROPHONE)?.1)))
            }
            Self::Brighter(step) => {
                let now = brightness()
                    .ok_or_else(|| io::Error::other("this screen has no brightness control"))?;
                let percent = stepped(now, step, DIMMEST);
                Self::Brightness(percent).change()?;
                Ok(Some(Level::Brightness(percent)))
            }
            _ => self.change().map(|()| None),
        }
    }

    fn change(self) -> io::Result<()> {
        match self {
            Self::Suspend => ask_logind("Suspend"),
            Self::Restart => ask_logind("Reboot"),
            Self::ShutDown => ask_logind("PowerOff"),
            Self::Open(command) => run("sh", &["-c", "euphony-ui $0 &", command]),
            Self::Film(screen, Reach::Here) => {
                let [across, down] = [WIDEST_SCREEN; 2];
                let area = format!("0 0 {across} {down}");
                run("sh", &["-c", "euphony-ui film \"$0\" $1 &", &screen, &area])
            }
            Self::Film(_, Reach::Everywhere) => run("sh", &["-c", "euphony-ui film screens &"]),
            Self::Film(screen, Reach::Area) => {
                run("sh", &["-c", "euphony-ui momento film \"$0\" &", &screen])
            }
            Self::Read | Self::Louder(_) | Self::Brighter(_) | Self::Mute | Self::Microphone => {
                Ok(())
            }
            Self::Volume(percent) => {
                run("wpctl", &["set-mute", SPEAKER, "0"])?;
                run("wpctl", &["set-volume", SPEAKER, &format!("{percent}%")])
            }
            Self::Brightness(percent) => {
                let missing = || io::Error::other("this screen has no brightness control");
                let screen = entries(Path::new(SCREENS)).next().ok_or_else(missing)?;
                let most = number(&screen, "max_brightness").ok_or_else(missing)?;
                shine(&screen, most * percent.max(DIMMEST) / 100)
            }
            Self::Wifi(on) => run("nmcli", &["radio", "wifi", switch(on)]),
            Self::Bluetooth(on) => run("bluetoothctl", &["--timeout", "4", "power", switch(on)]),
        }
    }
}

fn shine(light: &Path, level: u32) -> io::Result<()> {
    let mut names = light.iter().rev().map(|name| name.to_string_lossy());
    let (name, class) = (names.next(), names.next());
    run(
        "busctl",
        &[
            "call",
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            "SetBrightness",
            "ssu",
            &class.unwrap_or_default(),
            &name.unwrap_or_default(),
            &level.to_string(),
        ],
    )
}

fn lights() -> impl Iterator<Item = (PathBuf, u32)> {
    let is_keyboard = |path: &PathBuf| path.to_string_lossy().ends_with("kbd_backlight");
    let keyboards = entries(Path::new(LAMPS)).filter(is_keyboard);
    entries(Path::new(SCREENS))
        .chain(keyboards)
        .filter_map(|light| Some((number(&light, "brightness")?, light)))
        .map(|(level, light)| (light, level))
}

pub fn keep_lights(change: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
    let before: Vec<_> = lights().collect();
    change()?;
    let changed = before
        .into_iter()
        .filter(|(light, level)| number(light, "brightness") != Some(*level));
    for (light, level) in changed {
        shine(&light, level)?;
    }
    Ok(())
}

pub fn ask_logind(action: &str) -> io::Result<()> {
    run(
        "busctl",
        &[
            "call",
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            action,
            "b",
            "false",
        ],
    )
}

fn switch(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

pub fn run(program: &str, arguments: &[&str]) -> io::Result<()> {
    let status = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{program} refused {arguments:?}")))
    }
}

pub fn answer(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

impl Vitals {
    fn read() -> Self {
        Self {
            battery: battery(Path::new(SUPPLIES)),
            network: network(Path::new("/sys/class/net")),
            volume: answer("wpctl", &["get-volume", SPEAKER]).and_then(|text| parse_volume(&text)),
            brightness: brightness(),
            wifi: answer("nmcli", &["-t", "radio", "wifi"]).and_then(|text| match text.trim() {
                "enabled" => Some(true),
                "disabled" => Some(false),
                _ => None,
            }),
            bluetooth: bluetooth(),
            joined: answer(
                "nmcli",
                &["-t", "-f", "TYPE,NAME", "connection", "show", "--active"],
            )
            .and_then(|text| parse_network(&text)),
            paired: answer("bluetoothctl", &["devices", "Connected"])
                .and_then(|text| parse_devices(&text)),
        }
    }

    pub fn summary(&self) -> String {
        let battery = self.battery.map(|(percent, plugged)| {
            let plugged = if plugged { " plugged in" } else { "" };
            format!("{percent}%{plugged}")
        });
        let network = Some(self.network.unwrap_or("Offline").into());
        [battery, network]
            .into_iter()
            .flatten()
            .collect::<Vec<String>>()
            .join("  ·  ")
    }
}

fn bluetooth() -> Option<bool> {
    let radio = entries(Path::new(RADIOS))
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
        .filter(|name| !name.contains(':'))
        .min()?;
    let place = format!("/org/bluez/{radio}");
    let question = [
        "--timeout=2",
        "get-property",
        "org.bluez",
        &place,
        "org.bluez.Adapter1",
        "Powered",
    ];
    parse_bluetooth(&answer("busctl", &question)?)
}

fn brightness() -> Option<u32> {
    let screen = entries(Path::new(SCREENS)).next()?;
    let most = number(&screen, "max_brightness").filter(|most| *most > 0)?;
    Some((number(&screen, "brightness")? * 100 + most / 2) / most)
}

fn value(path: &Path, name: &str) -> Option<String> {
    let content = fs::read_to_string(path.join(name)).ok()?;
    Some(content.trim().to_owned())
}

fn number(path: &Path, name: &str) -> Option<u32> {
    value(path, name)?.parse().ok()
}

fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

pub fn has_battery() -> bool {
    battery(Path::new(SUPPLIES)).is_some()
}

pub fn is_plugged() -> bool {
    battery(Path::new(SUPPLIES)).is_none_or(|(_, plugged)| plugged)
}

pub fn charge() -> Option<(u32, bool)> {
    battery(Path::new(SUPPLIES))
}

fn battery(folder: &Path) -> Option<(u32, bool)> {
    let is = |path: &Path, name: &str, wanted: &str| value(path, name).as_deref() == Some(wanted);
    let (batteries, chargers): (Vec<_>, Vec<_>) = entries(folder)
        .filter(|path| !is(path, "scope", "Device"))
        .partition(|path| is(path, "type", "Battery"));
    let percent = batteries.iter().find_map(|path| number(path, "capacity"))?;
    let plugged = chargers.iter().any(|path| is(path, "online", "1"));
    Some((percent, plugged))
}

fn network(folder: &Path) -> Option<&'static str> {
    entries(folder)
        .filter(|path| path.join("device").exists())
        .filter(|path| value(path, "operstate").as_deref() == Some("up"))
        .map(|path| {
            if path.join("wireless").exists() {
                "Wi-Fi"
            } else {
                "Wired"
            }
        })
        .max()
}

fn parse_volume(text: &str) -> Option<(u32, bool)> {
    let share: f32 = text
        .strip_prefix("Volume: ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some(((share * 100.0).round() as u32, text.contains("[MUTED]")))
}

fn parse_network(text: &str) -> Option<String> {
    let name = text
        .lines()
        .find_map(|line| line.strip_prefix("802-11-wireless:"))?;
    Some(name.replace("\\:", ":").replace("\\\\", "\\"))
}

fn parse_devices(text: &str) -> Option<String> {
    let mut names = text.lines().filter_map(|line| {
        let (_, name) = line.strip_prefix("Device ")?.split_once(' ')?;
        Some(name.trim())
    });
    let first = names.next()?;
    Some(match names.count() {
        0 => first.into(),
        more => format!("{first} +{more}"),
    })
}

fn parse_bluetooth(text: &str) -> Option<bool> {
    match text.trim() {
        "b true" => Some(true),
        "b false" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_understood() {
        assert_eq!(parse_volume("Volume: 1.15\n"), Some((115, false)));
        assert_eq!(parse_volume("Volume: 0.40 [MUTED]\n"), Some((40, true)));
        assert_eq!(parse_volume("could not connect"), None);
        assert_eq!(parse_bluetooth("b true\n"), Some(true));
        assert_eq!(parse_bluetooth("b false\n"), Some(false));
        assert_eq!(parse_bluetooth(""), None);
        let active = "loopback:lo\n802-11-wireless:Home\\: 5G\n";
        assert_eq!(parse_network(active).as_deref(), Some("Home: 5G"));
        assert_eq!(parse_network("bridge:docker0\n"), None);
        assert_eq!(parse_devices(""), None);
        let one = "Device 00:11:22:33:44:55 My Buds\n";
        assert_eq!(parse_devices(one).as_deref(), Some("My Buds"));
        let two = format!("{one}Device 00:11:22:33:44:66 Mouse\n");
        assert_eq!(parse_devices(&two).as_deref(), Some("My Buds +1"));
    }

    #[test]
    fn only_the_latest_order_of_a_kind_is_carried_out() {
        let orders = [
            Order::Volume(10),
            Order::Wifi(false),
            Order::Volume(20),
            Order::Volume(35),
        ];
        assert_eq!(
            latest(orders.into_iter()),
            [Order::Wifi(false), Order::Volume(35)]
        );
    }

    #[test]
    fn held_keys_add_up_and_double_mutes_both_count() {
        let orders = [
            Order::Louder(5),
            Order::Mute,
            Order::Louder(5),
            Order::Mute,
            Order::Louder(-5),
        ];
        assert_eq!(
            latest(orders.into_iter()),
            [Order::Mute, Order::Mute, Order::Louder(5)]
        );
        assert_eq!(stepped(98, 5, 0), 100);
        assert_eq!(stepped(3, -5, 0), 0);
        assert_eq!(stepped(4, -5, DIMMEST), DIMMEST);
        assert_eq!(stepped(140, 5, 0), 100);
    }

    #[test]
    fn the_summary_skips_what_is_missing() {
        let mut vitals = Vitals::default();
        assert_eq!(vitals.summary(), "Offline");
        vitals.battery = Some((80, true));
        vitals.network = Some("Wi-Fi");
        assert_eq!(vitals.summary(), "80% plugged in  ·  Wi-Fi");
    }

    #[test]
    fn only_a_charger_of_the_computer_itself_counts_as_plugged_in() {
        let folder = std::env::temp_dir().join(format!("euphony-supplies-{}", std::process::id()));
        let supply = |name: &str, facts: &[(&str, &str)]| {
            let supply = folder.join(name);
            fs::create_dir_all(&supply).unwrap();
            for (fact, value) in facts {
                fs::write(supply.join(fact), format!("{value}\n")).unwrap();
            }
        };
        supply("ADP0", &[("type", "Mains"), ("online", "0")]);
        assert_eq!(battery(&folder), None);
        let mouse = [("type", "Battery"), ("scope", "Device"), ("capacity", "7")];
        supply("mouse", &mouse);
        assert_eq!(battery(&folder), None);
        supply("BAT0", &[("type", "Battery"), ("capacity", "63")]);
        assert_eq!(battery(&folder), Some((63, false)));
        let tablet = [("type", "Mains"), ("scope", "Device"), ("online", "1")];
        supply("tablet", &tablet);
        assert_eq!(battery(&folder), Some((63, false)));
        supply("usb-c", &[("type", "USB"), ("online", "1")]);
        assert_eq!(battery(&folder), Some((63, true)));
        supply("usb-c", &[("online", "0")]);
        supply("ADP0", &[("online", "1")]);
        assert_eq!(battery(&folder), Some((63, true)));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn missing_folders_are_not_an_error() {
        let nowhere = Path::new("/no/such/folder");
        assert_eq!((battery(nowhere), network(nowhere)), (None, None));
    }
}
