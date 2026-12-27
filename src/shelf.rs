use std::{fs, io, path::PathBuf};

use crate::theme::Choices;

const MOST: usize = 60;

pub struct Shelf(PathBuf);

impl Shelf {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder)
    }

    pub fn looks(&self) -> Vec<(String, Choices)> {
        let entries = fs::read_dir(&self.0).into_iter().flatten().flatten();
        let mut found: Vec<_> = entries
            .filter(|entry| entry.path().extension().is_none_or(|end| end != "new"))
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let age = entry.metadata().ok()?;
                let kept = age.is_file() && !name.starts_with('.');
                kept.then_some((age.modified().ok()?, name))
            })
            .collect();
        found.sort();
        found.truncate(MOST);
        found
            .into_iter()
            .filter_map(|(_, name)| Some((name.clone(), Choices::read(&self.0.join(name))?)))
            .collect()
    }

    pub fn keep(&self, look: Choices) -> io::Result<String> {
        if self.looks().len() >= MOST {
            return Err(io::Error::other(format!("{MOST} looks is the most")));
        }
        let names = (1..).map(|number| format!("Look {number}"));
        let free = names.into_iter().find(|name| !self.0.join(name).exists());
        let name = free.unwrap_or_default();
        look.save(&self.0.join(&name))?;
        Ok(name)
    }

    pub fn remove(&self, name: &str) -> io::Result<()> {
        fs::remove_file(self.0.join(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::DEFAULT;

    #[test]
    fn looks_are_kept_in_order_and_removed_by_name() {
        let folder = std::env::temp_dir().join(format!("euphony-shelf-{}", std::process::id()));
        let shelf = Shelf::new(folder.clone());
        assert!(shelf.looks().is_empty());
        let round = Choices {
            corners: 24,
            ..DEFAULT
        };
        assert_eq!(shelf.keep(DEFAULT).unwrap(), "Look 1");
        std::thread::sleep(std::time::Duration::from_millis(12));
        assert_eq!(shelf.keep(round).unwrap(), "Look 2");
        fs::write(folder.join(".hidden"), "").unwrap();
        fs::write(folder.join("Look 3.new"), "").unwrap();
        fs::create_dir(folder.join("more")).unwrap();
        let both = [("Look 1".into(), DEFAULT), ("Look 2".into(), round)];
        assert_eq!(shelf.looks(), both);
        shelf.remove("Look 1").unwrap();
        assert!(shelf.remove("Look 1").is_err());
        assert_eq!(shelf.looks(), both[1..]);
        assert_eq!(shelf.keep(DEFAULT).unwrap(), "Look 1");
        for _ in 2..MOST {
            shelf.keep(round).unwrap();
        }
        let full = shelf.keep(round).unwrap_err().to_string();
        assert_eq!(full, "60 looks is the most");
        assert_eq!(shelf.looks().len(), MOST);
        fs::remove_dir_all(folder).unwrap();
    }
}
