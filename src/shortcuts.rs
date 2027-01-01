use std::io;

use smithay_client_toolkit::seat::keyboard::Keysym;

use crate::{
    config::{OWN_SHORTCUTS, SHORTCUTS_EACH, SHORTCUTS_FILE},
    lists,
};

const NONE: &str = "none";
const OWN: &str = "own";

const NAMED: [(Keysym, &str); 20] = [
    (Keysym::Escape, "Esc"),
    (Keysym::Tab, "Tab"),
    (Keysym::Return, "Enter"),
    (Keysym::space, "Space"),
    (Keysym::BackSpace, "Backspace"),
    (Keysym::Delete, "Delete"),
    (Keysym::Insert, "Insert"),
    (Keysym::Home, "Home"),
    (Keysym::End, "End"),
    (Keysym::Page_Up, "PageUp"),
    (Keysym::Page_Down, "PageDown"),
    (Keysym::Left, "Left"),
    (Keysym::Right, "Right"),
    (Keysym::Up, "Up"),
    (Keysym::Down, "Down"),
    (Keysym::Print, "Print"),
    (Keysym::Pause, "Pause"),
    (Keysym::Menu, "Menu"),
    (Keysym::plus, "Plus"),
    (Keysym::comma, "Comma"),
];

const FAMILIES: [(Key, &str); 4] = [
    (Key::Arrows, "Arrows"),
    (Key::Sides, "Left/Right"),
    (Key::Heights, "Up/Down"),
    (Key::Numbers, "Numbers"),
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub logo: bool,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    One(Keysym),
    Arrows,
    Sides,
    Heights,
    Numbers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub held: Held,
    pub key: Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Good,
    Borrowed,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Terminal,
    SpareTerminal,
    Browser,
    Screenshot,
    Film,
    Shortcuts,
    Lock,
    Hold,
    Close,
    Maximize,
    Fullscreen,
    Switch,
    Look,
    Push,
    Desk,
    CarryToDesk,
    StepDesk,
    CarryAcross,
    Screen,
    Throw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Programs,
    Windows,
    Places,
}

struct Known {
    action: Action,
    id: &'static str,
    label: &'static str,
    group: Group,
    usual: &'static str,
}

const fn known(
    action: Action,
    id: &'static str,
    label: &'static str,
    group: Group,
    usual: &'static str,
) -> Known {
    Known {
        action,
        id,
        label,
        group,
        usual,
    }
}

