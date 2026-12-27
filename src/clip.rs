use std::path::PathBuf;

use crate::paths::{address, from_address};

const MARKED: &str = "x-special/gnome-copied-files";
const ADDRESSES: &str = "text/uri-list";
const WORDS: &str = "text/plain;charset=utf-8";

pub const FILES: &[&str] = &[MARKED, ADDRESSES];
pub const TEXT: &[&str] = &[WORDS, "UTF8_STRING", "text/plain"];

pub type Piece = (&'static str, String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Errand {
    Offer(Vec<Piece>),
    Fetch(&'static [&'static str]),
    OfferChosen(String),
    FetchChosen,
    Tell(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Load {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

impl Load {
    pub fn offer(&self) -> Errand {
        let addresses: Vec<String> = self.paths.iter().map(|path| address(path)).collect();
        let places = self.paths.iter().map(|path| path.to_string_lossy());
        let word = if self.cut { "cut" } else { "copy" };
        Errand::Offer(vec![
            (MARKED, format!("{word}\n{}", addresses.join("\n"))),
            (
                ADDRESSES,
                addresses.iter().map(|line| format!("{line}\r\n")).collect(),
            ),
            (WORDS, places.collect::<Vec<_>>().join("\n")),
        ])
    }

    pub fn read((_, words): &Piece) -> Option<Self> {
        let paths: Vec<PathBuf> = words.lines().filter_map(from_address).collect();
        let cut = words.lines().next() == Some("cut");
        (!paths.is_empty()).then_some(Self { paths, cut })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_survive_the_way_through_the_clipboard() {
        for cut in [true, false] {
            let paths = ["/a/one é.txt", "/b/100% #2"].map(PathBuf::from).to_vec();
            let load = Load { paths, cut };
            let Errand::Offer(pieces) = load.offer() else {
                panic!("nothing is offered")
            };
            assert_eq!(Load::read(&pieces[0]), Some(load.clone()));
            let copied = Load { cut: false, ..load };
            assert_eq!(Load::read(&pieces[1]), Some(copied));
            assert_eq!(Load::read(&pieces[2]), None);
            assert_eq!(pieces[2].1, "/a/one é.txt\n/b/100% #2");
        }
    }
}
