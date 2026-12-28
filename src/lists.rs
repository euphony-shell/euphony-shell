use std::{
    fs, io,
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
    let content = fs::read_to_string(path).ok()?;
    let ids = content.lines().map(str::trim).filter(|id| !id.is_empty());
    Some(ids.map(String::from).collect())
}

pub fn write_to(path: &Path, lines: &[String]) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let draft = path.with_extension("new");
    let content: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(&draft, content)?;
    fs::rename(draft, path)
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
}
