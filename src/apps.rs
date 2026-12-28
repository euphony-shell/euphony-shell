use std::{
    collections::HashSet,
    error::Error,
    fs, io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{
    config::{GUESTS_FILE, NVIDIA_DRIVER, NVIDIA_OFFLOAD, OWN_BUTTONS_FILE, REPLACED},
    lists,
    modes::Mode,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub away: bool,
    class: String,
    command: Vec<String>,
    strong_gpu: bool,
}

impl App {
    pub fn unknown(id: &str) -> Self {
        Self {
            id: id.into(),
            icon: id.into(),
            name: id.rsplit('.').next().unwrap_or(id).into(),
            ..Self::default()
        }
    }

    pub fn matches(&self, app_id: &str) -> bool {
        self.id.eq_ignore_ascii_case(app_id)
            || (!self.class.is_empty() && self.class.eq_ignore_ascii_case(app_id))
    }

    pub fn launch(&self) -> io::Result<()> {
        let Some((program, arguments)) = self.command.split_first() else {
            return Err(io::Error::other(format!("{} has no command", self.name)));
        };
        let mut command = Command::new(program);
        if let Some(home) = std::env::home_dir() {
            command.current_dir(home);
        }
        let own = lists::read(OWN_BUTTONS_FILE).unwrap_or_default();
        if own.iter().any(|id| self.matches(id))
            && let Ok(profile) = std::env::var("DCONF_PROFILE")
        {
            command.env("DCONF_PROFILE", profile + "-own");
        }
        if self.strong_gpu && Path::new(NVIDIA_DRIVER).exists() && Mode::now() != Mode::Saver {
            command.envs(NVIDIA_OFFLOAD);
        }
        command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        Ok(())
    }
}

fn desktops() -> String {
    let own = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let guests = std::env::var_os("XDG_RUNTIME_DIR")
        .and_then(|folder| lists::read_from(&Path::new(&folder).join(GUESTS_FILE)));
    let names = std::iter::once(own).chain(guests.unwrap_or_default());
    names.collect::<Vec<_>>().join(":")
}

fn is_away(id: &str, desktops: &str) -> bool {
    let mut replaced = REPLACED.iter().filter(|(_, other)| *other == id);
    replaced.any(|(world, _)| !desktops.split(':').any(|desktop| desktop == *world))
}

pub fn installed() -> Vec<App> {
    let desktops = desktops();
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for folder in data_folders() {
        let Ok(entries) = fs::read_dir(folder.join("applications")) else {
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path
                .extension()
                .is_none_or(|extension| extension != "desktop")
            {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if !seen.insert(id.to_owned()) {
                continue;
            }
            if let Ok(content) = fs::read_to_string(&path) {
                apps.extend(parse(id, &content, &desktops));
            }
        }
    }
    apps.sort_by_cached_key(|app| app.name.to_lowercase());
    apps
}

pub fn start(id: &str) -> Result<(), Box<dyn Error>> {
    let app = installed().into_iter().find(|app| app.id == id);
    Ok(app.ok_or(format!("{id} is not installed"))?.launch()?)
}

pub fn search(apps: &[App], query: &str, limit: usize) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut ranked: Vec<(u8, usize)> = apps
        .iter()
        .enumerate()
        .filter(|(_, app)| !app.away)
        .filter_map(|(index, app)| Some((rank(&app.name.to_lowercase(), &query)?, index)))
        .collect();
    ranked.sort();
    ranked.truncate(limit);
    ranked.into_iter().map(|(_, index)| index).collect()
}

fn rank(name: &str, query: &str) -> Option<u8> {
    if name.starts_with(query) {
        Some(0)
    } else if name
        .split([' ', '-', ':'])
        .any(|word| word.starts_with(query))
    {
        Some(1)
    } else if name.contains(query) {
        Some(2)
    } else {
        None
    }
}

pub fn data_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::home_dir()?.join(".local/share")));
    let shared = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    order_folders(home, &shared)
}

fn order_folders(home: Option<PathBuf>, shared: &str) -> Vec<PathBuf> {
    let flatpak = home
        .as_ref()
        .map(|home| home.join("flatpak/exports/share"))
        .filter(|flatpak| !shared.split(':').any(|folder| Path::new(folder) == flatpak));
    home.into_iter()
        .chain(flatpak)
        .chain(shared.split(':').map(PathBuf::from))
        .collect()
}

pub fn entry(content: &str) -> impl Iterator<Item = (&str, &str)> {
    content
        .lines()
        .skip_while(|line| line.trim() != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim()))
}

fn parse(id: &str, content: &str, desktops: &str) -> Option<App> {
    let mut app = App {
        id: id.into(),
        away: is_away(id, desktops),
        ..App::default()
    };
    let listed = |value: &str| {
        value
            .split(';')
            .any(|name| !name.is_empty() && desktops.split(':').any(|desktop| desktop == name))
    };
    for (key, value) in entry(content) {
        match key {
            "Type" if value != "Application" => return None,
            "NoDisplay" | "Hidden" | "Terminal" if value == "true" => return None,
            "OnlyShowIn" if !listed(value) => return None,
            "NotShowIn" if listed(value) => return None,
            "Name" => app.name = value.into(),
            "PrefersNonDefaultGPU" => app.strong_gpu = value == "true",
            "Icon" => app.icon = value.into(),
            "StartupWMClass" => app.class = value.into(),
            "Exec" => app.command = split_command(value),
            _ => {}
        }
    }
    (!app.name.is_empty() && !app.command.is_empty()).then_some(app)
}

