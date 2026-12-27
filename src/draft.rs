use std::ops::Range;

use crate::letters::joins;

const MOST_STEPS: usize = 2000;
const MOST_BYTES: usize = 48 << 20;
const CLUSTER: usize = 96;

struct Edit {
    id: u64,
    at: usize,
    old: String,
    new: String,
    before: (usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub at: usize,
    pub gone: usize,
    pub came: usize,
}

#[derive(Default)]
pub struct Draft {
    text: String,
    caret: usize,
    other: usize,
    past: Vec<Edit>,
    future: Vec<Edit>,
    base: u64,
    next: u64,
    kept: u64,
    flowing: bool,
}

fn is_part(letter: char) -> bool {
    letter.is_alphanumeric() || letter == '_'
}

impl Draft {
    pub fn new(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn chosen(&self) -> Range<usize> {
        self.caret.min(self.other)..self.caret.max(self.other)
    }

    pub fn choose(&mut self, from: usize, to: usize) {
        (self.other, self.caret) = (from, to);
        self.flowing = false;
    }

    pub fn go(&mut self, at: usize, extend: bool) {
        let from = if extend { self.other } else { at };
        self.choose(from, at);
    }

    pub fn version(&self) -> u64 {
        self.past.last().map_or(self.base, |edit| edit.id)
    }

    pub fn is_changed(&self) -> bool {
        self.version() != self.kept
    }

    pub fn keep(&mut self, version: u64) {
        self.kept = version;
    }

    pub fn write(&mut self, words: &str) -> Change {
        self.replace(self.chosen(), words)
    }

    pub fn replace(&mut self, place: Range<usize>, words: &str) -> Change {
        let before = (self.other, self.caret);
        let old = self.text[place.clone()].to_owned();
        self.text.replace_range(place.clone(), words);
        let change = Change {
            at: place.start,
            gone: old.len(),
            came: words.len(),
        };
        self.future.clear();
        if !self.flows_on(place.start, &old, words) {
            self.next += 1;
            self.past.push(Edit {
                id: self.next,
                at: place.start,
                old,
                new: words.to_owned(),
                before,
            });
            self.forget();
        }
        self.caret = place.start + words.len();
        self.other = self.caret;
        self.flowing = true;
        change
    }

    fn flows_on(&mut self, at: usize, old: &str, new: &str) -> bool {
        let kept = self.kept;
        let Some(last) = self.past.last_mut() else {
            return false;
        };
        if !self.flowing || last.id == kept {
            return false;
        }
        let mut letters = new.chars();
        if let (Some(letter), None) = (letters.next(), letters.next()) {
            let end = last.new.chars().next_back();
            let begins = end.is_none_or(char::is_whitespace) && !letter.is_whitespace();
            let follows = old.is_empty() && at == last.at + last.new.len();
            if follows && letter != '\n' && !begins {
                last.new.push(letter);
                return true;
            }
            return false;
        }
        let shrinks = new.is_empty() && last.new.is_empty() && !old.contains('\n');
        if shrinks && at + old.len() == last.at {
            last.old.insert_str(0, old);
            last.at = at;
            return true;
        }
        if shrinks && at == last.at {
            last.old.push_str(old);
            return true;
        }
        false
    }

    fn forget(&mut self) {
        let mut bytes: usize = self.past.iter().map(|it| it.old.len() + it.new.len()).sum();
        let mut count = 0;
        for edit in &self.past[..self.past.len() - 1] {
            if self.past.len() - count <= MOST_STEPS && bytes <= MOST_BYTES {
                break;
            }
            bytes -= edit.old.len() + edit.new.len();
            self.base = edit.id;
            count += 1;
        }
        self.past.drain(..count);
    }

    pub fn undo(&mut self) -> Option<Change> {
        let edit = self.past.pop()?;
        self.text
            .replace_range(edit.at..edit.at + edit.new.len(), &edit.old);
        let change = Change {
            at: edit.at,
            gone: edit.new.len(),
            came: edit.old.len(),
        };
        self.choose(edit.before.0, edit.before.1);
        self.future.push(edit);
        Some(change)
    }

    pub fn redo(&mut self) -> Option<Change> {
        let edit = self.future.pop()?;
        self.text
            .replace_range(edit.at..edit.at + edit.old.len(), &edit.new);
        let change = Change {
            at: edit.at,
            gone: edit.old.len(),
            came: edit.new.len(),
        };
        let end = edit.at + edit.new.len();
        self.choose(end, end);
        self.past.push(edit);
        Some(change)
    }

    pub fn after(&self, at: usize) -> usize {
        let rest = &self.text[at..];
        if rest.starts_with("\r\n") {
            return at + 2;
        }
        let mut end = rest.chars().next().map_or(0, char::len_utf8);
        for letter in rest[end..].chars() {
            if !joins(&rest[..end], letter) {
                break;
            }
            end += letter.len_utf8();
        }
        at + end
    }

    pub fn before(&self, at: usize) -> usize {
        if self.text[..at].ends_with("\r\n") {
            return at - 2;
        }
        let near = self.text.floor_char_boundary(at.saturating_sub(CLUSTER));
        let line = self.text[near..at].rfind('\n').map_or(near, |it| near + it);
        let mut start = line;
        while start < at {
            let next = self.after(start);
            if next >= at {
                return start;
            }
            start = next;
        }
        at
    }

    pub fn word_after(&self, at: usize) -> usize {
        let rest = &self.text[at..];
        let gap = rest.find(is_part).unwrap_or(rest.len());
        let word = rest[gap..].find(|letter| !is_part(letter));
        at + word.map_or(rest.len(), |word| gap + word)
    }

    pub fn word_before(&self, at: usize) -> usize {
        let rest = self.text[..at].trim_end_matches(|letter| !is_part(letter));
        rest.trim_end_matches(is_part).len()
    }

    pub fn word_at(&self, at: usize) -> Range<usize> {
        let rest = &self.text[at..];
        let from = self.text[..at].trim_end_matches(is_part).len();
        from..at + rest.find(|letter| !is_part(letter)).unwrap_or(rest.len())
    }

    pub fn line_start(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |end| end + 1)
    }