const COUNT: usize = 20;
const KNOWN: [Known; COUNT] = {
    use Action::*;
    use Group::*;
    [
        known(Terminal, "terminal", "Terminal", Programs, "Super+T"),
        known(
            SpareTerminal,
            "spare-terminal",
            "Spare terminal",
            Programs,
            "Super+Shift+T",
        ),
        known(Browser, "browser", "Browser", Programs, "Super+B"),
        known(
            Screenshot,
            "screenshot",
            "Take a screenshot",
            Programs,
            "Super+Ctrl+S",
        ),
        known(
            Film,
            "record",
            "Record the screen",
            Programs,
            "Super+Ctrl+R",
        ),
        known(
            Shortcuts,
            "shortcuts",
            "Show the shortcuts",
            Programs,
            "Super+/",
        ),
        known(Lock, "lock", "Lock the screen", Programs, "Super+Esc"),
        known(
            Hold,
            "hold",
            "Lock the keyboard and mouse",
            Programs,
            "Super+Alt+1",
        ),
        known(
            Close,
            "close",
            "Close the window",
            Windows,
            "Super+Q, Alt+F4",
        ),
        known(Maximize, "maximize", "Maximize", Windows, "Super+M"),
        known(Fullscreen, "fullscreen", "Fullscreen", Windows, "Super+F11"),
        known(
            Switch,
            "switch",
            "Switch windows",
            Windows,
            "Super+Tab, Alt+Tab",
        ),
        known(Look, "look", "Go to a window", Windows, "Super+Arrows"),
        known(
            Push,
            "push",
            "Snap the window",
            Windows,
            "Super+Shift+Arrows",
        ),
        known(
            Desk,
            "workspace",
            "Go to a workspace",
            Places,
            "Super+Numbers",
        ),
        known(
            CarryToDesk,
            "carry",
            "Take the window to a workspace",
            Places,
            "Super+Shift+Numbers",
        ),
        known(
            StepDesk,
            "next-workspace",
            "Next or previous workspace",
            Places,
            "Super+Ctrl+Up/Down",
        ),
        known(
            CarryAcross,
            "carry-next",
            "Next or previous, with the window",
            Places,
            "Super+Ctrl+Shift+Up/Down",
        ),
        known(
            Screen,
            "screen",
            "Go to another screen",
            Places,
            "Super+Alt+Left/Right",
        ),
        known(
            Throw,
            "carry-screen",
            "Take the window to another screen",
            Places,
            "Super+Alt+Shift+Left/Right",
        ),
    ]
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    App(String),
    Command(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Own {
    pub chord: Option<Chord>,
    pub start: Start,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Action(Action),
    Own(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcuts {
    chords: [Vec<Chord>; COUNT],
    own: Vec<Own>,
}

impl Held {
    pub fn within(self, other: Self) -> bool {
        (!self.logo || other.logo)
            && (!self.control || other.control)
            && (!self.alt || other.alt)
            && (!self.shift || other.shift)
    }

    pub fn without_shift(self) -> Self {
        Self {
            shift: false,
            ..self
        }
    }
}

fn is_arrow_across(sign: Keysym) -> bool {
    matches!(sign, Keysym::Left | Keysym::Right)
}

fn is_arrow_along(sign: Keysym) -> bool {
    matches!(sign, Keysym::Up | Keysym::Down)
}

fn arrow_beside(sign: Keysym) -> Option<Keysym> {
    Some(match sign {
        Keysym::h => Keysym::Left,
        Keysym::l => Keysym::Right,
        Keysym::k => Keysym::Up,
        Keysym::j => Keysym::Down,
        _ => return None,
    })
}

fn function(number: u32) -> Keysym {
    Keysym::new(Keysym::F1.raw() + number - 1)
}

fn is_function(sign: Keysym) -> bool {
    (Keysym::F1.raw()..=Keysym::F12.raw()).contains(&sign.raw())
}

impl Key {
    fn covers(self, sign: Keysym) -> bool {
        match self {
            Self::One(own) => own == sign,
            Self::Arrows => is_arrow_across(sign) || is_arrow_along(sign),
            Self::Sides => is_arrow_across(sign),
            Self::Heights => is_arrow_along(sign),
            Self::Numbers => (Keysym::_0.raw()..=Keysym::_9.raw()).contains(&sign.raw()),
        }
    }

    fn meets(self, other: Self) -> bool {
        match (self, other) {
            (Self::One(sign), any) | (any, Self::One(sign)) => any.covers(sign),
            (Self::Numbers, _) | (_, Self::Numbers) => self == other,
            (Self::Sides, Self::Heights) | (Self::Heights, Self::Sides) => false,
            _ => true,
        }
    }

    pub fn is_family(self) -> bool {
        !matches!(self, Self::One(_))
    }

    pub fn name(self) -> Option<String> {
        let Self::One(sign) = self else {
            let family = FAMILIES.iter().find(|(key, _)| *key == self);
            return family.map(|(_, name)| (*name).to_owned());
        };
        if let Some((_, name)) = NAMED.iter().find(|(named, _)| *named == sign) {
            return Some((*name).to_owned());
        }
        if is_function(sign) {
            return Some(format!("F{}", sign.raw() - Keysym::F1.raw() + 1));
        }
        let letter = sign.key_char()?;
        let plain = !letter.is_control() && !letter.is_whitespace();
        plain.then(|| letter.to_uppercase().collect())
    }

    fn named(name: &str) -> Option<Self> {
        let same = |other: &str| other.eq_ignore_ascii_case(name);
        if let Some((key, _)) = FAMILIES.iter().find(|(_, other)| same(other)) {
            return Some(*key);
        }
        if let Some((sign, _)) = NAMED.iter().find(|(_, other)| same(other)) {
            return Some(Self::One(*sign));
        }
        if let Some(number) = name.strip_prefix(['F', 'f'])
            && let Ok(number @ 1..=12) = number.parse()
        {
            return Some(Self::One(function(number)));
        }
        let mut letters = name.chars().flat_map(char::to_lowercase);
        let letter = letters.next()?;
        let alone = letters.next().is_none() && !letter.is_control() && !letter.is_whitespace();
        alone.then(|| Self::One(Keysym::from_char(letter)))
    }
}

impl Chord {
    pub fn parse(words: &str) -> Option<Self> {
        let mut parts = words.split('+').map(str::trim).rev();
        let key = Key::named(parts.next()?)?;
        let mut held = Held::default();
        for part in parts {
            let place = match part.to_ascii_lowercase().as_str() {
                "super" => &mut held.logo,
                "ctrl" => &mut held.control,
                "alt" => &mut held.alt,
                "shift" => &mut held.shift,
                _ => return None,
            };
            if std::mem::replace(place, true) {
                return None;
            }
        }
        Some(Self { held, key })
    }

    pub fn caps(&self) -> Vec<String> {
        let held = [
            (self.held.logo, "Super"),
            (self.held.control, "Ctrl"),
            (self.held.alt, "Alt"),
            (self.held.shift, "Shift"),
        ];
        let held = held.into_iter().filter(|(on, _)| *on);
        held.map(|(_, name)| name.to_owned())
            .chain(self.key.name())
            .collect()
    }

    pub fn words(&self) -> String {
        self.caps().join("+")
    }

    pub fn meets(&self, other: &Self) -> bool {
        self.held == other.held && self.key.meets(other.key)
    }

    fn backwards(self) -> Self {
        let held = Held {
            shift: true,
            ..self.held
        };
        Self { held, ..self }
    }
}

fn is_the_way_out(held: Held, sign: Keysym) -> bool {
    held.control && held.alt && (sign == Keysym::BackSpace || is_function(sign))
}

impl Action {
    fn known(self) -> &'static Known {
        &KNOWN[self as usize]
    }

    pub fn all() -> impl Iterator<Item = Self> {
        KNOWN.iter().map(|known| known.action)
    }

    pub fn label(self) -> &'static str {
        self.known().label
    }

    pub fn group(self) -> Group {
        self.known().group
    }

    fn usual(self) -> Vec<Chord> {
        chords(self.known().usual).unwrap_or_default()
    }

    fn family(self) -> Option<Key> {
        let usual = self.usual().first()?.key;
        usual.is_family().then_some(usual)
    }

    pub fn fit(self, chord: Chord) -> Option<Chord> {
        let Some(family) = self.family() else {
            return Some(chord);
        };
        let covered = match chord.key {
            Key::One(sign) => family.covers(sign),
            key => key == family,
        };
        covered.then_some(Chord {
            key: family,
            ..chord
        })
    }

    pub fn wants(self) -> &'static str {
        match self.family() {
            Some(Key::Numbers) => "Press a number",
            Some(Key::Arrows) => "Press an arrow",
            Some(Key::Sides) => "Press Left or Right",
            Some(Key::Heights) => "Press Up or Down",
            _ => "Press the keys",
        }
    }
}

impl Slot {
    pub fn judge(self, chord: Chord) -> Fit {
        let Held {
            logo,
            control,
            alt,
            shift,
        } = chord.held;
        let sign = match chord.key {
            Key::One(sign) => Some(sign),
            _ => None,
        };
        let holding = logo || control || alt;
        let switching = self == Self::Action(Action::Switch);
        if switching && (shift || !holding)
            || sign.is_some_and(|sign| is_the_way_out(chord.held, sign))
            || chord.key.name().is_none()
        {
            return Fit::Never;
        }
        let usual = matches!(self, Self::Action(action) if action.usual().contains(&chord));
        if logo || usual || sign == Some(Keysym::Print) {
            return Fit::Good;
        }
        let spare = sign.is_some_and(|sign| is_function(sign) || sign == Keysym::Pause);
        if holding || spare {
            Fit::Borrowed
        } else {
            Fit::Never
        }
    }
}

fn chords(words: &str) -> Option<Vec<Chord>> {
    if words.trim() == NONE {
        return Some(Vec::new());
    }
    words.split(',').map(Chord::parse).collect()
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            chords: KNOWN.each_ref().map(|known| known.action.usual()),
            own: Vec::new(),
        }
    }
}

