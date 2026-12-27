const MOST_PARAMS: usize = 32;
const MOST_WORDS: usize = 8 << 20;
const MOST_MARKS: usize = 2;

pub trait Act {
    fn print(&mut self, letter: char);
    fn print_plain(&mut self, letters: &[u8]) {
        for letter in letters {
            self.print(char::from(*letter));
        }
    }
    fn control(&mut self, byte: u8);
    fn escape(&mut self, marks: &[u8], last: u8);
    fn sequence(&mut self, params: &Params, marks: &[u8], last: u8);
    fn command(&mut self, words: &[u8], bell: bool);
    fn device(&mut self, params: &Params, marks: &[u8], last: u8, words: &[u8]);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Escape,
    Sequence,
    SequenceIgnored,
    Command,
    Device,
    DeviceWords,
    Ignored,
}

#[derive(Debug, Clone, Default)]
pub struct Params {
    values: [Option<u16>; MOST_PARAMS],
    joined: u32,
    count: usize,
}

#[derive(Default)]
pub struct Parser {
    state: State,
    params: Params,
    marks: [u8; MOST_MARKS],
    marked: usize,
    too_long: bool,
    words: Vec<u8>,
    ending: bool,
    letter: [u8; 4],
    held: usize,
    wanted: usize,
}

