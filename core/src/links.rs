use std::{fs, os::unix::fs::PermissionsExt, path::Path};

use euphony_ui::paths::from_address;

use crate::{
    cell::{Cell, Pool, SPACER},
    history::Pools,
};

const SCHEMES: [&str; 5] = ["https://", "http://", "file://", "mailto:", "ftp://"];
const LONGEST: usize = 2048;

fn letter(cell: Cell, pools: &Pools) -> char {
    match cell.cluster() {
        Some(index) => first(&pools.clusters, index),
        None if cell.is_empty() => ' ',
        None => char::from_u32(cell.glyph).unwrap_or(' '),
    }
}

fn first(clusters: &Pool<std::rc::Rc<str>>, index: u32) -> char {
    clusters.get(index).chars().next().unwrap_or(' ')
}

fn belongs(letter: char) -> bool {
    !letter.is_whitespace() && !letter.is_control() && !"\"<>`{}|\\^│".contains(letter)
}

pub fn at(cells: &[Cell], at: usize, pools: &Pools) -> Option<(usize, usize, String)> {
    let cell = *cells.get(at)?;
    if let Some(link) = &pools.extras.get(u32::from(cell.pen.extra)).link {
        let same = |cell: &&Cell| cell.pen.extra == at_extra(cells, at);
        let before = cells[..at].iter().rev().take_while(same).count();
        let after = cells[at..].iter().take_while(same).count();
        return Some((at - before, at + after, link.address.clone()));
    }
    let near = |cell: &&Cell| cell.has(SPACER) || belongs(letter(**cell, pools));
    let before = cells[..at].iter().rev().take(LONGEST).take_while(near);
    let from = at - before.count();
    let to = at + cells[at..].iter().take(LONGEST).take_while(near).count();
    let places: Vec<usize> = (from..to).filter(|at| !cells[*at].has(SPACER)).collect();
    let words: Vec<char> = places.iter().map(|at| letter(cells[*at], pools)).collect();
    let begins = |start: &usize| {
        let mut known = SCHEMES.iter();
        known.any(|scheme| {
            let mut own = words[*start..].iter();
            scheme.chars().all(|letter| own.next() == Some(&letter))
        })
    };
    let start = (0..words.len()).rev().filter(|start| places[*start] <= at);
    let start = start.into_iter().find(begins)?;
    let mut end = words.len();
    while end > start {
        let last = words[end - 1];
        let own = &words[start..end];
        let count = |wanted: char| own.iter().filter(|letter| **letter == wanted).count();
        let loose = match last {
            ')' => count(')') > count('('),
            ']' => count(']') > count('['),
            _ => ".,;:!?'*".contains(last),
        };
        if !loose {
            break;
        }
        end -= 1;
    }
    let last = places[end.checked_sub(1)?] + 1;
    let address: String = words[start..end].iter().collect();
    let whole = !SCHEMES.contains(&address.as_str());
    (whole && at < last).then(|| (places[start], last, address))
}

fn at_extra(cells: &[Cell], at: usize) -> u16 {
    cells[at].pen.extra
}

pub fn may_open(address: &str) -> bool {
    let known = SCHEMES.iter().any(|scheme| address.starts_with(scheme));
    if !known || address.chars().any(char::is_control) {
        return false;
    }
    if !address.starts_with("file://") {
        return true;
    }
    from_address(address).is_some_and(|path| is_plain(&path))
}

fn is_plain(path: &Path) -> bool {
    let program = path.extension().is_some_and(|kind| kind == "desktop");
    fs::metadata(path).is_ok_and(|facts| {
        facts.is_dir() || facts.is_file() && !program && facts.permissions().mode() & 0o111 == 0
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::Pen;

    fn found(words: &str, place: usize) -> Option<String> {
        let cells: Vec<Cell> = words
            .chars()
            .map(|letter| Cell::letter(letter, Pen::default()))
            .collect();
        at(&cells, place, &Pools::new()).map(|(_, _, address)| address)
    }

    #[test]
    fn addresses_are_found_in_plain_words() {
        let words = "see (https://a.org/b_(c)), or http://x.y.";
        assert_eq!(found(words, 9).as_deref(), Some("https://a.org/b_(c)"));
        assert_eq!(found(words, 35).as_deref(), Some("http://x.y"));
        assert_eq!(found(words, 1), None);
        assert_eq!(found(words, 24), None);
        assert_eq!(found("https://", 3), None);
        assert_eq!(found("", 0), None);
    }

    #[test]
    fn only_harmless_addresses_open() {
        assert!(may_open("https://a.org"));
        assert!(may_open("file:///usr"));
        for address in [
            "javascript:x",
            "file:///bin/sh",
            "file:///no/such",
            "-x",
            "ssh://a",
        ] {
            assert!(!may_open(address), "{address}");
        }
    }
}
