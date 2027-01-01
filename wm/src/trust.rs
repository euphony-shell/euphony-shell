use std::{
    env,
    ffi::OsStr,
    fs::{self, File},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use crate::config::{INSTALLED, TRUSTED_PROGRAMS};

type Identity = (u64, u64);

struct Own {
    programs: Vec<(File, Identity)>,
    installed: Option<PathBuf>,
    home: Identity,
}

static OWN: OnceLock<Option<Own>> = OnceLock::new();

pub fn learn_own_programs() {
    let folders = env::var_os("PATH").unwrap_or_default();
    let installed = env::var_os(INSTALLED)
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute());
    OWN.get_or_init(|| Own::learn(&folders, installed));
}

pub fn is_ours(pid: i32) -> bool {
    let process = format!("/proc/{pid}");
    let itself = u32::try_from(pid).is_ok_and(|pid| pid == std::process::id());
    itself
        || OWN
            .get()
            .and_then(Option::as_ref)
            .is_some_and(|own| pid > 0 && own.recognizes(Path::new(&process)))
}

impl Own {
    fn learn(folders: &OsStr, installed: Option<PathBuf>) -> Option<Self> {
        let Some(home) = identity(Path::new("/proc/self/ns/mnt")) else {
            eprintln!("cannot see its own mount namespace, no other program is trusted");
            return None;
        };
        let programs = TRUSTED_PROGRAMS
            .iter()
            .filter_map(|name| {
                let found = find(folders, name);
                if found.is_none() {
                    eprintln!("cannot find {name}, it is not trusted");
                }
                found
            })
            .collect();
        Some(Self {
            programs,
            installed,
            home,
        })
    }

    fn recognizes(&self, process: &Path) -> bool {
        identity(&process.join("ns/mnt")) == Some(self.home)
            && identity(&process.join("exe")).is_some_and(|program| self.knows(program))
    }

    fn knows(&self, program: Identity) -> bool {
        self.programs.iter().any(|(_, own)| *own == program)
            || self.installed.as_ref().is_some_and(|versions| {
                let folders = fs::read_dir(versions).into_iter().flatten().flatten();
                folders.map(|folder| folder.path()).any(|folder| {
                    TRUSTED_PROGRAMS
                        .iter()
                        .any(|name| identity(&folder.join(name)) == Some(program))
                })
            })
    }
}

fn identity(path: &Path) -> Option<Identity> {
    let facts = fs::metadata(path).ok()?;
    Some((facts.dev(), facts.ino()))
}

fn find(folders: &OsStr, name: &str) -> Option<(File, Identity)> {
    env::split_paths(folders)
        .filter(|folder| folder.is_absolute())
        .find_map(|folder| {
            let file = File::open(folder.join(name)).ok()?;
            let facts = file.metadata().ok()?;
            let runnable = facts.is_file() && facts.permissions().mode() & 0o111 != 0;
            runnable.then(|| (file, (facts.dev(), facts.ino())))
        })
}

#[cfg(test)]
mod tests {
    use std::{fs::Permissions, os::unix::fs::symlink, path::PathBuf};

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("euphony-trust-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn program(path: &Path, mode: u32) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "#!/bin/sh\n").unwrap();
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    fn process(at: &Path, program: &Path, home: &Path) -> PathBuf {
        fs::create_dir_all(at.join("ns")).unwrap();
        symlink(program, at.join("exe")).unwrap();
        symlink(home, at.join("ns/mnt")).unwrap();
        at.to_path_buf()
    }

    #[test]
    fn euphony_trusts_itself_and_nothing_unknown() {
        let itself = i32::try_from(std::process::id()).unwrap();
        assert!(is_ours(itself));
        for stranger in [-1, 0, 1, itself + 1_000_000] {
            assert!(!is_ours(stranger), "{stranger}");
        }
    }

    #[test]
    fn programs_are_found_the_way_they_are_started() {
        let folder = folder("find");
        let (hidden, shown) = (folder.join("a"), folder.join("b"));
        program(&hidden.join("euphony-ui"), 0o644);
        program(&shown.join("euphony-ui"), 0o755);
        let folders = env::join_paths([Path::new("relative"), &hidden, &shown]).unwrap();
        let (_, found) = find(&folders, "euphony-ui").unwrap();
        assert_eq!(Some(found), identity(&shown.join("euphony-ui")));
        assert!(find(&folders, "euphony-missing").is_none());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn programs_are_known_by_their_file_and_not_their_name() {
        let folder = folder("known");
        let (real, copy) = (
            folder.join("real/euphony-ui"),
            folder.join("copy/euphony-ui"),
        );
        program(&real, 0o755);
        program(&copy, 0o755);
        let elsewhere = folder.join("elsewhere");
        fs::write(&elsewhere, "").unwrap();
        let home = Path::new("/proc/self/ns/mnt");
        let own = Own {
            programs: vec![(File::open(&real).unwrap(), identity(&real).unwrap())],
            installed: None,
            home: identity(home).unwrap(),
        };
        assert!(own.recognizes(&process(&folder.join("1"), &real, home)));
        assert!(!own.recognizes(&process(&folder.join("2"), &copy, home)));
        assert!(!own.recognizes(&process(&folder.join("3"), &real, &elsewhere)));
        assert!(!own.recognizes(&folder.join("4")));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_installed_version_is_known_and_nothing_beside_them() {
        let folder = folder("installed");
        let versions = folder.join("versions");
        let (older, newer) = (versions.join("1/euphony-ui"), versions.join("2/euphony-ui"));
        let strangers = [
            versions.join("2/euphony-other"),
            folder.join("3/euphony-ui"),
        ];
        for path in [&older, &newer].into_iter().chain(&strangers) {
            program(path, 0o755);
        }
        let home = Path::new("/proc/self/ns/mnt");
        let own = Own {
            programs: Vec::new(),
            installed: Some(versions),
            home: identity(home).unwrap(),
        };
        assert!(own.recognizes(&process(&folder.join("a"), &older, home)));
        assert!(own.recognizes(&process(&folder.join("b"), &newer, home)));
        for (name, stranger) in ["c", "d"].into_iter().zip(&strangers) {
            assert!(!own.recognizes(&process(&folder.join(name), stranger, home)));
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
