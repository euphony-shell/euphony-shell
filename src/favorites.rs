use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::config::{DEFAULT_FAVORITES, FAVORITES_FILE};

pub fn load() -> Vec<String> {
    path()
        .and_then(|path| read(&path))
        .unwrap_or_else(|| DEFAULT_FAVORITES.map(String::from).to_vec())
}

pub fn save(favorites: &[String]) -> io::Result<()> {
    let path = path().ok_or_else(|| io::Error::other("no config directory"))?;
    write(&path, favorites)
}

fn path() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::home_dir()?.join(".config")))
        .map(|directory| directory.join(FAVORITES_FILE))
}

fn read(path: &Path) -> Option<Vec<String>> {
    let content = fs::read_to_string(path).ok()?;
    let ids = content.lines().map(str::trim).filter(|id| !id.is_empty());
    Some(ids.map(String::from).collect())
}

fn write(path: &Path, favorites: &[String]) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let draft = path.with_extension("new");
    fs::write(&draft, favorites.join("\n") + "\n")?;
    fs::rename(draft, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_survive_a_round_trip() {
        let directory = std::env::temp_dir().join(format!("euphony-test-{}", std::process::id()));
        let path = directory.join("nested/favorites");
        let favorites = ["firefox", "The Witcher 3"].map(String::from);
        assert!(read(&path).is_none());
        write(&path, &favorites).unwrap();
        assert_eq!(read(&path).unwrap(), favorites);
        write(&path, &[]).unwrap();
        assert!(read(&path).unwrap().is_empty());
        fs::remove_dir_all(directory).unwrap();
    }
}
