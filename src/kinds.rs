use std::{
    collections::HashMap,
    fs,
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use crate::{apps::data_folders, widgets::Icon};

const TABLE: &str = "mime/globs2";
const PLAINEST: &str = "File";
const PACKED: [&str; 14] = [
    "zip", "tar", "compress", "7z", "rar", "gtar", "gzip", "bzip", "xz", "zstd", "deb", "rpm",
    "flatpak", "image",
];
const CODE: [&str; 10] = [
    "json",
    "xml",
    "javascript",
    "shellscript",
    "toml",
    "yaml",
    "sql",
    "x-php",
    "x-ruby",
    "x-perl",
];
const PAGES: [&str; 8] = [
    "pdf",
    "document",
    "msword",
    "epub",
    "excel",
    "powerpoint",
    "rtf",
    "postscript",
];
const PLAIN: [&str; 6] = ["plain", "markdown", "csv", "x-log", "x-readme", "x-copying"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Folder(Option<Icon>),
    Picture,
    Sound,
    Film,
    Words,
    Code,
    Page,
    Pack,
    Plain,
}

impl Family {
    pub fn pictured(self) -> bool {
        matches!(self, Self::Picture | Self::Film | Self::Page)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Kind {
    pub name: &'static str,
    pub words: &'static str,
    pub family: Family,
}

pub static FOLDER: Kind = Kind {
    name: "inode/directory",
    words: "Folder",
    family: Family::Folder(None),
};
pub static LOST: Kind = Kind {
    name: "",
    words: "Broken link",
    family: Family::Plain,
};
pub static ODD: Kind = Kind {
    name: "",
    words: "Special file",
    family: Family::Plain,
};

#[derive(Default)]
pub struct Kinds {
    folders: Vec<PathBuf>,
    ends: HashMap<&'static str, &'static str>,
    names: HashMap<&'static str, &'static str>,
    met: Mutex<HashMap<&'static str, &'static Kind>>,
}

impl Kinds {
    pub fn load() -> Self {
        let folders = data_folders();
        let tables = folders
            .iter()
            .filter_map(|folder| fs::read_to_string(folder.join(TABLE)).ok())
            .map(|text| &*text.leak());
        let kinds = Self::read(tables);
        Self { folders, ..kinds }
    }

    fn read(tables: impl Iterator<Item = &'static str>) -> Self {
        let mut kinds = Self::default();
        for line in tables.flat_map(str::lines) {
            let mut parts = line.splitn(4, ':').skip(1);
            let (Some(kind), Some(pattern)) = (parts.next(), parts.next()) else {
                continue;
            };
            let (table, name) = match pattern.strip_prefix("*.") {
                Some(end) => (&mut kinds.ends, end),
                None => (&mut kinds.names, pattern),
            };
            if !name.contains(['*', '?', '[']) {
                table.entry(name).or_insert(kind);
            }
        }
        kinds
    }

    pub fn of(&self, name: &str) -> &'static Kind {
        let name = self.name_of(name);
        let mut met = self.met.lock().unwrap_or_else(PoisonError::into_inner);
        met.entry(name).or_insert_with(|| {
            Box::leak(Box::new(Kind {
                name,
                words: self.words_of(name).map_or(PLAINEST, |words| words.leak()),
                family: family(name),
            }))
        })
    }

    fn words_of(&self, name: &str) -> Option<String> {
        let files = self.folders.iter().filter(|_| !name.is_empty());
        let mut files = files.map(|folder| folder.join(format!("mime/{name}.xml")));
        described(&files.find_map(|file| fs::read_to_string(file).ok())?)
    }

    fn name_of(&self, name: &str) -> &'static str {
        if let Some(kind) = self.names.get(name) {
            return kind;
        }
        let lower = name.to_lowercase();
        let ends = |name: &str| {
            let dots = name.match_indices('.').map(|(dot, _)| dot + 1);
            dots.filter(|start| *start > 1)
                .find_map(|start| self.ends.get(&name[start..]).copied())
        };
        ends(name).or_else(|| ends(&lower)).unwrap_or_default()
    }
}

fn described(text: &str) -> Option<String> {
    let (_, words) = text.split_once("<comment>")?;
    let (words, _) = words.split_once("</comment>")?;
    let mut letters = words.trim().chars();
    let first = letters.next()?.to_uppercase();
    Some(first.chain(letters).collect()).filter(|words| words != "Unknown")
}

fn family(kind: &str) -> Family {
    let (top, rest) = kind.split_once('/').unwrap_or_default();
    let has = |words: &[&str]| words.iter().any(|word| rest.contains(word));
    match top {
        "image" => Family::Picture,
        "audio" => Family::Sound,
        "video" => Family::Film,
        "text" if PLAIN.contains(&rest) => Family::Words,
        "text" => Family::Code,
        _ if has(&PAGES) => Family::Page,
        _ if has(&CODE) => Family::Code,
        _ if has(&PACKED) => Family::Pack,
        _ => Family::Plain,
    }
}

pub fn ending(name: &str) -> Option<String> {
    let (start, end) = name.rsplit_once('.')?;
    let short = (1..=4).contains(&end.chars().count());
    let plain = end.chars().all(|letter| letter.is_ascii_alphanumeric());
    (short && plain && !start.is_empty()).then(|| end.to_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "\
# made by hand
60:text/x-makefile:Makefile
50:application/x-compressed-tar:*.tar.gz
50:application/gzip:*.gz
50:text/x-c++src:*.C:cs
50:text/x-csrc:*.c:cs
50:image/jpeg:*.jpg
50:text/x-readme:README*
50:application/x-trash:*~
10:image/x-other:*.jpg
";

    #[test]
    fn the_longest_ending_wins() {
        let kinds = Kinds::read([TABLE].into_iter());
        let kind = |name| kinds.of(name).name;
        assert_eq!(kind("notes.tar.gz"), "application/x-compressed-tar");
        assert_eq!(kind("a.b.gz"), "application/gzip");
        assert_eq!(kind("main.C"), "text/x-c++src");
        assert_eq!(kind("main.c"), "text/x-csrc");
        assert_eq!(kind("IMG 1.JPG"), "image/jpeg");
        assert_eq!(kind("Makefile"), "text/x-makefile");
        assert_eq!([kind(".jpg"), kind("jpg"), kind(""), kind("x.")], [""; 4]);
    }

    #[test]
    fn the_system_knows_common_files() {
        let kinds = Kinds::load();
        let expected = [
            ("a.png", Family::Picture),
            ("a.svg", Family::Picture),
            ("a.flac", Family::Sound),
            ("a.mkv", Family::Film),
            ("a.txt", Family::Words),
            ("a.md", Family::Words),
            ("a.rs", Family::Code),
            ("a.json", Family::Code),
            ("a.sh", Family::Code),
            ("a.pdf", Family::Page),
            ("a.docx", Family::Page),
            ("a.odt", Family::Page),
            ("a.zip", Family::Pack),
            ("a.tar.xz", Family::Pack),
            ("a.deb", Family::Pack),
            ("a.unknown", Family::Plain),
        ];
        for (name, wanted) in expected {
            let kind = kinds.of(name);
            assert_eq!(kind.family, wanted, "{name} {}", kind.name);
        }
        assert!(std::ptr::eq(kinds.of("a.pdf"), kinds.of("b.PDF")));
        assert_eq!(kinds.of("a.unknown").words, "File");
    }

    #[test]
    fn a_kind_is_told_in_plain_words() {
        let words = |text: &str| described(text).unwrap_or_default();
        let text = "<mime-type>\n  <comment xml:lang=\"id\">citra</comment>\n";
        assert_eq!(words(text), "");
        let text = format!("{text}  <comment> zip archive </comment>\n");
        assert_eq!(words(&text), "Zip archive");
        assert_eq!(words("<comment>Unknown</comment>"), "");
        assert_eq!(words("<comment></comment>"), "");
        assert_eq!(words("<comment>cut"), "");
    }

    #[test]
    fn short_endings_become_labels() {
        assert_eq!(ending("song.flac").as_deref(), Some("FLAC"));
        assert_eq!(ending("a.tar.gz").as_deref(), Some("GZ"));
        assert_eq!(ending("book.sqlite3"), None);
        assert_eq!(
            [ending(".bashrc"), ending("plain"), ending("dot.")],
            [None, None, None]
        );
    }
}
