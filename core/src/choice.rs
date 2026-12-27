use crate::{
    cell::{Cell, SPACER},
    config::DELIMITERS,
    history::breaks,
    term::Term,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Spot {
    pub line: u64,
    pub at: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Letters,
    Words,
    Lines,
    Block,
}

type Span = (Spot, Spot);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub kind: Kind,
    begun: Span,
    head: Span,
    columns: (usize, usize),
}

fn is_delimiter(cell: Cell) -> bool {
    let letter = char::from_u32(cell.glyph);
    cell.is_empty() || letter.is_some_and(|it| it.is_whitespace() || DELIMITERS.contains(it))
}

fn word(cells: &[Cell], at: usize) -> (usize, usize) {
    let Some(cell) = cells.get(at) else {
        return (at, at);
    };
    let whole = |other: &Cell| {
        other.has(SPACER)
            || if is_delimiter(*cell) {
                other.glyph == cell.glyph
            } else {
                !is_delimiter(*other)
            }
    };
    let before = cells[..at].iter().rev().take_while(|cell| whole(cell));
    let after = cells[at..].iter().take_while(|cell| whole(cell));
    (at - before.count(), at + after.count())
}

impl Choice {
    pub fn new(kind: Kind, term: &mut Term, spot: Spot, column: usize) -> Self {
        let span = Self::span(kind, term, spot, column);
        Self {
            kind,
            begun: span,
            head: span,
            columns: (column, column),
        }
    }

    pub fn all(term: &Term) -> Self {
        let first = Spot {
            line: term.first_line(),
            at: 0,
        };
        let last = Spot {
            line: term.end_line(),
            at: 0,
        };
        Self {
            kind: Kind::Lines,
            begun: (first, first),
            head: (last, last),
            columns: (0, 0),
        }
    }

    fn span(kind: Kind, term: &mut Term, spot: Spot, column: usize) -> Span {
        match kind {
            Kind::Letters => (spot, spot),
            Kind::Block => {
                let at = spot.at.saturating_sub(column);
                (Spot { at, ..spot }, Spot { at, ..spot })
            }
            Kind::Words => {
                let mut cells = Vec::new();
                term.read(spot.line, &mut cells);
                let (from, to) = word(&cells, spot.at);
                (Spot { at: from, ..spot }, Spot { at: to, ..spot })
            }
            Kind::Lines => (
                Spot { at: 0, ..spot },
                Spot {
                    line: spot.line + 1,
                    at: 0,
                },
            ),
        }
    }

    pub fn reach(&mut self, term: &mut Term, spot: Spot, column: usize) {
        self.head = Self::span(self.kind, term, spot, column);
        self.columns.1 = column;
    }

    pub fn range(&self) -> Span {
        (self.begun.0.min(self.head.0), self.begun.1.max(self.head.1))
    }

    fn sides(&self) -> (usize, usize) {
        let (one, other) = self.columns;
        (one.min(other), one.max(other))
    }

    pub fn is_empty(&self) -> bool {
        if self.kind == Kind::Block {
            return self.columns.0 == self.columns.1;
        }
        let (from, to) = self.range();
        from >= to
    }

    pub fn on_row(
        &self,
        start: Spot,
        length: usize,
        ends: Option<usize>,
    ) -> Option<(usize, usize)> {
        let (from, to) = self.range();
        let (left, right) = if self.kind == Kind::Block {
            if start < from || start > to {
                return None;
            }
            self.sides()
        } else {
            if start.line < from.line || start.line > to.line {
                return None;
            }
            let left = if from.line == start.line {
                from.at.saturating_sub(start.at)
            } else {
                0
            };
            let right = if to.line == start.line {
                to.at.saturating_sub(start.at).min(length)
            } else {
                ends.unwrap_or(length)
            };
            (left, right)
        };
        (left < right).then_some((left, right))
    }

