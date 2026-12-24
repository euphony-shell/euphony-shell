use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};

use crate::{
    config::{DIMMEST, LEVEL_STEP},
    level::{Key, Level},
};

const SPEAKER: &str = "@DEFAULT_AUDIO_SINK@";
const MICROPHONE: &str = "@DEFAULT_AUDIO_SOURCE@";
const RADIOS: &str = "/sys/class/bluetooth";
const SCREENS: &str = "/sys/class/backlight";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Vitals {
    battery: Option<(u32, bool)>,
    network: Option<&'static str>,
    pub volume: Option<(u32, bool)>,
    pub brightness: Option<u32>,
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
            for order in &waiting {
                match order.carry_out() {
                    Ok(level) => level.into_iter().map(Event::Level).for_each(&report),
                    Err(error) => eprintln!("failed to change a setting: {error}"),
                }
            }
            let wide =
                |order: &Order| matches!(order, Order::Read | Order::Wifi(_) | Order::Bluetooth(_));
            if waiting.iter().any(wide) {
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
                let name = screen.file_name().ok_or_else(missing)?.to_string_lossy();
                let most = number(&screen, "max_brightness").ok_or_else(missing)?;
                let level = most * percent.max(DIMMEST) / 100;
                run(
                    "busctl",
                    &[
                        "call",
                        "org.freedesktop.login1",
                        "/org/freedesktop/login1/session/auto",
                        "org.freedesktop.login1.Session",
                        "SetBrightness",
                        "ssu",
                        "backlight",
                        &name,
                        &level.to_string(),
                    ],
                )
            }
            Self::Wifi(on) => run("nmcli", &["radio", "wifi", switch(on)]),
            Self::Bluetooth(on) => run("bluetoothctl", &["--timeout", "4", "power", switch(on)]),
        }
    }
}

fn ask_logind(action: &str) -> io::Result<()> {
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

fn run(program: &str, arguments: &[&str]) -> io::Result<()> {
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

fn answer(program: &str, arguments: &[&str]) -> Option<String> {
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
            battery: battery(Path::new("/sys/class/power_supply")),
            network: network(Path::new("/sys/class/net")),
            volume: answer("wpctl", &["get-volume", SPEAKER]).and_then(|text| parse_volume(&text)),
            brightness: brightness(),
            wifi: answer("nmcli", &["-t", "radio", "wifi"]).and_then(|text| match text.trim() {
                "enabled" => Some(true),
                "disabled" => Some(false),
                _ => None,
            }),
            bluetooth: bluetooth(),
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

fn battery(folder: &Path) -> Option<(u32, bool)> {
    let is = |path: &Path, name: &str, wanted: &str| value(path, name).as_deref() == Some(wanted);
    let percent = entries(folder)
        .filter(|path| is(path, "type", "Battery") && !is(path, "scope", "Device"))
        .find_map(|path| number(&path, "capacity"))?;
    let plugged =
        entries(folder).any(|path| is(&path, "type", "Mains") && is(&path, "online", "1"));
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
    fn missing_folders_are_not_an_error() {
        let nowhere = Path::new("/no/such/folder");
        assert_eq!((battery(nowhere), network(nowhere)), (None, None));
    }
}