pub fn load() -> (Shortcuts, usize) {
    let lines = lists::read(SHORTCUTS_FILE).unwrap_or_default();
    let (shortcuts, problems) = Shortcuts::parse(&lines);
    for problem in &problems {
        eprintln!("the shortcuts ignore {problem:?}");
    }
    (shortcuts, problems.len())
}

impl Shortcuts {
    pub fn save(&self) -> io::Result<()> {
        let file = lists::locate(SHORTCUTS_FILE);
        let file = file.ok_or_else(|| io::Error::other("no config directory"))?;
        let strange = |line: &str| Self::default().apply(line).is_none();
        lists::renew(&file, &self.lines(), strange)
    }

    fn parse(lines: &[String]) -> (Self, Vec<&str>) {
        let mut shortcuts = Self::default();
        let mut problems = Vec::new();
        for line in lines.iter().filter(|line| !line.starts_with('#')) {
            if shortcuts.apply(line).is_none() {
                problems.push(line.as_str());
            }
        }
        (shortcuts, problems)
    }

    fn apply(&mut self, line: &str) -> Option<()> {
        let (name, value) = line.split_once('=')?;
        let (name, value) = (name.trim(), value.trim());
        if name == OWN {
            let mut words = value.splitn(3, char::is_whitespace);
            let chord = chords(words.next()?)?;
            let kind = words.next()?;
            let what = Some(words.next()?.trim()).filter(|what| !what.is_empty())?;
            let own = Own {
                chord: chord.first().copied(),
                start: match kind {
                    "app" => Start::App(what.into()),
                    "command" => Start::Command(what.into()),
                    _ => return None,
                },
            };
            let fits = |chord| Slot::Own(0).judge(chord) != Fit::Never;
            let room = self.own.len() < OWN_SHORTCUTS && chord.len() < 2;
            (room && own.chord.is_none_or(fits)).then(|| self.own.push(own))
        } else {
            let known = KNOWN.iter().find(|known| known.id == name)?;
            let slot = Slot::Action(known.action);
            let chords: Option<Vec<Chord>> = chords(value)?
                .into_iter()
                .map(|chord| known.action.fit(chord))
                .collect();
            let chords = chords?;
            let fits = |chord: &Chord| slot.judge(*chord) != Fit::Never;
            let fine = chords.len() <= SHORTCUTS_EACH && chords.iter().all(fits);
            fine.then(|| self.chords[known.action as usize] = chords)
        }
    }