    pub fn line_break(&self) -> &'static str {
        match self.text.find('\n') {
            Some(at) if self.text[..at].ends_with('\r') => "\r\n",
            _ => "\n",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(draft: &mut Draft, words: &str) {
        for letter in words.chars() {
            draft.write(letter.encode_utf8(&mut [0; 4]));
        }
    }

    #[test]
    fn words_come_back_one_at_a_time() {
        let mut draft = Draft::new(String::new());
        typed(&mut draft, "one two");
        assert!(draft.is_changed());
        draft.undo();
        assert_eq!(draft.text(), "one ");
        draft.undo();
        assert_eq!((draft.text(), draft.is_changed()), ("", false));
        assert_eq!(draft.undo(), None);
        draft.redo();
        draft.redo();
        assert_eq!((draft.text(), draft.caret()), ("one two", 7));
        draft.undo();
        typed(&mut draft, "x");
        assert_eq!(draft.redo(), None);
        assert_eq!(draft.text(), "one x");
    }

    #[test]
    fn a_saved_text_knows_when_it_is_itself_again() {
        let mut draft = Draft::new("ab".into());
        draft.go(2, false);
        typed(&mut draft, "c");
        draft.keep(draft.version());
        typed(&mut draft, "d");
        assert!(draft.is_changed());
        draft.undo();
        assert_eq!((draft.text(), draft.is_changed()), ("abc", false));
        draft.undo();
        assert!(draft.is_changed());
        draft.redo();
        assert!(!draft.is_changed());
    }

    #[test]
    fn erasing_many_letters_is_one_step() {
        let mut draft = Draft::new("hello there".into());
        draft.go(11, false);
        for _ in 0..5 {
            let at = draft.caret();
            draft.replace(draft.before(at)..at, "");
        }
        assert_eq!(draft.text(), "hello ");
        draft.undo();
        assert_eq!((draft.text(), draft.caret()), ("hello there", 11));
    }

    #[test]
    fn steps_never_split_a_letter() {
        let text = "e\u{301}👩\u{200d}🚀\r\n日x";
        let draft = Draft::new(text.into());
        let mut places = vec![0];
        while *places.last().unwrap() < text.len() {
            places.push(draft.after(*places.last().unwrap()));
        }
        assert_eq!(places, [0, 3, 14, 16, 19, 20]);
        for pair in places.windows(2) {
            assert_eq!(draft.before(pair[1]), pair[0]);
        }
        assert_eq!((draft.before(0), draft.after(20)), (0, 20));
    }

    #[test]
    fn whole_words_are_passed() {
        let draft = Draft::new("one, two_3  é!".into());
        assert_eq!([0, 3, 10].map(|at| draft.word_after(at)), [3, 10, 14]);
        assert_eq!([15, 12, 5].map(|at| draft.word_before(at)), [12, 5, 0]);
        assert_eq!(draft.word_at(7), 5..10);
    }

    #[test]
    fn the_past_stays_small() {
        let mut draft = Draft::new(String::new());
        for _ in 0..MOST_STEPS + 50 {
            draft.write("two words");
        }
        assert_eq!(draft.past.len(), MOST_STEPS);
        while draft.undo().is_some() {}
        assert!(draft.is_changed());
    }
}
