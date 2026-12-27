use std::{
    env, fs,
    path::{Path, PathBuf},
};

use crate::text::capitalized;

const MANAGER: &str = "euphony-shell";
const COMPONENT: &str = "euphony-ui";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub running: Option<String>,
    pub versions: Vec<(String, String)>,
    pub memory: Vec<(String, u64)>,
}

pub fn gather() -> Facts {
    let running = env::var_os("XDG_RUNTIME_DIR")
        .map(|folder| PathBuf::from(folder).join("euphony-session/version"))
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|version| version.trim().to_owned())
        .filter(|version| !version.is_empty());
    let store = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(env::home_dir()?.join(".local/share")))
        .map(|folder| folder.join("euphony"));
    Facts {
        versions: store.map_or_else(Vec::new, |store| versions(&store, running.as_deref())),
        memory: memory(Path::new("/proc")),
        running,
    }
}

fn versions(store: &Path, running: Option<&str>) -> Vec<(String, String)> {
    let next = fs::read_link(store.join("current")).ok();
    let next = next.as_deref().and_then(Path::file_name);
    let Ok(folders) = fs::read_dir(store.join("versions")) else {
        return Vec::new();
    };
    let mut versions: Vec<(String, String)> = folders
        .flatten()
        .filter_map(|folder| {
            let name = folder.file_name().into_string().ok()?;
            let holds = |mark: &str| folder.path().join(mark).exists();
            let words = [
                (running == Some(&*name), "running"),
                (
                    next.is_some_and(|next| next == &*name) && running != Some(&*name),
                    "next login",
                ),
                (holds("healthy"), "healthy"),
                (holds("broken"), "broken"),
            ];
            let words: Vec<&str> = words
                .into_iter()
                .filter_map(|(is, word)| is.then_some(word))
                .collect();
            Some((name, words.join(", ")))
        })
        .collect();
    versions.sort_unstable_by(|one, other| other.cmp(one));
    versions
}

fn part(program: &str, command: &str) -> Option<String> {
    match program {
        MANAGER => Some("Window manager".into()),
        COMPONENT => Some(match command.split('\0').nth(1).unwrap_or_default() {
            "" => "Horizon".into(),
            "orbit" => "The Orbit".into(),
            other => capitalized(other),
        }),
        _ => None,
    }
}

fn memory(processes: &Path) -> Vec<(String, u64)> {
    let mut parts = Vec::new();
    for process in fs::read_dir(processes).into_iter().flatten().flatten() {
        let name = process.file_name();
        if !name.as_encoded_bytes().iter().all(u8::is_ascii_digit) {
            continue;
        }
        let read = |file: &str| fs::read_to_string(process.path().join(file)).unwrap_or_default();
        let Some(name) = part(read("comm").trim(), &read("cmdline")) else {
            continue;
        };
        if let Some(kilobytes) = share(&read("smaps_rollup")) {
            parts.push((name, kilobytes));
        }
    }
    parts.sort_unstable_by(|(_, one), (_, other)| other.cmp(one));
    parts
}

fn share(rollup: &str) -> Option<u64> {
    let line = rollup.lines().find_map(|line| line.strip_prefix("Pss:"))?;
    line.trim().split(' ').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("euphony-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn versions_tell_which_one_runs_and_which_one_is_next() {
        let store = folder("versions");
        for (name, mark) in [("1", "broken"), ("2", "healthy"), ("3", "euphony-ui")] {
            let version = store.join("versions").join(name);
            fs::create_dir_all(&version).unwrap();
            fs::write(version.join(mark), "").unwrap();
        }
        std::os::unix::fs::symlink("versions/3", store.join("current")).unwrap();
        let words = |words: &[(&str, &str)]| -> Vec<(String, String)> {
            let owned = |(name, words): &(&str, &str)| (name.to_string(), words.to_string());
            words.iter().map(owned).collect()
        };
        assert_eq!(
            versions(&store, Some("2")),
            words(&[
                ("3", "next login"),
                ("2", "running, healthy"),
                ("1", "broken")
            ])
        );
        assert_eq!(versions(&store, Some("3"))[0].1, "running");
        assert_eq!(versions(&store.join("nothing"), None), []);
        fs::remove_dir_all(store).unwrap();
    }

    #[test]
    fn only_parts_of_euphony_count() {
        let processes = folder("memory");
        let parts = [
            ("10", "euphony-shell", "euphony-shell\0", 90_000),
            ("11", "euphony-ui", "euphony-ui\0", 30_000),
            ("12", "euphony-ui", "euphony-ui\0symmetry\0", 15_000),
            ("13", "firefox", "firefox\0", 900_000),
            ("self", "euphony-ui", "euphony-ui\0symmetry\0", 15_000),
        ];
        for (id, name, command, kilobytes) in parts {
            let process = processes.join(id);
            fs::create_dir_all(&process).unwrap();
            fs::write(process.join("comm"), format!("{name}\n")).unwrap();
            fs::write(process.join("cmdline"), command).unwrap();
            let rollup = format!("7f-8f ---p [rollup]\nRss: 1 kB\nPss:   {kilobytes} kB\n");
            fs::write(process.join("smaps_rollup"), rollup).unwrap();
        }
        let expected = [
            ("Window manager", 90_000),
            ("Horizon", 30_000),
            ("Symmetry", 15_000),
        ];
        let expected = expected.map(|(name, kilobytes)| (name.to_owned(), kilobytes));
        assert_eq!(memory(&processes), expected);
        fs::remove_dir_all(processes).unwrap();
    }
}