    fn lines(&self) -> Vec<String> {
        let changed = Action::all().filter(|action| self.is_changed(*action));
        let line = |action: Action| {
            let words: Vec<String> = self.of(action).iter().map(Chord::words).collect();
            let words = if words.is_empty() {
                NONE.to_owned()
            } else {
                words.join(", ")
            };
            format!("{} = {words}", action.known().id)
        };
        let own = self.own.iter().map(|own| {
            let chord = own.chord.map_or_else(|| NONE.to_owned(), |it| it.words());
            let (kind, what) = match &own.start {
                Start::App(id) => ("app", id),
                Start::Command(command) => ("command", command),
            };
            format!("{OWN} = {chord} {kind} {what}")
        });
        changed.map(line).chain(own).collect()
    }

    pub fn of(&self, action: Action) -> &[Chord] {
        &self.chords[action as usize]
    }

    pub fn own(&self) -> &[Own] {
        &self.own
    }

    pub fn chords(&self, slot: Slot) -> &[Chord] {
        match slot {
            Slot::Action(action) => self.of(action),
            Slot::Own(index) => self.own.get(index).map_or(&[], |own| own.chord.as_slice()),
        }
    }

    pub fn is_changed(&self, action: Action) -> bool {
        self.of(action) != action.usual()
    }

    fn slots(&self) -> impl Iterator<Item = Slot> {
        let own = (0..self.own.len()).map(Slot::Own);
        Action::all().map(Slot::Action).chain(own)
    }

