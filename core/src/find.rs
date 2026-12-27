use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use euphony_ui::field::Field;

use crate::{
    cell::{Cell, SPACER},
    choice::Spot,
    config::FIND_AT_ONCE,
    term::Term,
};

const MOST: usize = 100_000;

pub struct Find {
    pub field: Field,
    pub current: Option<usize>,
    found: VecDeque<(Spot, usize)>,
    sought: String,
    oldest: u64,
    newest: u64,
    busy: bool,
}

#[derive(Default)]
struct Reader {
    sought: Vec<char>,
    exact: bool,
    cells: Vec<Cell>,
    letters: Vec<char>,
    places: Vec<usize>,
    word: String,
}

fn small(letter: char) -> char {
    if letter.is_ascii() {
        letter.to_ascii_lowercase()
    } else {
        letter.to_lowercase().next().unwrap_or(letter)
    }
}

impl Reader {
    fn new(sought: &str) -> Self {
        let exact = sought.chars().any(char::is_uppercase);
        let same = |letter: char| if exact { letter } else { small(letter) };
        Self {
            sought: sought.chars().map(same).collect(),
            exact,
            ..Self::default()
        }
    }

    fn line(&mut self, term: &mut Term, line: u64, mut hit: impl FnMut((Spot, usize))) {
        if !term.read(line, &mut self.cells) {
            return;
        }
        self.letters.clear();
        self.places.clear();
        for (at, cell) in self.cells.iter().enumerate() {
            if cell.has(SPACER) {
                continue;
            }
            self.word.clear();
            let single = [char::from_u32(cell.glyph.max(32)).unwrap_or(' ')];
            let joined;
            let own = match cell.cluster() {
                Some(_) => {
                    cell.write(&term.pools.clusters, &mut self.word);
                    joined = self.word.chars().collect::<Vec<_>>();
                    joined.as_slice()
                }
                None => &single,
            };
            for letter in own {
                self.letters
                    .push(if self.exact { *letter } else { small(*letter) });
                self.places.push(at);
            }
        }
        let length = self.sought.len();
        let mut start = 0;
        while start + length <= self.letters.len() {
            if self.letters[start..start + length] != self.sought[..] {
                start += 1;
                continue;
            }
            let after = start + length;
            let end = self.places.get(after).copied().unwrap_or(self.cells.len());
            let at = self.places[start];
            hit((Spot { line, at }, end));
            start = after;
        }
    }
}

impl Find {
    pub fn new() -> Self {
        Self {
            field: Field::new(String::new(), 0).for_any_words(),
            current: None,
            found: VecDeque::new(),
            sought: String::new(),
            oldest: 0,
            newest: 0,
            busy: false,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.busy || self.sought != self.field.words()
    }

    pub fn is_blank(&self) -> bool {
        self.sought.is_empty()
    }

    pub fn place(&self) -> Option<(Spot, usize)> {
        self.found.get(self.current?).copied()
    }

    pub fn on_row(&self, start: Spot, length: usize) -> impl Iterator<Item = (usize, usize, bool)> {
        let line = |(spot, _): &(Spot, usize)| spot.line < start.line;
        let from = self.found.partition_point(line);
        let own = self.found.range(from..).enumerate();
        own.take_while(move |(_, (spot, _))| spot.line == start.line)
            .filter_map(move |(index, (spot, end))| {
                let left = spot.at.max(start.at) - start.at;
                let right = end.saturating_sub(start.at).min(length);
                let current = self.current == Some(from + index);
                (left < right).then_some((left, right, current))
            })
    }

    pub fn refresh(&mut self, term: &mut Term) -> bool {
        self.refresh_within(term, FIND_AT_ONCE)
    }

    fn refresh_within(&mut self, term: &mut Term, patience: Duration) -> bool {
        let begun = Instant::now();
        let first = term.first_line();
        let fixed = term.history.end().max(first);
        if self.sought != self.field.words() {
            self.sought = self.field.words().into();
            self.found.clear();
            self.current = None;
            (self.oldest, self.newest) = (fixed, fixed);
        }
        let had = self.current.is_some();
        let gone = self.found.partition_point(|(spot, _)| spot.line < first);
        self.found.drain(..gone);
        self.current = self.current.and_then(|at| at.checked_sub(gone));
        let kept = self
            .found
            .partition_point(|(spot, _)| spot.line < self.newest);
        self.found.truncate(kept);
        let mut reader = Reader::new(&self.sought);
        let blank = self.sought.is_empty();
        if !blank {
            for line in self.newest.max(first)..=term.end_line() {
                if self.found.len() < MOST {
                    reader.line(term, line, |hit| self.found.push_back(hit));
                }
            }
        }
        self.newest = fixed;
        self.oldest = self.oldest.max(first);
        let mut own = Vec::new();
        while !blank && self.oldest > first && self.found.len() < MOST {
            self.oldest -= 1;
            reader.line(term, self.oldest, |hit| own.push(hit));
            self.current = self.current.map(|at| at + own.len());
            while let Some(hit) = own.pop() {
                self.found.push_front(hit);
            }
            if self.oldest.is_multiple_of(32) && begun.elapsed() >= patience {
                break;
            }
        }
        self.busy = !blank && self.oldest > first && self.found.len() < MOST;
        let last = self.found.len().checked_sub(1);
        self.current = self.current.filter(|at| Some(*at) <= last).or(last);
        !had && self.current.is_some()
    }

    pub fn go(&mut self, older: bool) {
        let count = self.found.len();
        self.current = self.current.map(|at| {
            if older {
                (at + count - 1) % count
            } else {
                (at + 1) % count
            }
        });
    }

    pub fn note(&self) -> String {
        match self.current {
            Some(at) => format!("{} of {}", at + 1, self.found.len()),
            None if self.is_blank() => String::new(),
            None if self.busy => String::new(),
            None => "Nothing found".into(),
        }
    }
}

impl Default for Find {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use euphony_ui::theme::DEFAULT;

