use std::path::{Path, PathBuf};

use cosmic_text::Weight;
use tiny_skia::Transform;

use super::{BAR, Index, Spot, change::Act};
use crate::{
    clock,
    config::{INK_CHOSEN, INK_HEAT, INK_LINE, INK_REST, SYMBOL_SIDE},
    facts::Facts,
    folder::{Shape, size_words},
    image::Picture,
    kinds::{FOLDER, Family, Kind, ending},
    leaf::{Face, Item, Leaf, label},
    rooms::name_of,
    sheet::{Frame, Sheet},
    spring::{Ramp, Spring},
    symbols::{Scale, Symbols},
    text::{Align, Style, Text},
    theme::{shade, theme},
    widgets::{INSET, Icon, fit, float, icon_sized, lift, outline, style},
};

const WIDTH: f32 = 264.0;
pub(super) const ROOM: f32 = WIDTH + INSET;
const PAD: f32 = 12.0;
const HEADER: f32 = 42.0;
const PREVIEW: (f32, f32) = (72.0, 160.0);
const AROUND: f32 = 6.0;
const NAME: (f32, f32, f32) = (14.0, 19.0, 12.0);
const ROW: f32 = 30.0;
const FEW: f32 = 4.0;
const FEET: f32 = 54.0;
const TOOL: f32 = 26.0;
const BUTTON: f32 = 30.0;
const SECONDS: (f32, f32) = (0.07, 0.16);
const PAUSE: f32 = 0.08;
const PATIENCE: f32 = 0.2;
const HASTE: f32 = 2.0;
const FACES: usize = 3;
const CARD: f32 = 90.0;
const CARD_ROUND: f32 = 8.0;
const CARD_EDGE: f32 = 8.0;
const PILE: [(f32, f32); FACES] = [(0.0, 0.0), (-28.0, -0.17), (28.0, 0.17)];
const WHOLE: usize = 72;
const DEEDS: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Subject {
    Here(PathBuf),
    One(PathBuf),
    Many(PathBuf),
}