    pub fn owner(&self, chord: Chord, except: Slot) -> Option<Slot> {
        let both = |slot: Slot, chord: Chord| {
            let turned = slot == Slot::Action(Action::Switch);
            [Some(chord), turned.then(|| chord.backwards())]
        };
        let wanted = both(except, chord);
        self.slots().filter(|slot| *slot != except).find(|slot| {
            let mut taken = self.chords(*slot).iter().flat_map(|own| both(*slot, *own));
            taken.any(|own| {
                own.is_some_and(|own| wanted.iter().flatten().any(|wanted| own.meets(wanted)))
            })
        })
    }

    pub fn set(&mut self, slot: Slot, place: usize, chord: Option<Chord>) {
        if let Some(chord) = chord {
            self.free(chord, slot);
        }
        match slot {
            Slot::Action(action) => {
                let chords = &mut self.chords[action as usize];
                if place < chords.len() {
                    chords.remove(place);
                }
                if let Some(chord) = chord {
                    chords.retain(|other| !other.meets(&chord));
                    chords.insert(place.min(chords.len()), chord);
                    chords.truncate(SHORTCUTS_EACH);
                }
            }
            Slot::Own(index) => {
                if let Some(own) = self.own.get_mut(index) {
                    own.chord = chord;
                }
            }
        }
    }

    fn free(&mut self, chord: Chord, except: Slot) {
        while let Some(slot) = self.owner(chord, except) {
            match slot {
                Slot::Own(index) => self.own[index].chord = None,
                Slot::Action(Action::Switch) => {
                    let meets = |own: &Chord| own.meets(&chord) || own.backwards().meets(&chord);
                    self.chords[Action::Switch as usize].retain(|own| !meets(own));
                }
                Slot::Action(action) => {
                    let before = self.of(action).len();
                    let chords = &mut self.chords[action as usize];
                    chords.retain(|own| !own.meets(&chord));
                    if chords.len() == before {
                        let turned = chord.backwards();
                        chords.retain(|own| !own.meets(&turned));
                    }
                }
            }
        }
    }

    pub fn restore(&mut self, action: Action) {
        self.chords[action as usize].clear();
        for (place, chord) in action.usual().into_iter().enumerate() {
            self.set(Slot::Action(action), place, Some(chord));
        }
    }

    pub fn restore_all(&mut self) {
        let own = std::mem::take(&mut self.own);
        *self = Self::default();
        for start in own {
            let slot = Slot::Own(self.own.len());
            let free = |chord: &Chord| self.owner(*chord, slot).is_none();
            let chord = start.chord.filter(free);
            self.own.push(Own { chord, ..start });
        }
    }

    pub fn add(&mut self, start: Start) -> Option<usize> {
        let room = self.own.len() < OWN_SHORTCUTS;
        room.then(|| {
            self.own.push(Own { chord: None, start });
            self.own.len() - 1
        })
    }

    pub fn drop_own(&mut self, index: usize) {
        if index < self.own.len() {
            self.own.remove(index);
        }
    }