    pub fn words(&self, term: &mut Term) -> String {
        let (from, to) = self.range();
        let mut words = String::new();
        if self.is_empty() {
            return words;
        }
        let columns = term.columns;
        let mut cells = Vec::new();
        for line in from.line.max(term.first_line())..=to.line {
            if !term.read(line, &mut cells) {
                break;
            }
            if self.kind == Kind::Block {
                let (left, right) = self.sides();
                for (start, end) in breaks(&cells, columns) {
                    let spot = Spot { line, at: start };
                    if spot >= from && spot <= to {
                        let row = &cells[start..end];
                        write(
                            term,
                            &row[left.min(row.len())..right.min(row.len())],
                            &mut words,
                        );
                        words.push('\n');
                    }
                }
                continue;
            }
            let left = if line == from.line { from.at } else { 0 };
            let right = if line == to.line { to.at } else { cells.len() };
            let right = right.min(cells.len());
            write(term, &cells[left.min(right)..right], &mut words);
            if line < to.line {
                words.push('\n');
            }
        }
        if self.kind == Kind::Block {
            words.pop();
        }
        words
    }
}

fn write(term: &Term, cells: &[Cell], words: &mut String) {
    let begun = words.len();
    for cell in cells {
        cell.write(&term.pools.clusters, words);
    }
    let length = words[begun..].trim_end_matches(' ').len();
    words.truncate(begun + length);
}

#[cfg(test)]
mod tests {
    use euphony_ui::theme::DEFAULT;

    use super::*;
    use crate::{look::colors, parser::Parser};

    fn term(size: (usize, usize), words: &str) -> Term {
        let mut term = Term::new(size, 100, colors(&DEFAULT.theme(), 0.5));
        Parser::default().feed(words.as_bytes(), &mut term);
        term
    }

    fn chosen(term: &mut Term, kind: Kind, from: (u64, usize), to: (u64, usize)) -> String {
        let spot = |(line, at)| Spot { line, at };
        let columns = term.columns;
        let mut choice = Choice::new(kind, term, spot(from), from.1 % columns);
        choice.reach(term, spot(to), to.1 % columns);
        choice.words(term)
    }

    #[test]
    fn letters_words_lines_and_blocks() {
        let mut term = term((10, 3), "one two\r\nthree(four)five six\r\n日本 x\r\nlast");
        let mut chosen = |kind, from, to| chosen(&mut term, kind, from, to);
        assert_eq!(chosen(Kind::Letters, (0, 4), (1, 3)), "two\nthr");
        assert_eq!(chosen(Kind::Letters, (1, 3), (0, 4)), "two\nthr");
        assert_eq!(chosen(Kind::Letters, (0, 4), (0, 4)), "");
        assert_eq!(chosen(Kind::Words, (1, 7), (1, 7)), "four");
        assert_eq!(chosen(Kind::Words, (1, 12), (1, 7)), "four)five");
        assert_eq!(chosen(Kind::Lines, (1, 9), (1, 9)), "three(four)five six\n");
        assert_eq!(chosen(Kind::Letters, (2, 0), (2, 2)), "日");
        assert_eq!(chosen(Kind::Block, (0, 1), (1, 3)), "ne\nhr");
        assert_eq!(chosen(Kind::Words, (9, 50), (9, 50)), "");
        let all = Choice::all(&term).words(&mut term);
        assert_eq!(all, "one two\nthree(four)five six\n日本 x\nlast\n");
    }

    #[test]
    fn rows_know_which_part_of_them_is_chosen() {
        let mut term = term((10, 3), "abcdefghijklmno\r\nshort");
        let spot = |line, at| Spot { line, at };
        let mut choice = Choice::new(Kind::Letters, &mut term, spot(0, 3), 3);
        choice.reach(&mut term, spot(1, 2), 2);
        assert_eq!(choice.on_row(spot(0, 0), 10, None), Some((3, 10)));
        assert_eq!(choice.on_row(spot(0, 10), 5, Some(10)), Some((0, 10)));
        assert_eq!(choice.on_row(spot(1, 0), 5, Some(10)), Some((0, 2)));
        assert_eq!(choice.on_row(spot(2, 0), 0, Some(10)), None);
    }
}
