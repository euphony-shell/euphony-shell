use std::{fs::File, io, io::Write, path::Path};

use crate::{
    config::FOUND_MODE_FILE,
    settings,
    vitals::{answer, ask_logind, is_plugged, keep_lights, run},
};

const SERVICE: &str = "org.freedesktop.UPower.PowerProfiles";
const PLACE: &str = "/org/freedesktop/UPower/PowerProfiles";
const PATIENCE: &str = "--timeout=5";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Saver,
    Balanced,
    Maximum,
}

pub const MODES: [Mode; 3] = [Mode::Saver, Mode::Balanced, Mode::Maximum];

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Saver => "saver",
            Self::Balanced => "balanced",
            Self::Maximum => "maximum",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        MODES.into_iter().find(|mode| mode.name() == name)
    }

    pub fn now() -> Self {
        settings::load().mode_when(is_plugged())
    }

    fn profile(self) -> &'static str {
        match self {
            Self::Saver => "power-saver",
            Self::Balanced => "balanced",
            Self::Maximum => "performance",
        }
    }
}

struct Offer {
    active: String,
    modes: Vec<Mode>,
}

impl Offer {
    fn ask() -> Option<Self> {
        let question = [
            PATIENCE,
            "get-property",
            SERVICE,
            PLACE,
            SERVICE,
            "ActiveProfile",
            "Profiles",
        ];
        Self::parse(&answer("busctl", &question)?)
    }

    fn parse(text: &str) -> Option<Self> {
        let (active, profiles) = text.split_once('\n')?;
        let active = active.strip_prefix("s \"")?.strip_suffix('"')?.to_owned();
        let has = |mode: &Mode| {
            let entry = format!("\"Profile\" s \"{}\"", mode.profile());
            profiles.contains(&entry)
        };
        let modes = MODES.into_iter().take_while(has).collect();
        Some(Self { active, modes })
    }
}

pub fn offered() -> Vec<Mode> {
    Offer::ask().map_or_else(Vec::new, |offer| offer.modes)
}

pub fn follow(profile: Option<String>) -> io::Result<()> {
    if let Some(profile) = profile {
        return set(&profile);
    }
    let Some(offer) = Offer::ask() else {
        return Ok(());
    };
    remember(&offer.active);
    loop {
        let wanted = Mode::now();
        let able = offer.modes.contains(&wanted);
        let mode = if able { wanted } else { Mode::Balanced };
        set(mode.profile())?;
        if Mode::now() == wanted {
            return Ok(());
        }
    }
}

fn remember(profile: &str) {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
    if let Ok(mut file) = File::create_new(Path::new(&folder).join(FOUND_MODE_FILE))
        && let Err(error) = file.write_all(profile.as_bytes())
    {
        eprintln!("the power mode from before Euphony is forgotten: {error}");
    }
}

fn set(profile: &str) -> io::Result<()> {
    keep_lights(|| {
        let order = [
            PATIENCE,
            "set-property",
            SERVICE,
            PLACE,
            SERVICE,
            "ActiveProfile",
            "s",
            profile,
        ];
        run("busctl", &order)
    })
}

pub fn sleep() -> io::Result<()> {
    if let Some(reason) = is_busy() {
        eprintln!("the computer stays awake because {reason}");
        return Ok(());
    }
    ask_logind("Suspend")
}

fn is_busy() -> Option<&'static str> {
    let streams = answer("wpctl", &["status"]).unwrap_or_default();
    if streams.contains("[active]") {
        return Some("something is playing or listening");
    }
    let question = [
        PATIENCE,
        "get-property",
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
        "BlockInhibited",
    ];
    let blocked = answer("busctl", &question).unwrap_or_default();
    blocked
        .split(['"', ':'])
        .any(|what| matches!(what, "sleep" | "idle"))
        .then_some("an application asked for it")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lead_back_to_their_mode() {
        for mode in MODES {
            assert_eq!(Mode::named(mode.name()), Some(mode));
        }
        assert_eq!(Mode::named("performance"), None);
    }

    #[test]
    fn only_modes_the_computer_has_are_offered() {
        let system76 = "s \"balanced\"\naa{sv} 3 1 \"Profile\" s \"balanced\" 1 \"Profile\" s \
                        \"performance\" 1 \"Profile\" s \"power-saver\"\n";
        let offer = Offer::parse(system76).unwrap();
        assert_eq!((&*offer.active, &*offer.modes), ("balanced", &MODES[..]));
        let usual = "s \"power-saver\"\naa{sv} 2 3 \"CpuDriver\" s \"intel_pstate\" \"Driver\" s \
                     \"multiple\" \"Profile\" s \"power-saver\" 2 \"Driver\" s \"performance\" \
                     \"Profile\" s \"balanced\"\n";
        let offer = Offer::parse(usual).unwrap();
        assert_eq!(
            (&*offer.active, &*offer.modes),
            ("power-saver", &MODES[..2])
        );
        for broken in ["", "\n", "s \"balanced\"", "b true\naa{sv} 0\n"] {
            assert!(Offer::parse(broken).is_none(), "{broken:?}");
        }
    }
}
