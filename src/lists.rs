use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

pub fn read(file: &str) -> Option<Vec<String>> {
    read_from(&locate(file)?)
}

pub fn write(file: &str, ids: &[String]) -> io::Result<()> {
    let path = locate(file).ok_or_else(|| io::Error::other("no config directory"))?;
    write_to(&path, ids)
}

pub fn locate(file: &str) -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::home_dir()?.join(".config")))
        .map(|directory| directory.join(file))
}

pub fn runtime(file: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join(file))
}

pub fn read_from(path: &Path) -> Option<Vec<String>> {
    let content = fs::read(path).ok()?;
    let content = String::from_utf8_lossy(&content);
    let ids = content.lines().map(str::trim).filter(|id| !id.is_empty());
    Some(ids.map(String::from).collect())
}

pub fn write_to(path: &Path, lines: &[String]) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let draft = path.with_extension("new");
    let content: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let mut file = File::create(&draft)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    fs::rename(draft, path)
}

pub fn renew(path: &Path, lines: &[String], strange: impl Fn(&str) -> bool) -> io::Result<()> {
    let name = |line: &str| line.split('=').next().unwrap_or_default().trim().to_owned();
    let named: HashSet<String> = lines.iter().map(|line| name(line)).collect();
    let mut kept = read_from(path).unwrap_or_default();
    kept.retain(|line| line.starts_with('#') || strange(line) && !named.contains(&name(line)));
    write_to(path, &[lines, &kept].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_survive_a_round_trip() {
        let directory = std::env::temp_dir().join(format!("euphony-test-{}", std::process::id()));
        let path = directory.join("nested/list");
        let ids = ["firefox", "The Witcher 3"].map(String::from);
        assert!(read_from(&path).is_none());
        write_to(&path, &ids).unwrap();
        assert_eq!(read_from(&path).unwrap(), ids);
        write_to(&path, &[]).unwrap();
        assert!(read_from(&path).unwrap().is_empty());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn renewing_a_list_keeps_what_it_does_not_know() {
        let directory = std::env::temp_dir().join(format!("euphony-renew-{}", std::process::id()));
        let path = directory.join("list");
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            &path,
            b"# mine\nsize = huge\nlater = 1\nold = 2\nlat\xe9 = 3\n",
        )
        .unwrap();
        let lines = ["size = 3".to_owned()];
        renew(&path, &lines, |line| !line.starts_with("old")).unwrap();
        let expected = ["size = 3", "# mine", "later = 1", "lat\u{fffd} = 3"];
        assert_eq!(read_from(&path).unwrap(), expected);
        fs::remove_dir_all(directory).unwrap();
    }
}
