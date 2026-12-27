use std::{
    env, io,
    path::PathBuf,
    process::{Command, Stdio},
};

use zbus::{Connection, interface};

use crate::paths::from_address;

const NAME: &str = "org.freedesktop.FileManager1";
const PATH: &str = "/org/freedesktop/FileManager1";
const AT_ONCE: usize = 8;

struct Guide;

pub async fn join(connection: &Connection) -> zbus::Result<()> {
    connection.object_server().at(PATH, Guide).await?;
    connection.request_name(NAME).await
}

fn places(addresses: &[String], inside: bool) -> Vec<PathBuf> {
    let mut places: Vec<PathBuf> = Vec::new();
    for path in addresses.iter().filter_map(|address| from_address(address)) {
        let same = |place: &PathBuf| place.parent() == path.parent();
        let known = if inside {
            places.contains(&path)
        } else {
            places.iter().any(same)
        };
        if !known {
            places.push(path);
        }
    }
    places.truncate(AT_ONCE);
    places
}

fn open(places: Vec<PathBuf>) -> io::Result<()> {
    let program = env::current_exe()?;
    for place in places {
        Command::new("setsid")
            .arg("--fork")
            .arg(&program)
            .arg("index")
            .arg(place)
            .stdin(Stdio::null())
            .status()?;
    }
    Ok(())
}

fn show(addresses: &[String], inside: bool) {
    if let Err(error) = open(places(addresses, inside)) {
        eprintln!("cannot show a folder: {error}");
    }
}

#[interface(name = "org.freedesktop.FileManager1")]
impl Guide {
    fn show_folders(&self, addresses: Vec<String>, _startup: String) {
        show(&addresses, true);
    }

    fn show_items(&self, addresses: Vec<String>, _startup: String) {
        show(&addresses, false);
    }

    fn show_item_properties(&self, addresses: Vec<String>, _startup: String) {
        show(&addresses, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_folder_opens_once() {
        let addresses = [
            "file:///home/a/one%20song.flac",
            "file:///home/a/two.flac",
            "https://example.org/three",
            "file:///srv/four",
        ]
        .map(String::from);
        let expected = ["/home/a/one song.flac", "/srv/four"].map(PathBuf::from);
        assert_eq!(places(&addresses, false), expected);
        assert_eq!(places(&addresses, true).len(), 3);
        let many: Vec<String> = (0..50).map(|name| format!("file:///{name}/a")).collect();
        assert_eq!(places(&many, false).len(), AT_ONCE);
    }
}