pub fn split_command(value: &str) -> Vec<String> {
    let mut arguments = Vec::new();
    let mut current = String::new();
    let (mut quoted, mut started) = (false, false);
    let mut characters = value
        .replace("\\\\", "\\")
        .chars()
        .collect::<Vec<_>>()
        .into_iter();
    while let Some(character) = characters.next() {
        match character {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => current.extend(characters.next()),
            '%' if !quoted => match characters.next() {
                Some('%') => current.push('%'),
                _ => continue,
            },
            character if character.is_whitespace() && !quoted => {
                if started || !current.is_empty() {
                    arguments.push(std::mem::take(&mut current));
                }
                started = false;
            }
            character => current.push(character),
        }
    }
    if started || !current.is_empty() {
        arguments.push(current);
    }
    arguments
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> App {
        App {
            name: name.into(),
            ..App::default()
        }
    }

    #[test]
    fn reads_only_the_main_section() {
        let content = "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox %u\nStartupWMClass=Navigator\n[Desktop Action new]\nName=New Window\nExec=other\n";
        let app = parse("firefox", content, "COSMIC").unwrap();
        assert_eq!(app.name, "Firefox");
        assert_eq!(app.command, ["firefox"]);
        assert!(app.matches("navigator") && app.matches("Firefox"));
    }

    #[test]
    fn hides_entries_meant_for_elsewhere() {
        let entry = |extra| format!("[Desktop Entry]\nName=A\nExec=a\n{extra}\n");
        assert!(parse("a", &entry("NoDisplay=true"), "COSMIC").is_none());
        assert!(parse("a", &entry("OnlyShowIn=GNOME;"), "COSMIC").is_none());
        assert!(parse("a", &entry("NotShowIn=COSMIC;"), "COSMIC").is_none());
        assert!(parse("a", &entry("OnlyShowIn=COSMIC;"), "COSMIC").is_some());
    }

    #[test]
    fn what_euphony_replaces_only_shows_when_its_desktop_is_called_in() {
        let content = "[Desktop Entry]\nName=Files\nExec=files\n";
        let files = |desktops: &str| parse("com.system76.CosmicFiles", content, desktops).unwrap();
        let found = |desktops: &str| search(&[files(desktops)], "files", 9).len();
        assert_eq!((files("Euphony").away, found("Euphony")), (true, 0));
        assert_eq!((files("Euphony:COSMIC").away, found("COSMIC")), (false, 1));
        assert!(!parse("firefox", content, "Euphony").unwrap().away);
    }

    #[test]
    fn finds_flatpak_apps_of_the_user_once() {
        let folders = |shared: &str| order_folders(Some("/home/a/.local/share".into()), shared);
        let flatpak = "/home/a/.local/share/flatpak/exports/share";
        let expected = ["/home/a/.local/share", flatpak, "/usr/share"].map(PathBuf::from);
        assert_eq!(folders("/usr/share"), expected);
        assert_eq!(folders(&format!("{flatpak}/:/usr/share")), expected);
    }

    #[test]
    fn splits_quoted_commands() {
        assert_eq!(
            split_command(r#"env A=1 "/opt/My App/run" --rate=50%% %F"#),
            ["env", "A=1", "/opt/My App/run", "--rate=50%"]
        );
        assert_eq!(split_command(r#"sh -c """#), ["sh", "-c", ""]);
    }

    #[test]
    fn launch_reports_missing_programs() {
        let app = |command: &str| App {
            command: split_command(command),
            ..App::default()
        };
        assert!(app("true").launch().is_ok());
        assert!(app("euphony-missing-program").launch().is_err());
        assert!(App::unknown("org.example.Thing").launch().is_err());
    }

    #[test]
    fn games_can_ask_for_the_strong_gpu() {
        let entry = "[Desktop Entry]\nName=Steam\nExec=steam %U\n";
        let asks = |more: &str| {
            parse("steam", &format!("{entry}{more}"), "")
                .unwrap()
                .strong_gpu
        };
        assert!(asks("PrefersNonDefaultGPU=true\n"));
        assert!(!asks(""));
        assert!(!asks("[Desktop Action Store]\nPrefersNonDefaultGPU=true\n"));
    }

    #[test]
    fn search_prefers_the_start_of_the_name() {
        let apps = [named("Bitcoder"), named("Visual Code"), named("Codex")];
        assert_eq!(search(&apps, " CODE", 6), [2, 1, 0]);
        assert_eq!(search(&apps, "code", 1), [2]);
        assert!(search(&apps, " ", 6).is_empty());
    }
}