impl Params {
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, index: usize, otherwise: u16) -> u16 {
        let value = self.values.get(index).copied().flatten();
        value.unwrap_or(otherwise)
    }

    pub fn at_least_one(&self, index: usize) -> usize {
        usize::from(self.get(index, 1).max(1))
    }

    pub fn groups(&self) -> impl Iterator<Item = &[Option<u16>]> {
        let mut start = 0;
        std::iter::from_fn(move || {
            if start >= self.count {
                return None;
            }
            let joined = |index: usize| self.joined & (1 << index) != 0;
            let mut end = start + 1;
            while end < self.count && joined(end) {
                end += 1;
            }
            let group = &self.values[start..end];
            start = end;
            Some(group)
        })
    }

    fn digit(&mut self, digit: u8) {
        if self.count == 0 {
            self.count = 1;
        }
        let value = &mut self.values[self.count - 1];
        let grown = value.unwrap_or(0).saturating_mul(10);
        *value = Some(grown.saturating_add(u16::from(digit - b'0')));
    }

    fn next(&mut self, joined: bool) -> bool {
        self.count = self.count.max(1);
        if self.count == MOST_PARAMS {
            return false;
        }
        self.joined |= u32::from(joined) << self.count;
        self.count += 1;
        true
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

impl Parser {
    pub fn is_calm(&self) -> bool {
        self.state == State::Ground && self.wanted == 0
    }

    pub fn feed(&mut self, bytes: &[u8], act: &mut impl Act) {
        let mut rest = bytes;
        while let Some((&byte, after)) = rest.split_first() {
            if self.state == State::Ground && self.wanted == 0 {
                let plain = rest
                    .iter()
                    .position(|byte| !(0x20..0x7f).contains(byte))
                    .unwrap_or(rest.len());
                if plain > 0 {
                    act.print_plain(&rest[..plain]);
                    rest = &rest[plain..];
                    continue;
                }
            }
            if matches!(self.state, State::Command | State::DeviceWords) && !self.ending {
                let plain = rest
                    .iter()
                    .position(|byte| *byte < 0x20)
                    .unwrap_or(rest.len());
                if plain > 0 {
                    self.keep(&rest[..plain]);
                    rest = &rest[plain..];
                    continue;
                }
            }
            self.byte(byte, act);
            rest = after;
        }
    }

    fn keep(&mut self, words: &[u8]) {
        if self.words.len() + words.len() > MOST_WORDS {
            self.too_long = true;
        } else if !self.too_long {
            self.words.extend_from_slice(words);
        }
    }

    fn start(&mut self, state: State) {
        self.state = state;
        self.params.clear();
        self.marked = 0;
        self.too_long = false;
        self.ending = false;
        self.words.clear();
    }

    fn rest(&mut self) {
        self.state = State::Ground;
        self.ending = false;
        if self.words.capacity() > 4 << 10 {
            self.words = Vec::new();
        }
    }

    fn mark(&mut self, byte: u8) {
        if self.marked < MOST_MARKS {
            self.marks[self.marked] = byte;
            self.marked += 1;
        } else {
            self.too_long = true;
        }
    }

    fn finish_words(&mut self, bell: bool, act: &mut impl Act) {
        if !self.too_long {
            match self.state {
                State::Command => act.command(&self.words, bell),
                State::DeviceWords => {
                    let last = self.letter[0];
                    let marks = &self.marks[..self.marked];
                    act.device(&self.params, marks, last, &self.words);
                }
                _ => {}
            }
        }
        self.rest();
    }

    fn byte(&mut self, byte: u8, act: &mut impl Act) {
        if self.ending {
            self.finish_words(false, act);
            if byte != b'\\' {
                self.start(State::Escape);
                self.byte(byte, act);
            }
            return;
        }
        let stringing = matches!(
            self.state,
            State::Command | State::DeviceWords | State::Ignored
        );
        match byte {
            0x18 | 0x1a => {
                self.wanted = 0;
                self.rest();
                return;
            }
            0x1b if stringing => {
                self.ending = true;
                return;
            }
            0x1b => {
                self.broken(act);
                self.start(State::Escape);
                return;
            }
            0x07 if self.state == State::Command => {
                self.finish_words(true, act);
                return;
            }
            0x00..0x20 if stringing => return,
            0x00..0x20 if self.state != State::Device => {
                self.broken(act);
                act.control(byte);
                return;
            }
            _ => {}
        }
        match self.state {
            State::Ground => self.ground(byte, act),
            State::Escape => self.escaped(byte, act),
            State::Sequence | State::Device => self.numbered(byte, act),
            State::SequenceIgnored => {
                if (0x40..0x7f).contains(&byte) {
                    self.rest();
                }
            }
            State::Command | State::DeviceWords => self.keep(&[byte]),
            State::Ignored => {}
        }
    }

    fn broken(&mut self, act: &mut impl Act) {
        if self.wanted > 0 {
            self.wanted = 0;
            act.print(char::REPLACEMENT_CHARACTER);
        }
    }

    fn ground(&mut self, byte: u8, act: &mut impl Act) {
        if self.wanted > 0 {
            let first = self.letter[0];
            let fits = match (self.held, first) {
                (1, 0xe0) => (0xa0..=0xbf).contains(&byte),
                (1, 0xed) => (0x80..=0x9f).contains(&byte),
                (1, 0xf0) => (0x90..=0xbf).contains(&byte),
                (1, 0xf4) => (0x80..=0x8f).contains(&byte),
                _ => (0x80..=0xbf).contains(&byte),
            };
            if fits {
                self.letter[self.held] = byte;
                self.held += 1;
                if self.held == self.wanted {
                    self.wanted = 0;
                    let letter = std::str::from_utf8(&self.letter[..self.held]);
                    let letter = letter.ok().and_then(|words| words.chars().next());
                    match letter {
                        Some('\u{80}'..='\u{9f}') => {}
                        Some(letter) => act.print(letter),
                        None => act.print(char::REPLACEMENT_CHARACTER),
                    }
                }
                return;
            }
            self.broken(act);
        }
        self.wanted = match byte {
            0x7f => return,
            0x20..0x7f => return act.print(char::from(byte)),
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return act.print(char::REPLACEMENT_CHARACTER),
        };
        self.letter[0] = byte;
        self.held = 1;
    }

    fn escaped(&mut self, byte: u8, act: &mut impl Act) {
        match byte {
            0x20..0x30 => self.mark(byte),
            b'[' if self.marked == 0 => self.start(State::Sequence),
            b']' if self.marked == 0 => self.start(State::Command),
            b'P' if self.marked == 0 => self.start(State::Device),
            b'X' | b'^' | b'_' if self.marked == 0 => self.start(State::Ignored),
            0x30..0x7f => {
                let known = !self.too_long;
                self.rest();
                if known {
                    act.escape(&self.marks[..self.marked], byte);
                }
            }
            _ => self.rest(),
        }
    }

    fn numbered(&mut self, byte: u8, act: &mut impl Act) {
        let device = self.state == State::Device;
        let late = self.marks[..self.marked]
            .iter()
            .any(|mark| (0x20..0x30).contains(mark));
        let fits = match byte {
            b'0'..=b'9' if !late => {
                self.params.digit(byte);
                true
            }
            b';' | b':' if !late => self.params.next(byte == b':'),
            0x3c..0x40 if self.params.is_empty() && self.marked == 0 => {
                self.mark(byte);
                true
            }
            0x20..0x30 => {
                self.mark(byte);
                !self.too_long
            }
            0x40..0x7f if device => {
                self.letter[0] = byte;
                self.state = State::DeviceWords;
                true
            }
            0x40..0x7f => {
                self.rest();
                act.sequence(&self.params, &self.marks[..self.marked], byte);
                true
            }
            0x00..0x20 | 0x7f => true,
            _ => false,
        };
        if !fits {
            self.state = if device {
                State::Ignored
            } else if (0x40..0x7f).contains(&byte) {
                State::Ground
            } else {
                State::SequenceIgnored
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Diary(Vec<String>);

    impl Act for Diary {
        fn print(&mut self, letter: char) {
            self.0.push(format!("print {letter}"));
        }

        fn control(&mut self, byte: u8) {
            self.0.push(format!("control {byte:x}"));
        }

        fn escape(&mut self, marks: &[u8], last: u8) {
            let marks = String::from_utf8_lossy(marks);
            self.0.push(format!("escape {marks}{}", char::from(last)));
        }

        fn sequence(&mut self, params: &Params, marks: &[u8], last: u8) {
            let groups: Vec<Vec<i32>> = params
                .groups()
                .map(|group| group.iter().map(|one| one.map_or(-1, i32::from)).collect())
                .collect();
            let marks = String::from_utf8_lossy(marks);
            self.0
                .push(format!("sequence {marks}{} {groups:?}", char::from(last)));
        }

        fn command(&mut self, words: &[u8], bell: bool) {
            let words = String::from_utf8_lossy(words);
            self.0.push(format!("command {words} {bell}"));
        }

        fn device(&mut self, params: &Params, marks: &[u8], last: u8, words: &[u8]) {
            let (marks, words) = (
                String::from_utf8_lossy(marks),
                String::from_utf8_lossy(words),
            );
            let first = params.get(0, 0);
            self.0.push(format!(
                "device {marks}{} {first} {words}",
                char::from(last)
            ));
        }
    }

    fn read(bytes: &[u8]) -> Vec<String> {
        let mut whole = Diary::default();
        Parser::default().feed(bytes, &mut whole);
        let mut pieces = Diary::default();
        let mut parser = Parser::default();
        for byte in bytes {
            parser.feed(&[*byte], &mut pieces);
        }
        assert_eq!(whole.0, pieces.0, "pieces read differently");
        whole.0
    }

    #[test]
    fn letters_and_controls() {
        assert_eq!(read(b"a\r\n"), ["print a", "control d", "control a"]);
        assert_eq!(
            read("é日🎉".as_bytes()),
            ["print é", "print 日", "print 🎉"]
        );
        assert_eq!(read(b"\x7f"), [""; 0]);
    }

    #[test]
    fn broken_letters_never_swallow_what_follows() {
        assert_eq!(read(b"\xe6\x97a"), ["print \u{fffd}", "print a"]);
        assert_eq!(read(b"\xff\x80"), ["print \u{fffd}", "print \u{fffd}"]);
        assert_eq!(read(b"\xe6\n"), ["print \u{fffd}", "control a"]);
        assert_eq!(read(b"\xc3\x1b[m"), ["print \u{fffd}", "sequence m []"]);
        assert_eq!(read(b"\xed\xa0\x80").len(), 3);
        assert_eq!(read(b"\xc2\x9b1m"), ["print 1", "print m"]);
    }

    #[test]
    fn sequences() {
        assert_eq!(read(b"\x1b[1;;31m"), ["sequence m [[1], [-1], [31]]"]);
        assert_eq!(read(b"\x1b[;5H"), ["sequence H [[-1], [5]]"]);
        assert_eq!(read(b"\x1b[?25h"), ["sequence ?h [[25]]"]);
        assert_eq!(read(b"\x1b[>c"), ["sequence >c []"]);
        assert_eq!(read(b"\x1b[?2026$p"), ["sequence ?$p [[2026]]"]);
        assert_eq!(read(b"\x1b[2 q"), ["sequence  q [[2]]"]);
        assert_eq!(
            read(b"\x1b[4:3;38:2::1:2:3m"),
            ["sequence m [[4, 3], [38, 2, -1, 1, 2, 3]]"]
        );
        assert_eq!(read(b"\x1b[99999999C"), ["sequence C [[65535]]"]);
    }

    #[test]
    fn controls_work_in_the_middle_of_a_sequence() {
        assert_eq!(read(b"\x1b[1\n2A"), ["control a", "sequence A [[12]]"]);
        assert_eq!(read(b"\x1b[1\x18A"), ["print A"]);
        assert_eq!(read(b"\x1b[1\x1b[2A"), ["sequence A [[2]]"]);
    }

    #[test]
    fn what_makes_no_sense_is_dropped_whole() {
        assert_eq!(read(b"\x1b[1?2hx"), ["print x"]);
        assert_eq!(read(b"\x1b[ ! \"mx"), ["print x"]);
        let many = format!("\x1b[{}mx", "1;".repeat(80));
        assert_eq!(read(many.as_bytes()), ["print x"]);
        assert_eq!(read(b"\x1b_secret\x1b\\x"), ["print x"]);
        assert_eq!(read(b"\x1bXhidden\x07more\x1b\\x"), ["print x"]);
    }

    #[test]
    fn commands_end_with_a_bell_or_an_escape() {
        assert_eq!(read(b"\x1b]0;hi\x07x"), ["command 0;hi true", "print x"]);
        assert_eq!(
            read(b"\x1b]2;h\xc3\xa9\x1b\\x"),
            ["command 2;hé false", "print x"]
        );
        assert_eq!(
            read(b"\x1b]2;a\x1b[1m"),
            ["command 2;a false", "sequence m [[1]]"]
        );
    }

    #[test]
    fn escapes_and_devices() {
        assert_eq!(
            read(b"\x1b(0\x1b7\x1b#8"),
            ["escape (0", "escape 7", "escape #8"]
        );
        assert_eq!(read(b"\x1bP$qm\x1b\\"), ["device $q 0 m"]);
        assert_eq!(read(b"\x1bP+q544e\x1b\\"), ["device +q 0 544e"]);
        assert_eq!(read(b"\x1bP1;2x\x1b\\x"), ["device x 1 ", "print x"]);
    }

    #[test]
    fn a_command_without_an_end_takes_no_memory_for_ever() {
        let mut parser = Parser::default();
        let mut diary = Diary::default();
        parser.feed(b"\x1b]52;c;", &mut diary);
        for _ in 0..3000 {
            parser.feed(&[b'a'; 4096], &mut diary);
        }
        assert!(parser.words.len() <= MOST_WORDS);
        parser.feed(b"\x07x", &mut diary);
        assert_eq!(diary.0, ["print x"]);
        assert_eq!(parser.words.capacity(), 0);
    }
}