    use super::*;
    use crate::{look::colors, parser::Parser};

    #[test]
    fn it_finds_old_and_new_lines() {
        let mut term = Term::new((10, 2), 100, colors(&DEFAULT.theme(), 0.5));
        let feed = |term: &mut Term, words: &str| {
            Parser::default().feed(words.as_bytes(), term);
        };
        feed(&mut term, "Cat /tmp cat\r\n日cat\r\nend\r\n");
        let mut find = Find::new();
        find.field.write("cat");
        assert!(find.refresh(&mut term));
        assert_eq!(find.note(), "3 of 3");
        assert_eq!(find.place(), Some((Spot { line: 1, at: 2 }, 5)));
        let row = |find: &Find, line, at| find.on_row(Spot { line, at }, 10).collect::<Vec<_>>();
        assert_eq!(row(&find, 0, 0), [(0, 3, false), (9, 10, false)]);
        assert_eq!(row(&find, 0, 10), [(0, 2, false)]);
        find.go(true);
        assert_eq!(find.note(), "2 of 3");
        find.go(false);
        find.go(false);
        assert_eq!(find.note(), "1 of 3");
        feed(&mut term, "more cat\r\n\r\n\r\n");
        assert!(!find.refresh(&mut term));
        assert_eq!(find.note(), "1 of 4");
        find.field.write("X/");
        find.refresh(&mut term);
        assert_eq!(
            (find.field.words(), find.note()),
            ("catX/", "Nothing found".into())
        );
        let mut exact = Find::new();
        exact.field.write("Cat");
        exact.refresh(&mut term);
        assert_eq!(exact.note(), "1 of 1");
    }

    #[test]
    fn a_long_history_is_searched_bit_by_bit() {
        let mut term = Term::new((20, 5), 5000, colors(&DEFAULT.theme(), 0.5));
        let words: String = (0..3000).map(|line| format!("a{line} a\r\n")).collect();
        Parser::default().feed(words.as_bytes(), &mut term);
        let mut find = Find::new();
        find.field.write("a");
        assert!(find.refresh_within(&mut term, Duration::ZERO));
        let last = find.place();
        assert!(find.is_busy() && find.found.len() < 200);
        find.go(true);
        find.go(true);
        let chosen = find.place();
        assert_ne!(chosen, last);
        let mut rounds = 0;
        while find.is_busy() {
            assert!(!find.refresh_within(&mut term, Duration::ZERO));
            rounds += 1;
        }
        assert!(rounds > 50);
        assert_eq!((find.place(), find.note()), (chosen, "5998 of 6000".into()));
        assert!(find.found.iter().is_sorted());
    }
}