    pub fn find(&self, held: Held, sign: Keysym) -> Option<(Slot, Keysym, bool)> {
        let hit = |sign: Keysym, families: bool| {
            self.slots().find_map(|slot| {
                let switch = slot == Slot::Action(Action::Switch);
                self.chords(slot).iter().find_map(|chord| {
                    if chord.key.is_family() != families || !chord.key.covers(sign) {
                        return None;
                    }
                    let back = switch && chord.backwards().held == held;
                    (back || chord.held == held).then_some((slot, sign, back))
                })
            })
        };
        hit(sign, false)
            .or_else(|| hit(sign, true))
            .or_else(|| hit(arrow_beside(sign)?, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(words: &str) -> Chord {
        Chord::parse(words).unwrap()
    }

    fn parse(text: &str) -> (Shortcuts, usize) {
        let lines: Vec<String> = text.lines().map(String::from).collect();
        let (shortcuts, problems) = Shortcuts::parse(&lines);
        (shortcuts, problems.len())
    }

    fn found(shortcuts: &Shortcuts, words: &str) -> Option<(Slot, Keysym, bool)> {
        let Chord { held, key } = chord(words);
        let Key::One(sign) = key else { panic!() };
        shortcuts.find(held, sign)
    }

    #[test]
    fn the_table_stands_in_order_and_starts_without_a_quarrel() {
        let shortcuts = Shortcuts::default();
        for (index, known) in KNOWN.iter().enumerate() {
            assert_eq!(known.action as usize, index);
            let slot = Slot::Action(known.action);
            assert!(!known.action.usual().is_empty(), "{}", known.id);
            for chord in known.action.usual() {
                assert_eq!(slot.judge(chord), Fit::Good, "{}", known.id);
                assert_eq!(shortcuts.owner(chord, slot), None, "{}", known.id);
                assert_eq!(known.action.fit(chord), Some(chord));
            }
        }
        assert!(shortcuts.lines().is_empty());
    }

    #[test]
    fn every_key_has_one_name() {
        let letters = ('!'..='~').filter(|letter| !letter.is_ascii_uppercase());
        let signs = letters
            .map(Keysym::from_char)
            .chain(NAMED.iter().map(|(sign, _)| *sign))
            .chain((1..=12).map(function))
            .chain([Keysym::from_char('é'), Keysym::from_char('ß')]);
        for sign in signs {
            for held in 0..16 {
                let held = Held {
                    logo: held & 1 != 0,
                    control: held & 2 != 0,
                    alt: held & 4 != 0,
                    shift: held & 8 != 0,
                };
                let key = Key::One(sign);
                let whole = Chord { held, key };
                if sign != Keysym::from_char('ß') {
                    assert_eq!(Chord::parse(&whole.words()), Some(whole), "{whole:?}");
                }
            }
        }
        for (key, name) in FAMILIES {
            assert_eq!(chord(&format!("Super+{name}")).key, key);
        }
        for wrong in [
            "",
            "+",
            "Super",
            "Super+",
            "Super+Super+T",
            "Hyper+T",
            "Super+TT",
        ] {
            assert_eq!(Chord::parse(wrong), None, "{wrong}");
        }
        assert_eq!(chord("super + shift + t"), chord("Super+Shift+T"));
    }

    #[test]
    fn what_is_saved_comes_back() {
        let mut shortcuts = Shortcuts::default();
        shortcuts.set(Slot::Action(Action::Close), 1, Some(chord("Super+W")));
        shortcuts.set(Slot::Action(Action::Film), 0, None);
        shortcuts.set(Slot::Action(Action::Desk), 0, Some(chord("Alt+Numbers")));
        let own = shortcuts.add(Start::App("org.example.App".into())).unwrap();
        shortcuts.set(Slot::Own(own), 0, Some(chord("Super+Plus")));
        shortcuts.add(Start::Command("a = 'b, c'  && d".into()));
        let lines = shortcuts.lines();
        assert_eq!(
            lines,
            [
                "record = none",
                "close = Super+Q, Super+W",
                "workspace = Alt+Numbers",
                "own = Super+Plus app org.example.App",
                "own = none command a = 'b, c'  && d",
            ]
        );
        assert_eq!(Shortcuts::parse(&lines), (shortcuts, Vec::new()));
    }

    #[test]
    fn mistakes_keep_the_usual_keys() {
        let mistakes = [
            "terminal",
            "terminal =",
            "terminal = T",
            "terminal = Shift+T",
            "terminal = Super+Nothing",
            "terminal = Super+A, Super+B, Super+C",
            "terminal = Ctrl+Alt+Backspace",
            "terminal = Ctrl+Alt+F3",
            "workspace = Super+T",
            "look = Super+Numbers",
            "switch = Super+Shift+Tab",
            "switch = F5",
            "fly = Super+F",
            "own = Super+D",
            "own = Super+D app",
            "own = Super+D song a",
            "own = D command a",
            "own = Super+D, command a",
            "\u{0}\u{1}",
        ];
        let (shortcuts, problems) = parse(&mistakes.join("\n"));
        assert_eq!(
            (shortcuts, problems),
            (Shortcuts::default(), mistakes.len())
        );
        let many = "own = none command a\n".repeat(OWN_SHORTCUTS + 3);
        let (shortcuts, problems) = parse(&many);
        assert_eq!((shortcuts.own.len(), problems), (OWN_SHORTCUTS, 3));
    }

    #[test]
    fn keys_reach_what_they_mean() {
        let mut shortcuts = Shortcuts::default();
        let action = |action, sign, back| Some((Slot::Action(action), sign, back));
        let hit = |shortcuts: &Shortcuts, words| found(shortcuts, words);
        let usual = hit(&shortcuts, "Super+T");
        assert_eq!(usual, action(Action::Terminal, Keysym::t, false));
        assert_eq!(
            hit(&shortcuts, "Alt+Shift+Tab"),
            action(Action::Switch, Keysym::Tab, true)
        );
        assert_eq!(
            hit(&shortcuts, "Super+Shift+0"),
            action(Action::CarryToDesk, Keysym::_0, false)
        );
        let right = action(Action::Look, Keysym::Right, false);
        assert_eq!(hit(&shortcuts, "Super+Right"), right);
        assert_eq!(hit(&shortcuts, "Super+L"), right);
        assert_eq!(hit(&shortcuts, "Super+Ctrl+Left"), None);
        assert_eq!(hit(&shortcuts, "T"), None);
        shortcuts.set(Slot::Action(Action::Lock), 1, Some(chord("Super+L")));
        let lock = action(Action::Lock, Keysym::l, false);
        assert_eq!(hit(&shortcuts, "Super+L"), lock);
        assert_eq!(hit(&shortcuts, "Super+Right"), right);
    }

    #[test]
    fn a_taken_chord_moves_and_leaves_no_double() {
        let mut shortcuts = Shortcuts::default();
        let (close, look) = (Slot::Action(Action::Close), Slot::Action(Action::Look));
        let wanted = chord("Super+Left");
        assert_eq!(shortcuts.owner(wanted, close), Some(look));
        shortcuts.set(close, 0, Some(wanted));
        assert!(shortcuts.of(Action::Look).is_empty());
        assert_eq!(shortcuts.of(Action::Close), [wanted, chord("Alt+F4")]);

        let wanted = chord("Super+Shift+Tab");
        let switch = Slot::Action(Action::Switch);
        assert_eq!(shortcuts.owner(wanted, close), Some(switch));
        shortcuts.set(close, 1, Some(wanted));
        assert_eq!(shortcuts.of(Action::Switch), [chord("Alt+Tab")]);
        let back = chord("Super+Tab");
        assert_eq!(shortcuts.owner(back, switch), Some(close));
        shortcuts.set(switch, 1, Some(back));
        assert_eq!(shortcuts.of(Action::Close), [chord("Super+Left")]);

        shortcuts.restore(Action::Look);
        assert_eq!(shortcuts.of(Action::Look), [chord("Super+Arrows")]);
        assert!(shortcuts.of(Action::Close).is_empty());
        let own = shortcuts.add(Start::Command("a".into())).unwrap();
        let other = shortcuts.add(Start::Command("b".into())).unwrap();
        shortcuts.set(Slot::Own(own), 0, Some(chord("Super+D")));
        shortcuts.set(Slot::Own(other), 0, Some(chord("Super+Q")));
        shortcuts.restore_all();
        assert_eq!(shortcuts.chords, Shortcuts::default().chords);
        assert_eq!(shortcuts.own[own].chord, Some(chord("Super+D")));
        assert_eq!(shortcuts.own[other].chord, None);
    }

    #[test]
    fn nothing_can_take_typing_or_the_way_out() {
        let own = Slot::Own(0);
        for (words, fit) in [
            ("T", Fit::Never),
            ("Shift+T", Fit::Never),
            ("Space", Fit::Never),
            ("Ctrl+Alt+Backspace", Fit::Never),
            ("Super+Ctrl+Alt+Shift+F2", Fit::Never),
            ("Ctrl+C", Fit::Borrowed),
            ("Alt+F4", Fit::Borrowed),
            ("F5", Fit::Borrowed),
            ("Print", Fit::Good),
            ("Shift+Print", Fit::Good),
            ("Super+C", Fit::Good),
        ] {
            assert_eq!(own.judge(chord(words)), fit, "{words}");
        }
        let close = Slot::Action(Action::Close);
        assert_eq!(close.judge(chord("Alt+F4")), Fit::Good);
        let volume = Key::One(Keysym::XF86_AudioMute);
        let held = Held::default();
        assert_eq!(own.judge(Chord { held, key: volume }), Fit::Never);
    }
}