#[derive(Clone, Copy)]
enum Art<'a> {
    Symbol(Family, &'a str),
    Picture(&'a Picture),
}

enum Kept {
    Symbol(Family, String),
    Picture(Picture),
}

struct Shot {
    art: Kept,
    place: usize,
    small: bool,
    shown: Spring,
    under: bool,
}

#[derive(Clone, Copy)]
struct Turn {
    first: bool,
    still: bool,
    patient: bool,
}

struct Words {
    now: String,
    sure: bool,
    shown: Ramp,
}

struct Line {
    name: &'static str,
    value: Words,
    y: Spring,
    shown: Spring,
}

struct Deed {
    act: Option<Act>,
    words: Words,
}

type Row = (&'static str, Option<String>);

pub(super) struct Details {
    open: Spring,
    subject: Option<Subject>,
    since: f32,
    unsure: f32,
    waits: bool,
    title: Words,
    name: Vec<String>,
    lines: Vec<Line>,
    top: Spring,
    tall: Spring,
    shots: Vec<Shot>,
    asked: Option<(PathBuf, i64)>,
    facts: Option<Facts>,
    look: Option<Picture>,
    deeds: [Deed; DEEDS],
    pub lent: bool,
}

pub(super) struct Places {
    panel: Frame,
    pub grow: Frame,
    pub shut: Frame,
    pub preview: Frame,
    pub deeds: [Frame; DEEDS],
    rows: usize,
}

impl Kept {
    fn is(&self, art: Art) -> bool {
        match (self, art) {
            (Self::Symbol(family, name), Art::Symbol(other, called)) => {
                *family == other && ending(name) == ending(called)
            }
            (Self::Picture(picture), Art::Picture(other)) => picture.id == other.id,
            _ => false,
        }
    }
}

impl<'a> Art<'a> {
    fn of(item: &'a Item, name: &'a str) -> Self {
        match &item.face {
            Face::Thumb(thumb) => Self::Picture(&thumb.big),
            _ => Self::Symbol(item.family, name),
        }
    }

    fn keep(self) -> Kept {
        match self {
            Self::Symbol(family, name) => Kept::Symbol(family, name.into()),
            Self::Picture(picture) => Kept::Picture(picture.clone()),
        }
    }
}

impl Places {
    pub fn new((width, height): (f32, f32)) -> Self {
        let left = width - ROOM;
        let panel = [left, BAR, WIDTH, (height - BAR - INSET).max(1.0)];
        let (inside, bottom) = (WIDTH - PAD * 2.0, height - INSET);
        let spare = panel[3] - HEADER - NAME.0 - NAME.1 * 2.0 - NAME.2 - FEET - PAD;
        let preview = (spare - ROW * FEW).clamp(PREVIEW.0, PREVIEW.1);
        let tool = |right: f32| [right - TOOL, BAR + (HEADER - TOOL) / 2.0, TOOL, TOOL];
        let half = (inside - INSET) / 2.0;
        let deed = |x: f32| [x, bottom - (FEET + BUTTON) / 2.0, half, BUTTON];
        Self {
            panel,
            shut: tool(left + WIDTH - PAD + 5.0),
            grow: tool(left + WIDTH - PAD + 3.0 - TOOL),
            preview: [left + PAD, BAR + HEADER, inside, preview.round()],
            deeds: [deed(left + PAD), deed(left + PAD + half + INSET)],
            rows: ((spare - preview) / ROW).max(0.0) as usize,
        }
    }
}

impl Words {
    fn new() -> Self {
        let mut shown = Ramp::new(SECONDS.1);
        shown.head_to(0.0, SECONDS.0);
        Self {
            now: String::new(),
            sure: false,
            shown,
        }
    }

    fn turn_to(&mut self, words: Option<&str>, turn: Turn) -> bool {
        let same = words == Some(self.now.as_str());
        let free = self.sure || turn.still && self.shown.value <= 0.0;
        let new = words.filter(|words| free && !same && !words.is_empty());
        if let Some(new) = new {
            self.now = new.to_owned();
        }
        self.sure |= same || new.is_some();
        let right = self.sure || words.is_none() && turn.patient;
        if right && !self.now.is_empty() {
            self.shown.head_to(1.0, SECONDS.1);
        } else {
            self.shown.head_to(0.0, SECONDS.0);
        }
        if turn.first && self.sure {
            self.shown.value = 1.0;
        }
        new.is_some()
    }
}

impl Details {
    pub fn new() -> Self {
        Self {
            open: Spring::default(),
            subject: None,
            since: PAUSE,
            unsure: 0.0,
            waits: false,
            title: Words::new(),
            name: Vec::new(),
            lines: Vec::new(),
            top: Spring::default(),
            tall: Spring::default(),
            shots: Vec::new(),
            asked: None,
            facts: None,
            look: None,
            deeds: [(); DEEDS].map(|()| Deed {
                act: None,
                words: Words::new(),
            }),
            lent: false,
        }
    }

    pub fn deed(&self, deed: usize) -> Option<Act> {
        self.deeds[deed].act
    }

    #[cfg(test)]
    pub fn read(&self) -> (&str, Vec<(&str, &str, f32)>) {
        let shown = self.lines.iter().filter(|line| line.shown.target() == 1.0);
        let line = |line: &'_ Line| (line.name, line.value.shown.value);
        let read = shown.map(|each| (line(each).0, each.value.now.as_str(), line(each).1));
        (&self.title.now, read.collect())
    }

    fn words(&mut self) -> impl Iterator<Item = &mut Words> {
        let values = self.lines.iter_mut().map(|line| &mut line.value);
        let deeds = self.deeds.iter_mut().map(|deed| &mut deed.words);
        values.chain(deeds).chain([&mut self.title])
    }

    pub fn shown(&self) -> f32 {
        self.open.value.clamp(0.0, 1.0)
    }

    pub fn across(&self) -> f32 {
        ROOM * self.open.value
    }

    pub fn start(&mut self, on: bool) {
        self.open.jump(f32::from(on));
    }

    pub fn step(&mut self, elapsed: f32) {
        self.since += elapsed;
        self.unsure += elapsed;
        if self.facts.is_some() {
            self.unsure = 0.0;
        }
        for words in self.words() {
            words.shown.step(elapsed);
        }
        self.open.step(elapsed);
        self.top.step_pixels(elapsed);
        self.tall.step_pixels(elapsed);
        for line in &mut self.lines {
            line.y.step_pixels(elapsed);
            line.shown.step(elapsed);
        }
        self.lines.retain(|line| !line.shown.rests_at(false));
        for shot in &mut self.shots {
            let leaving = shot.shown.target() == 0.0;
            shot.shown
                .step(if leaving { elapsed * HASTE } else { elapsed });
        }
        let coming = |shot: &Shot| shot.shown.target() == 1.0 && !shot.shown.settled();
        let covered = !self.shots.iter().any(coming);
        let gone = |shot: &Shot| shot.shown.rests_at(false) || shot.under && covered;
        self.shots.retain(|shot| !gone(shot));
    }

    pub fn settled(&self) -> bool {
        let line =
            |line: &Line| line.y.settled() && line.shown.settled() && line.value.shown.settled();
        [&self.open, &self.top, &self.tall]
            .into_iter()
            .all(Spring::settled)
            && self.since >= PAUSE
            && !self.waits
            && self.title.shown.settled()
            && self.lines.iter().all(line)
            && self.deeds.iter().all(|deed| deed.words.shown.settled())
            && self
                .shots
                .iter()
                .all(|shot| shot.shown.settled() && !shot.under)
    }

    pub fn learn(&mut self, path: &Path, facts: Facts) {
        if self.asked.as_ref().is_some_and(|(asked, _)| asked == path) {
            self.facts = Some(facts);
        }
    }

    pub fn see(&mut self, path: PathBuf, picture: Picture) {
        if self.subject == Some(Subject::One(path)) {
            self.look = Some(picture);
        }
    }

    fn turn_to(&mut self, subject: &Subject) -> Turn {
        let first = self.subject.is_none();
        if self.subject.as_ref() != Some(subject) {
            self.subject = Some(subject.clone());
            (self.asked, self.facts, self.look) = (None, None, None);
            self.since = if first { PAUSE } else { 0.0 };
            for words in self.words() {
                words.sure = false;
            }
        }
        Turn {
            first,
            still: self.since >= PAUSE,
            patient: self.unsure < PATIENCE,
        }
    }

    fn call(&mut self, text: &mut Text, title: &str, turn: Turn) {
        if self.title.turn_to(Some(title), turn) {
            let room = WIDTH - PAD * 2.0 - 4.0;
            self.name = label(text, title, name_style(), room);
        }
        let top = NAME.1 * self.name.len().max(1) as f32;
        self.top.set_target(top);
        if turn.first {
            self.top.jump(top);
        }
    }

    fn write(&mut self, rows: &[Row], turn: Turn) {
        let unknown = rows.iter().any(|(_, value)| value.is_none());
        self.waits = unknown && turn.patient;
        for line in &mut self.lines {
            if !rows.iter().any(|(name, _)| *name == line.name) {
                line.value.turn_to(Some(""), turn);
                if turn.still {
                    line.shown.set_target(0.0);
                }
            }
        }
        for (place, (name, value)) in rows.iter().enumerate() {
            let y = ROW * place as f32;
            let known = self.lines.iter().position(|line| line.name == *name);
            let known = match known {
                Some(known) => known,
                None if turn.still => {
                    self.lines.push(Line::new(name, y, turn.first));
                    self.lines.len() - 1
                }
                None => continue,
            };
            let line = &mut self.lines[known];
            line.value.turn_to(value.as_deref(), turn);
            if turn.still {
                line.y.set_target(y);
                line.shown.set_target(1.0);
            }
        }
        let tall = ROW * rows.len() as f32;
        if turn.still {
            self.tall.set_target(tall);
        }
        if turn.first {
            self.tall.jump(tall);
        }
    }

    fn offer(&mut self, able: &[(Act, &'static str)], turn: Turn) {
        for (index, deed) in self.deeds.iter_mut().enumerate() {
            let able = able.get(index);
            let words = able.map_or("", |(_, words)| words);
            deed.words.turn_to(Some(words), turn);
            if turn.still && able.is_none() || deed.words.sure {
                deed.act = able.map(|(act, _)| *act);
            }
        }
    }

    fn picture(&mut self, arts: &[(Art, bool)], same: bool, first: bool) {
        let mut left: Vec<bool> = self.shots.iter().map(|_| true).collect();
        for (place, (art, small)) in arts.iter().enumerate() {
            let known = self.shots.iter().position(|shot| {
                shot.place == place && shot.small == *small && !shot.under && shot.art.is(*art)
            });
            if let Some(known) = known {
                left[known] = false;
                self.shots[known].shown.set_target(1.0);
                continue;
            }
            let mut shot = Shot {
                art: art.keep(),
                place,
                small: *small,
                shown: Spring::default(),
                under: false,
            };
            shot.shown.jump(f32::from(first));
            shot.shown.set_target(1.0);
            self.shots.push(shot);
            left.push(false);
        }
        for (shot, _) in self.shots.iter_mut().zip(left).filter(|(_, left)| *left) {
            let current = shot.shown.target() == 1.0;
            shot.under = same && current && matches!(shot.art, Kept::Picture(_));
            if !shot.under {
                shot.shown.set_target(0.0);
            }
        }
    }
}

impl Line {
    fn new(name: &'static str, y: f32, first: bool) -> Self {
        let mut line = Self {
            name,
            value: Words::new(),
            y: Spring::default(),
            shown: Spring::default(),
        };
        line.y.jump(y);
        line.shown.jump(f32::from(first));
        line
    }
}

fn name_style() -> Style {
    style(14.5, Weight::SEMIBOLD, theme().text, Align::Start)
}

fn told(
    name: &'static str,
    facts: Option<&Facts>,
    read: impl Fn(&Facts) -> Option<String>,
) -> Option<Row> {
    match facts {
        Some(facts) => Some((name, Some(read(facts)?))),
        None => Some((name, None)),
    }
}

fn dates(facts: Option<&Facts>) -> [Option<Row>; 2] {
    [
        told("Created", facts, |facts| clock::when(facts.made?)),
        told("Access", facts, |facts| Some(facts.access.into())),
    ]
}

fn sides(facts: &Facts, seen: Option<&Picture>) -> Option<String> {
    let (mut width, mut height) = facts.sides?;
    if let Some(Picture { image, .. }) = seen
        && (image.width > image.height) != (width > height)
        && image.width != image.height
    {
        (width, height) = (height, width);
    }
    Some(format!("{width} × {height}"))
}

fn about_item(item: &Item, facts: Option<&Facts>, look: Option<&Picture>) -> Vec<Row> {
    let entry = &item.entry;
    let thumb = match &item.face {
        Face::Thumb(thumb) => Some(&thumb.big),
        _ => None,
    };
    let measured = match entry.shape {
        Shape::Folder => told("Items", facts, |facts| Some(facts.inside?.to_string())),
        Shape::File => Some(("Size", Some(size_words(entry.size)))),
        Shape::Odd => None,
    };
    let sides = |facts: &Facts| sides(facts, look.or(thumb));
    let pictured = item.family == Family::Picture;
    let changed = (entry.changed > 0).then(|| clock::when(entry.changed));
    let [made, access] = dates(facts);
    let link = facts.and_then(|facts| Some(facts.link.as_ref()?.display().to_string()));
    let rows = [
        Some(("Kind", Some(entry.kind.words.into()))),
        measured,
        pictured.then(|| told("Dimensions", facts, sides)).flatten(),
        changed.map(|changed| ("Changed", changed)),
        made,
        access,
        link.map(|link| ("Points to", Some(link))),
    ];
    rows.into_iter().flatten().collect()
}

fn about_folder(count: usize, free: Option<u64>, facts: Option<&Facts>) -> Vec<Row> {
    let [made, access] = dates(facts);
    let rows = [
        Some(("Kind", Some(FOLDER.words.into()))),
        Some(("Items", Some(count.to_string()))),
        told("Changed", facts, |facts| clock::when(facts.changed?)),
        made,
        access,
        free.map(|free| ("Free space", Some(size_words(free)))),
    ];
    rows.into_iter().flatten().collect()
}

fn about_many(leaf: &Leaf) -> Vec<Row> {
    let sum = leaf.sum();
    let count = |name, count: usize| (count > 0).then(|| (name, Some(count.to_string())));
    let rows = [
        count("Files", sum.count - sum.folders),
        count("Folders", sum.folders),
        sum.bytes.map(|bytes| ("Size", Some(size_words(bytes)))),
    ];
    rows.into_iter().flatten().collect()
}

fn subject(leaf: &Leaf) -> Subject {
    match leaf.chosen {
        Some(_) if leaf.sum().count > 1 => Subject::Many(leaf.folder.clone()),
        Some(item) => Subject::One(leaf.folder.join(&leaf.items[item].entry.name)),
        None => Subject::Here(leaf.folder.clone()),
    }
}

impl Index {
    fn able(&self) -> Vec<(Act, &'static str)> {
        if self.pick.is_some() {
            return Vec::new();
        }
        let useful = |act: &Act| !matches!(act, Act::Undo | Act::Details | Act::Empty);
        let acts = self.acts().into_iter().map(|row| (row.id, row.name));
        acts.filter(|(act, _)| useful(act)).take(DEEDS).collect()
    }

    pub(super) fn arrange_details(&mut self, text: &mut Text) {
        let on = self.detailed();
        self.details.open.set_target(f32::from(on));
        if self.details.open.rests_at(false) {
            if self.details.subject.is_some() {
                let mut details = Details::new();
                details.lent = self.details.lent;
                self.details = details;
            }
            return;
        }
        let able = self.able();
        let most = Places::new(self.size).rows;
        let Self {
            leaf: Some(leaf),
            details,
            symbols,
            scout,
            rooms,
            query,
            look,
            ..
        } = self
        else {
            return;
        };
        let subject = subject(leaf);
        let same = details.subject.as_ref() == Some(&subject);
        let turn = details.turn_to(&subject);
        let item = match subject {
            Subject::One(_) => leaf.chosen.map(|item| &leaf.items[item]),
            _ => None,
        };
        let picked = match subject {
            Subject::Many(_) => leaf.first_picked(FACES),
            _ => Vec::new(),
        };
        let room = rooms.iter().find(|room| room.path == leaf.folder);
        let family = Family::Folder(room.map(|room| room.icon));
        let named: Vec<(&Item, String)> = item
            .into_iter()
            .chain(picked.into_iter().map(|item| &leaf.items[item]))
            .map(|item| (item, item.entry.words().into_owned()))
            .collect();
        let look_now = details.look.take();
        let mut arts: Vec<(Art, bool)> = named
            .iter()
            .map(|(item, name)| (Art::of(item, name), named.len() > 1))
            .collect();
        match (arts.as_mut_slice(), &look_now) {
            ([], _) => arts.push((Art::Symbol(family, ""), false)),
            ([(art, _)], Some(look)) => *art = Art::Picture(look),
            _ => {}
        }
        for (art, small) in &arts {
            if let Art::Symbol(family, _) = art {
                symbols.make(*family, &[Scale::of(*small)]);
            }
        }
        details.picture(&arts, same, turn.first);
        details.look = look_now;
        let (title, mut rows, asked) = match (&subject, item) {
            (Subject::One(path), Some(item)) => (
                item.entry.words().into_owned(),
                about_item(item, details.facts.as_ref(), details.look.as_ref()),
                Some((path.clone(), item.entry.changed, item.entry.kind)),
            ),
            (Subject::Many(_), _) => (
                format!("{} items", leaf.sum().count),
                about_many(leaf),
                None,
            ),
            _ => {
                let all = query.is_empty();
                let count = if all { leaf.count() } else { leaf.known(*look) };
                let rows = about_folder(count, leaf.free, details.facts.as_ref());
                let kind: &'static Kind = &FOLDER;
                (
                    name_of(&leaf.folder),
                    rows,
                    Some((leaf.folder.clone(), 0, kind)),
                )
            }
        };
        rows.truncate(most);
        details.call(text, &title, turn);
        details.write(&rows, turn);
        details.offer(&able, turn);
        if let Some((path, changed, kind)) = asked.filter(|_| turn.still) {
            let key = Some((path.clone(), changed));
            if details.asked != key {
                details.asked = key;
                scout.inspect(path, kind);
            }
        }
    }

    pub(super) fn draw_details(&self, sheet: &mut Sheet) {
        let details = &self.details;
        if details.open.value <= 0.0 {
            return;
        }
        let theme = theme();
        let places = Places::new(self.size);
        let [x, y, width, height] = places.panel;
        sheet.shift = (ROOM * (1.0 - details.open.value), 0.0);
        float(sheet, places.panel, self.ground());
        let look = style(14.0, Weight::SEMIBOLD, theme.text, Align::Start);
        sheet.text("Details", (x + PAD + 2.0, y + HEADER / 2.0), look, 1.0);
        self.draw_header_tool(sheet, Spot::Grow, places.grow, Icon::Grow);
        self.draw_header_tool(sheet, Spot::Shut, places.shut, Icon::Halt);
        let radius = theme.corners.min(8.0);
        sheet.panel(places.preview, radius, theme.card, theme.glass.plate());
        sheet.within(places.preview, |sheet| {
            for place in (0..FACES).rev() {
                for shot in details.shots.iter().filter(|shot| shot.place == place) {
                    shot.draw(sheet, places.preview, &self.symbols);
                }
            }
        });
        let seen = details.title.shown.value;
        let mut down = places.preview[1] + places.preview[3] + NAME.0;
        for (index, words) in details.name.iter().enumerate() {
            let middle = down + NAME.1 * (index as f32 + 0.5);
            sheet.text(words, (x + PAD + 2.0, middle), name_style(), seen);
        }
        down += details.top.value + NAME.2;
        let card = [
            x + PAD,
            down,
            width - PAD * 2.0,
            details.tall.value.max(0.0),
        ];
        sheet.panel(card, radius, theme.card, theme.glass.plate());
        sheet.within(card, |sheet| {
            for line in &details.lines {
                line.draw(sheet, card);
            }
        });
        let bottom = [x + 1.0, y + height - FEET, width - 2.0, 1.0];
        if self.pick.is_none() {
            sheet.panel(bottom, 0.0, theme.text, INK_LINE);
        }
        for (index, (deed, frame)) in details.deeds.iter().zip(places.deeds).enumerate() {
            self.draw_deed(sheet, Spot::Deed(index), frame, &deed.words);
        }
        sheet.shift = (0.0, 0.0);
    }

    fn draw_header_tool(&self, sheet: &mut Sheet, spot: Spot, frame: Frame, drawing: Icon) {
        let theme = theme();
        let (heat, depth) = (self.form.heat(spot), self.form.depth(spot));
        let warm = INK_HEAT * (heat + depth);
        sheet.panel(frame, frame[3] / 2.0, theme.text, warm);
        let color = shade(theme.muted, theme.text, heat);
        let center = (frame[0] + TOOL / 2.0, frame[1] + TOOL / 2.0);
        let (size, ready) = (1.0 - 0.1 * depth, self.form.ready(spot));
        icon_sized(sheet, drawing, center, size, (color, ready));
    }

    fn draw_deed(&self, sheet: &mut Sheet, spot: Spot, frame: Frame, words: &Words) {
        let theme = theme();
        let (heat, depth) = (self.form.heat(spot), self.form.depth(spot));
        let ready = self.form.ready(spot);
        let warm = INK_REST + 0.02 + INK_HEAT * (heat + depth);
        sheet.panel(frame, theme.corners.min(8.0), theme.text, warm * ready);
        let look = style(13.0, Weight::MEDIUM, theme.text, Align::Center);
        let center = (frame[0] + frame[2] / 2.0, frame[1] + BUTTON / 2.0);
        let shown = words.shown.value * ready;
        sheet.text_within(&words.now, center, look, frame[2] - 12.0, shown);
    }
}

impl Shot {
    fn draw(&self, sheet: &mut Sheet, frame: Frame, symbols: &Symbols) {
        let shown = self.shown.value.clamp(0.0, 1.0);
        if self.small {
            self.draw_card(sheet, frame, symbols, shown);
            return;
        }
        let [x, y, width, height] = frame;
        match &self.art {
            Kept::Symbol(family, name) => {
                let side = SYMBOL_SIDE.min(height - AROUND * 2.0);
                let frame = centered((x + width / 2.0, y + height / 2.0), side);
                symbols.show(sheet, (*family, name), frame, Scale::Show, shown);
            }
            Kept::Picture(picture) => {
                let area = [
                    x + AROUND,
                    y + AROUND,
                    width - AROUND * 2.0,
                    height - AROUND * 2.0,
                ];
                sheet.picture(
                    picture,
                    fit(area, &picture.image, most(picture)),
                    4.0,
                    shown,
                );
            }
        }
    }

    fn draw_card(&self, sheet: &mut Sheet, frame: Frame, symbols: &Symbols, shown: f32) {
        let [x, y, width, height] = frame;
        let (aside, turn) = PILE[self.place];
        let (aside, turn) = (aside * shown, turn * shown);
        let center = (x + width / 2.0 + aside, y + height / 2.0);
        let side = CARD.min((height - AROUND * 2.0) / 1.15);
        let card = centered(center, side);
        let inside = centered(center, side - CARD_EDGE * 2.0);
        if turn == 0.0 {
            lift(sheet, card, CARD_ROUND, shown);
        } else {
            let theme = theme();
            let edge = shade(theme.card, theme.text, INK_CHOSEN);
            let tilt = Transform::from_rotate_at(turn.to_degrees(), center.0, center.1);
            for (inset, color) in [(0.0, edge), (1.0, theme.card)] {
                let part = centered(center, side - inset * 2.0);
                let path = outline(part, CARD_ROUND - inset);
                let path = path.and_then(|path| path.transform(tilt));
                sheet.path(path, None, color, shown);
            }
        }
        match &self.art {
            Kept::Symbol(family, name) if turn == 0.0 => {
                symbols.show(sheet, (*family, name), inside, Scale::Tile, shown);
            }
            Kept::Symbol(family, _) => {
                if let Some(symbol) = symbols.get(*family, Scale::Tile) {
                    sheet.picture_turned(symbol, inside, turn, shown);
                }
            }
            Kept::Picture(picture) => {
                let frame = fit(inside, &picture.image, most(picture));
                if turn == 0.0 {
                    sheet.picture(picture, frame, 3.0, shown);
                } else {
                    sheet.picture_turned(picture, frame, turn, shown);
                }
            }
        }
    }
}

fn centered((x, y): (f32, f32), side: f32) -> Frame {
    [x - side / 2.0, y - side / 2.0, side, side]
}

fn most(picture: &Picture) -> f32 {
    let whole = picture.image.width.max(picture.image.height) < WHOLE;
    if whole { 1.0 } else { f32::INFINITY }
}

impl Line {
    fn draw(&self, sheet: &mut Sheet, [x, y, width, _]: Frame) {
        let theme = theme();
        let shown = self.shown.value.clamp(0.0, 1.0);
        let down = self.y.value;
        let middle = y + down + ROW / 2.0;
        if down > 1.0 {
            let line = [x + PAD, y + down, width - PAD, 1.0];
            sheet.panel(line, 0.0, theme.text, INK_LINE * 0.8 * shown);
        }
        let look = style(12.5, Weight::MEDIUM, theme.text, Align::Start);
        sheet.text(self.name, (x + PAD, middle), look, shown);
        let taken = sheet.width(self.name, look);
        let look = style(12.5, Weight::MEDIUM, theme.muted, Align::End);
        let told = shown * self.value.shown.value;
        let room = width - PAD * 3.0 - taken;
        let at = (x + width - PAD, middle);
        sheet.text_within(&self.value.now, at, look, room, told);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{FOOT, ROOMY};

    const WALKING: Turn = Turn {
        first: false,
        still: false,
        patient: true,
    };
    const STILL: Turn = Turn {
        still: true,
        ..WALKING
    };

    fn photo(shade: u8) -> Picture {
        let image = crate::image::Image {
            pixels: vec![[shade, shade, shade, 255]; 4],
            width: 2,
            height: 2,
        };
        Picture::new(image)
    }

    #[test]
    fn a_hurried_walk_leaves_no_picture_behind() {
        let mut details = Details::new();
        let photos: Vec<[Picture; 2]> = (0..6).map(|n| [photo(n), photo(n + 100)]).collect();
        details.picture(&[(Art::Picture(&photos[0][0]), false)], false, true);
        for [small, sharp] in &photos {
            details.picture(&[(Art::Picture(small), false)], false, false);
            details.step(1.0 / 144.0);
            details.picture(&[(Art::Picture(sharp), false)], true, false);
            for _ in 0..3 {
                details.step(1.0 / 144.0);
            }
        }
        let [small, sharp] = &photos[5];
        let own =
            |shot: &Shot| shot.art.is(Art::Picture(small)) || shot.art.is(Art::Picture(sharp));
        let others = || details.shots.iter().filter(|shot| !own(shot));
        assert!(others().count() > 0);
        assert!(others().all(|shot| shot.shown.target() == 0.0 && !shot.under));
        for _ in 0..40 {
            details.step(1.0 / 144.0);
        }
        let left = details.shots.iter().filter(|shot| !own(shot));
        assert!(left.map(|shot| shot.shown.value).fold(0.0, f32::max) < 0.05);
    }

    fn passes(words: &mut Words, seconds: f32) {
        for _ in 0..(seconds * 144.0) as usize {
            words.shown.step(1.0 / 144.0);
        }
    }

    #[test]
    fn words_that_stay_true_never_blink() {
        let mut words = Words::new();
        assert!(words.turn_to(Some("PNG image"), STILL));
        passes(&mut words, 0.3);
        assert_eq!(words.shown.value, 1.0);
        words.sure = false;
        words.turn_to(None, WALKING);
        passes(&mut words, 0.1);
        assert_eq!(words.shown.value, 1.0);
        assert!(!words.turn_to(Some("PNG image"), WALKING));
        passes(&mut words, 0.1);
        assert_eq!(words.shown.value, 1.0);
    }

    #[test]
    fn other_words_wait_until_the_old_are_gone_and_the_walk_ends() {
        let mut words = Words::new();
        words.turn_to(Some("9 bytes"), STILL);
        passes(&mut words, 0.3);
        words.sure = false;
        assert!(!words.turn_to(Some("2 MB"), STILL));
        passes(&mut words, 0.03);
        assert!(!words.turn_to(Some("2 MB"), STILL));
        assert!(words.shown.value > 0.0 && words.now == "9 bytes");
        passes(&mut words, 0.1);
        assert!(!words.turn_to(Some("2 MB"), WALKING));
        assert!(words.turn_to(Some("2 MB"), STILL));
        passes(&mut words, 0.3);
        assert!(words.turn_to(Some("3 MB"), STILL));
        assert_eq!((words.now.as_str(), words.shown.value), ("3 MB", 1.0));
    }

    #[test]
    fn what_is_not_known_in_time_is_not_shown() {
        let mut words = Words::new();
        words.turn_to(Some("Read only"), STILL);
        passes(&mut words, 0.3);
        words.sure = false;
        let late = Turn {
            patient: false,
            ..STILL
        };
        words.turn_to(None, late);
        passes(&mut words, 0.3);
        assert_eq!(words.shown.value, 0.0);
        words.turn_to(Some(""), STILL);
        passes(&mut words, 0.3);
        assert!(words.shown.settled() && words.shown.value == 0.0);
    }

    #[test]
    fn everything_has_its_place_in_any_window() {
        for width in (ROOMY as usize..2000).step_by(61) {
            for height in 420..1200 {
                let places = Places::new((width as f32, height as f32));
                let [left, top, across, tall] = places.panel;
                assert_eq!(left + across + INSET, width as f32);
                assert_eq!(top + tall + INSET, height as f32);
                let [_, y, _, preview] = places.preview;
                let card = y + preview + NAME.0 + NAME.1 * 2.0 + NAME.2;
                let end = card + ROW * places.rows as f32;
                assert!(places.rows >= 3, "{height}");
                assert!(end <= height as f32 - INSET - FEET, "{height}");
                let [first, second] = places.deeds;
                assert!(first[0] + first[2] < second[0]);
                assert!(second[0] + second[2] <= left + across - PAD);
                assert!(first[1] + first[3] < height as f32 - INSET);
                assert!(places.shut[0] + TOOL <= left + across);
                assert!(top + HEADER > BAR && FEET > FOOT);
            }
        }
    }
}
