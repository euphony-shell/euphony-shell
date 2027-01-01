mod bars;
mod change;
mod details;
mod guest;
mod pick;

use std::{
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};

use cosmic_text::Weight;

use bars::{Bar, Crumb};
use change::{Act, Changes};
use details::{Details, Places};
use guest::Guests;
use pick::Pick;

use crate::{
    app::{App, Held, Key, Point, Screen, Turn, Waker},
    clip::{Errand, Load, Piece},
    config::{INDEX_FILE, Rgba, WALLPAPER_FILE},
    drag::{Grab, Visit, Way, Wish},
    folder::{Order, Shape, Sorting, size_words},
    form::{Form, Kind, Place},
    hands::Hands,
    kinds::{Family, Kinds},
    leaf::{EDGE, Leaf, Look},
    lists,
    peek::Peek,
    pictures::Pictures,
    rooms::{Room, name_of, rooms, trash_place},
    scout::{Reading, Scout, Told},
    sheet::{Frame, Sheet},
    side::{Notice, Row, Side},
    spring::{Ramp, Spring},
    symbols::{Scale, Symbols},
    text::{Align, Style, Text},
    theme::{ground, theme},
    trash::Trash,
    wallpaper,
    widgets::{self, Icon, style},
};

const UNKNOWN: (f32, f32) = (1.0, 1.0);
const BAR: f32 = 54.0;
const HEAD: f32 = 26.0;
const FOOT: f32 = 36.0;
const WIDE: f32 = 700.0;
const ROOMY: f32 = 780.0;
const NOTICE_LOW: f32 = 2.0;
const BAR_WIDTH: f32 = 4.0;
const BAR_SECONDS: (f32, f32) = (0.15, 0.9);
const OPEN_AT_ONCE: usize = 12;
const ORDERS: [(Order, &str); 4] = [
    (Order::Name, "Name"),
    (Order::Changed, "Changed"),
    (Order::Size, "Size"),
    (Order::Kind, "Kind"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Spot {
    Room(usize),
    Back,
    Forward,
    View,
    Details,
    Empty,
    Search,
    Clear,
    Order(usize),
    Crumb(usize),
    Halt,
    Grow,
    Shut,
    Deed(usize),
    Cancel,
    Use,
}

struct Stop {
    folder: PathBuf,
    offset: f32,
    chosen: Option<OsString>,
}

struct Going {
    folder: PathBuf,
    way: f32,
    stop: usize,
    chosen: Option<OsString>,
}

#[derive(Default)]
struct Phrase {
    before: String,
    now: String,
    shown: Spring,
}

pub struct Index {
    size: (f32, f32),
    file: Option<PathBuf>,
    look: Look,
    kinds: Arc<Kinds>,
    symbols: Symbols,
    scout: Scout,
    rooms: Vec<Room>,
    wide: Spring,
    form: Form<Spot>,
    leaf: Option<Leaf>,
    leaving: Option<Leaf>,
    trail: Vec<Stop>,
    stop: usize,
    going: Option<Going>,
    waiting: bool,
    crumbs: Vec<Crumb>,
    old_crumbs: Vec<Crumb>,
    labels: [f32; ORDERS.len()],
    chosen_order: [Spring; ORDERS.len()],
    turned: Spring,
    query: String,
    asked: String,
    typing: bool,
    seeking: bool,
    query_shown: Spring,
    seek: Spring,
    caret: Spring,
    details: Details,
    facts: Phrase,
    counting: bool,
    void: Spring,
    spacious: bool,
    void_words: String,
    view: Spring,
    star: Spring,
    awake: Spring,
    bar: Ramp,
    notice: Notice,
    peek: Option<Peek>,
    changes: Changes,
    guests: Guests,
    pictures: Pictures,
    wall: Option<PathBuf>,
    pick: Option<Pick>,
    screen: (u32, u32),
    pointer: Option<Point>,
    held: Held,
    stale: bool,
    closed: bool,
}

impl Phrase {
    fn say(&mut self, words: String) {
        if words != self.now {
            self.before = std::mem::replace(&mut self.now, words);
            self.shown.jump(0.0);
            self.shown.set_target(1.0);
        }
    }

    fn draw(&self, sheet: &mut Sheet, at: Point, look: Style, room: f32, opacity: f32) {
        let shown = self.shown.value.clamp(0.0, 1.0);
        let before = (1.0 - shown * 2.0).max(0.0);
        sheet.text_within(&self.before, at, look, room, before * opacity);
        let now = (shown * 2.0 - 1.0).max(0.0);
        sheet.text_within(&self.now, at, look, room, now * opacity);
    }
}

impl Look {
    fn read(file: &Path) -> Self {
        let mut look = Self::default();
        for line in lists::read_from(file).unwrap_or_default() {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match name.trim() {
                "view" => look.list = value == "list",
                "hidden" => look.hidden = value == "yes",
                "details" => look.details = value == "yes",
                "reversed" => look.sorting.reversed = value == "yes",
                "order" => {
                    look.sorting.order = match value {
                        "size" => Order::Size,
                        "changed" => Order::Changed,
                        "kind" => Order::Kind,
                        _ => Order::Name,
                    }
                }
                _ => {}
            }
        }
        look
    }

    fn save(self, file: &Path) -> io::Result<()> {
        let word = |is: bool| if is { "yes" } else { "no" };
        let order = match self.sorting.order {
            Order::Name => "name",
            Order::Size => "size",
            Order::Changed => "changed",
            Order::Kind => "kind",
        };
        lists::renew(
            file,
            &[
                format!("view = {}", if self.list { "list" } else { "icons" }),
                format!("order = {order}"),
                format!("reversed = {}", word(self.sorting.reversed)),
                format!("hidden = {}", word(self.hidden)),
                format!("details = {}", word(self.details)),
            ],
            |_| true,
        )
    }
}

impl Index {
    pub fn new(wake: Waker, start: Option<PathBuf>) -> Self {
        let trash = Trash::new(trash_place().unwrap_or_default());
        let index = Self::with(wake, start, lists::locate(INDEX_FILE), rooms(), trash);
        Self {
            wall: lists::locate(WALLPAPER_FILE),
            ..index
        }
    }

    pub fn picker(wake: Waker, start: Option<PathBuf>) -> Self {
        Self {
            pick: Some(Pick::default()),
            ..Self::new(wake, start)
        }
    }

    fn with(
        wake: Waker,
        start: Option<PathBuf>,
        file: Option<PathBuf>,
        rooms: Vec<Room>,
        trash: Trash,
    ) -> Self {
        let look = file.as_deref().map_or_else(Look::default, Look::read);
        let mut bar = Ramp::new(BAR_SECONDS.1);
        bar.head_to(0.0, BAR_SECONDS.1);
        let kinds = Arc::new(Kinds::load());
        let mut index = Self {
            size: UNKNOWN,
            file,
            look,
            kinds: kinds.clone(),
            symbols: Symbols::default(),
            changes: Changes::new(Hands::new(trash, wake.clone())),
            guests: Guests::default(),
            pictures: Pictures::new(wake.clone()),
            wall: None,
            pick: None,
            screen: wallpaper::size_for(std::iter::empty()),
            scout: Scout::new(wake, kinds),
            rooms,
            wide: Spring::default(),
            form: Form::default(),
            leaf: None,
            leaving: None,
            trail: Vec::new(),
            stop: 0,
            going: None,
            waiting: false,
            crumbs: Vec::new(),
            old_crumbs: Vec::new(),
            labels: Default::default(),
            chosen_order: Default::default(),
            turned: Spring::default(),
            query: String::new(),
            asked: String::new(),
            typing: false,
            seeking: false,
            query_shown: Spring::default(),
            seek: Spring::default(),
            caret: Spring::default(),
            details: Details::new(),
            facts: Phrase::default(),
            counting: false,
            void: Spring::default(),
            spacious: false,
            void_words: String::new(),
            view: Spring::default(),
            star: Spring::default(),
            awake: Spring::default(),
            bar,
            notice: Notice::default(),
            peek: None,
            pointer: None,
            held: Held::default(),
            stale: true,
            closed: false,
        };
        index.view.jump(f32::from(look.list));
        index.turned.jump(f32::from(look.sorting.reversed));
        for (spring, (order, _)) in index.chosen_order.iter_mut().zip(ORDERS) {
            spring.jump(f32::from(look.sorting.order == order));
        }
        let start = start.or_else(env::home_dir);
        let start = start.unwrap_or_else(|| "/".into());
        let named = start.parent().zip(start.file_name());
        let (folder, chosen) = match named.filter(|_| !start.is_dir()) {
            Some((folder, name)) => (folder.into(), Some(name.into())),
            None => (start, None),
        };
        index.travel(folder, 1.0, 0, chosen);
        index
    }

    fn side(&self, height: f32, wide: f32) -> Side {
        let groups: Vec<_> = self.rooms.iter().map(group).collect();
        Side::new(height, &groups, wide)
    }

    fn ground(&self) -> Rgba {
        ground(self.awake.value)
    }

    fn roomy(&self) -> bool {
        self.size.0 >= ROOMY
    }

    fn detailed(&self) -> bool {
        self.look.details && self.roomy()
    }

    fn stage(&self) -> Frame {
        let left = Side::across(f32::from(self.size.0 >= WIDE));
        let details = if self.detailed() { details::ROOM } else { 0.0 };
        let (top, foot) = (BAR + HEAD, FOOT);
        let height = (self.size.1 - top - foot).max(1.0);
        [left, top, (self.size.0 - left - details).max(1.0), height]
    }

    fn breadth(&self) -> (f32, f32) {
        let left = Side::across(self.wide.value);
        let right = self.size.0 - self.details.across();
        (left, (right - left).max(1.0))
    }

    fn on_stage(&self, (x, y): Point) -> Option<Point> {
        let stage = self.stage();
        widgets::holds(stage, (x, y)).then_some((x - stage[0], y - stage[1]))
    }

    fn travel(&mut self, folder: PathBuf, way: f32, stop: usize, chosen: Option<OsString>) {
        self.scout.open(folder.clone(), self.look.sorting);
        self.waiting = false;
        self.going = Some(Going {
            folder,
            way,
            stop,
            chosen,
        });
    }

    fn visit(&mut self, folder: PathBuf) {
        let here = self.leaf.as_ref().map(|leaf| leaf.folder.as_path());
        if here == Some(&folder) {
            return;
        }
        let up = here.is_some_and(|here| here.starts_with(&folder));
        let chosen = here
            .filter(|_| up)
            .and_then(|here| here.strip_prefix(&folder).ok()?.iter().next())
            .map(OsString::from);
        let way = if up { -1.0 } else { 1.0 };
        self.travel(folder, way, self.stop + 1, chosen);
    }

    fn go(&mut self, forward: bool) {
        let stop = if forward {
            self.stop + 1
        } else {
            self.stop.wrapping_sub(1)
        };
        if let Some(Stop { folder, chosen, .. }) = self.trail.get(stop) {
            let way = if forward { 1.0 } else { -1.0 };
            self.travel(folder.clone(), way, stop, chosen.clone());
        }
    }

    fn above(&mut self) {
        let above = self.leaf.as_ref().and_then(|leaf| leaf.folder.parent());
        if let Some(above) = above.map(PathBuf::from) {
            self.visit(above);
        }
    }

    fn remember(&mut self) {
        let Some((leaf, stop)) = self.leaf.as_ref().zip(self.trail.get_mut(self.stop)) else {
            return;
        };
        stop.offset = leaf.scroll.offset();
        let chosen = leaf.chosen.map(|item| leaf.items[item].entry.name.clone());
        stop.chosen = chosen;
    }

    fn arrive(&mut self, mut leaf: Leaf, going: Going) {
        self.remember();
        let known = self.trail.get(going.stop);
        let known = known.filter(|stop| stop.folder == going.folder);
        let offset = known.map_or(0.0, |stop| stop.offset);
        if known.is_none() {
            self.trail.truncate(going.stop);
            self.trail.push(Stop {
                folder: going.folder,
                offset: 0.0,
                chosen: None,
            });
        }
        self.stop = going.stop.min(self.trail.len() - 1);
        if std::mem::take(&mut self.waiting) {
            self.notice.hush();
        }
        self.query.clear();
        self.query_shown.set_target(0.0);
        self.stop_seeking();
        if let Some(peek) = &mut self.peek {
            peek.close();
        }
        self.changes.leave();
        self.star.set_target(self.nearest_room(&leaf.folder));
        self.name_folders(&mut leaf);
        leaf.dress(self.look, "");
        let chosen = going.chosen.and_then(|name| leaf.find(&name));
        if self.size != UNKNOWN {
            let [_, _, width, height] = self.stage();
            leaf.fit((width, height), self.look.list);
            leaf.scroll.leap(offset);
        }
        leaf.choose(chosen, offset == 0.0);
        let resting = leaf.scroll.goal();
        leaf.scroll.leap(resting);
        leaf.arrive(going.way);
        if let Some(mut old) = self.leaf.replace(leaf) {
            old.leave(going.way);
            self.leaving = Some(old);
        }
        self.hover();
        self.stale = true;
    }

    fn name_folders(&self, leaf: &mut Leaf) {
        for room in &self.rooms {
            if room.path.parent() == Some(&leaf.folder)
                && let Some(index) = room.path.file_name().and_then(|name| leaf.find(name))
            {
                leaf.items[index].family = Family::Folder(Some(room.icon));
            }
        }
    }

    fn nearest_room(&self, folder: &Path) -> f32 {
        let rooms = self.rooms.iter().enumerate();
        let around = rooms.filter(|(_, room)| folder.starts_with(&room.path));
        let nearest = around.max_by_key(|(_, room)| room.path.components().count());
        nearest.map_or(0.0, |(index, _)| index as f32)
    }

    fn hear(&mut self, told: Told) {
        match told {
            Told::Folder(Reading {
                folder,
                sorting,
                mut entries,
                free,
                ..
            }) => {
                if let Some(entries) = entries.as_mut().ok().filter(|_| self.pick.is_some()) {
                    entries.retain(pick::fits);
                }
                let expected = |going: &mut Going| going.folder == folder;
                if let Some(going) = self.going.take_if(expected) {
                    match entries {
                        Ok(entries) => {
                            let leaf = Leaf::new(folder, entries, sorting, free);
                            self.arrive(leaf, going);
                        }
                        Err(error) => self.refuse(&folder, &error),
                    }
                } else if let Some(leaf) = &mut self.leaf
                    && leaf.folder == folder
                {
                    match entries {
                        Ok(entries) => {
                            if leaf.merge(entries, free) {
                                self.dress();
                                self.look_for_awaited();
                            }
                        }
                        Err(_) => self.flee(&folder),
                    }
                }
            }
            Told::Thumb { wish, thumb } => {
                if let Some(leaf) = &mut self.leaf
                    && leaf.folder == wish.folder
                {
                    leaf.receive(&wish, thumb);
                }
            }
            Told::Peek { path, body } => {
                if let Some(peek) = self.peek.as_mut().filter(|peek| peek.path == path) {
                    peek.receive(body);
                }
            }
            Told::Facts { path, facts } => self.details.learn(&path, facts),
            Told::Look { path, picture } => self.details.see(path, picture),
            Told::Slow(folder) => {
                let waiting = |going: &Going| going.folder == folder;
                if self.going.as_ref().is_some_and(waiting) {
                    self.waiting = true;
                    self.notice.tell(format!("Opening {}…", name_of(&folder)));
                }
            }
            Told::Refused(path) => {
                let name = name_of(&path);
                self.notice.tell(format!("No application opens {name}"));
            }
            Told::Locked(path) => self.ask_to_run(path),
            Told::Stumbled(path) => {
                let name = name_of(&path);
                self.notice.tell(format!("{name} did not start"));
            }
        }
    }

    fn refuse(&mut self, folder: &Path, error: &io::Error) {
        let name = name_of(folder);
        let reason = match error.kind() {
            io::ErrorKind::PermissionDenied => "it is private".into(),
            io::ErrorKind::NotFound => "it is gone".into(),
            _ => error.to_string(),
        };
        self.notice.tell(format!("Cannot open {name}: {reason}"));
        if self.leaf.is_none() && folder != Path::new("/") {
            let above = folder.parent().unwrap_or(Path::new("/"));
            self.travel(above.into(), 1.0, 0, None);
        }
    }

    fn flee(&mut self, folder: &Path) {
        self.notice.tell(format!("{} is gone", name_of(folder)));
        let near = folder.ancestors().find(|near| near.is_dir());
        if let Some(near) = near.map(PathBuf::from) {
            self.travel(near, -1.0, self.stop + 1, None);
        }
    }

    fn dress(&mut self) {
        let look = self.look;
        let query = self.query.clone();
        if let Some(mut leaf) = self.leaf.take() {
            self.name_folders(&mut leaf);
            leaf.dress(look, &query);
            self.leaf = Some(leaf);
        }
        self.hover();
    }

    fn change_look(&mut self, look: Look) {
        self.look = look;
        self.view.set_target(f32::from(look.list));
        self.turned.set_target(f32::from(look.sorting.reversed));
        for (spring, (order, _)) in self.chosen_order.iter_mut().zip(ORDERS) {
            spring.set_target(f32::from(look.sorting.order == order));
        }
        self.form.set(Spot::View, f32::from(look.list));
        self.dress();
        self.stale = true;
        if let Some(Err(error)) = self.file.as_deref().map(|file| look.save(file)) {
            eprintln!("cannot save how Index looks: {error}");
        }
    }

    fn search(&mut self, query: String) {
        self.query = query;
        self.dress();
        if let Some(leaf) = &mut self.leaf {
            let best = (!self.query.is_empty()).then(|| leaf.best(&self.query));
            let chosen = best.flatten().or(leaf.chosen);
            leaf.choose(chosen, true);
        }
        if !self.query.is_empty() {
            self.asked.clone_from(&self.query);
        }
        let shown = !self.query.is_empty();
        self.query_shown.set_target(f32::from(shown));
        self.stale = true;
    }

    fn seek(&mut self) {
        self.form.leave();
        self.seeking = true;
        self.stale = true;
    }

    fn stop_seeking(&mut self) {
        self.stale |= self.seeking || self.typing;
        (self.seeking, self.typing) = (false, false);
    }

    fn open(&mut self, item: usize) {
        let Some(leaf) = &mut self.leaf else { return };
        let path = leaf.folder.join(&leaf.items[item].entry.name);
        match leaf.items[item].entry.shape {
            Shape::Folder => self.visit(path),
            Shape::File if self.pick.is_some() => self.use_picked(),
            Shape::File => {
                leaf.beat(item);
                self.scout.launch(vec![path]);
            }
            Shape::Odd => {
                let name = name_of(&path);
                self.notice.tell(format!("{name} cannot be opened"));
            }
        }
    }

    fn open_picked(&mut self) {
        let Some(leaf) = &mut self.leaf else { return };
        let picked = leaf.picked();
        if self.pick.is_some() && picked.len() > 1 {
            return self.notice.tell("Pick one picture".into());
        }
        if picked.len() > OPEN_AT_ONCE {
            let words = format!("{} at once is too much to open", picked.len());
            return self.notice.tell(words);
        }
        if let [item] = *picked {
            return self.open(item);
        }
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        for item in picked {
            let path = leaf.folder.join(&leaf.items[item].entry.name);
            match leaf.items[item].entry.shape {
                Shape::Folder => folders.push(path),
                Shape::File => files.push(path),
                Shape::Odd => continue,
            }
            leaf.beat(item);
        }
        self.scout.launch(files);
        for folder in folders {
            self.open_window(Some(folder));
        }
    }

    fn open_window(&mut self, folder: Option<PathBuf>) {
        let program = env::current_exe().unwrap_or_else(|_| "euphony-ui".into());
        let opened = Command::new(program)
            .arg("index")
            .args(folder)
            .stdin(Stdio::null())
            .spawn();
        if let Err(error) = opened {
            self.notice.tell(format!("No new window: {error}"));
        }
    }

    fn peek(&mut self) {
        if let Some(peek) = &mut self.peek {
            if peek.is_open() {
                peek.close();
            } else {
                peek.reopen();
            }
            return;
        }
        let Some(leaf) = &self.leaf else { return };
        let Some(chosen) = leaf.chosen else { return };
        self.details.lent = self.form.held() == Some(Spot::Grow);
        let [left, top, width, height] = self.stage();
        let middle = [width / 2.0 - 20.0, height / 2.0 - 20.0, 40.0, 40.0];
        let [x, y, across, down] = leaf.icon_of(chosen).unwrap_or(middle);
        let item = &leaf.items[chosen];
        let path = leaf.folder.join(&item.entry.name);
        self.scout.peek(path.clone(), item.entry.kind.name);
        let from = if self.details.lent {
            Places::new(self.size).preview
        } else {
            [x + left, y + top, across, down]
        };
        self.peek = Some(Peek::new(item.entry.name.clone(), path, from));
    }

    fn peeking(&self) -> bool {
        self.peek.as_ref().is_some_and(Peek::is_open)
    }

    fn walk(&mut self, key: Key) {
        let Some(leaf) = &mut self.leaf else { return };
        if self.held.shift {
            leaf.stretch(key);
        } else {
            leaf.walk(key);
        }
        self.changes.forget();
        self.stop_seeking();
        let Some(leaf) = &self.leaf else { return };
        if let Some(peek) = self.peek.as_mut().filter(|peek| peek.is_open())
            && let Some(chosen) = leaf.chosen
        {
            peek.turn_to(leaf.items[chosen].entry.name.clone());
        }
    }

    fn act(&mut self, spot: Spot, value: f32) {
        match spot {
            Spot::Room(room) => {
                self.form.leave();
                if let Some(path) = self.rooms.get(room).map(|room| room.path.clone()) {
                    self.visit(path);
                }
            }
            Spot::Crumb(crumb) => {
                self.form.leave();
                if let Some(folder) = self.crumbs.get(crumb).map(|crumb| crumb.folder.clone()) {
                    self.visit(folder);
                }
            }
            Spot::Halt => {
                self.form.leave();
                self.changes.hands.stop();
            }
            Spot::Details | Spot::Shut => {
                self.form.leave();
                self.perform(Act::Details);
            }
            Spot::Empty => {
                self.form.leave();
                self.perform(Act::Empty);
            }
            Spot::Search => self.seek(),
            Spot::Clear => {
                self.search(String::new());
                self.seek();
            }
            Spot::Grow => {
                self.peek();
                self.form.leave();
            }
            Spot::Deed(deed) => {
                self.form.leave();
                if let Some(act) = self.details.deed(deed) {
                    self.perform(act);
                }
            }
            Spot::Cancel => self.closed = true,
            Spot::Use => self.use_picked(),
            Spot::Back => self.go(false),
            Spot::Forward => self.go(true),
            Spot::View => self.change_look(Look {
                list: value > 0.5,
                ..self.look
            }),
            Spot::Order(index) => {
                let (order, _) = ORDERS[index];
                let old = self.look.sorting;
                let reversed = old.order == order && !old.reversed;
                self.change_look(Look {
                    sorting: Sorting { order, reversed },
                    ..self.look
                });
            }
        }
    }

    fn command(&mut self, letter: char) {
        match letter {
            'h' => self.change_look(Look {
                hidden: !self.look.hidden,
                ..self.look
            }),
            'r' if self.going.is_none() => {
                if let Some(leaf) = &self.leaf {
                    self.scout.open(leaf.folder.clone(), self.look.sorting);
                }
            }
            'w' => self.closed = true,
            'f' => self.seek(),
            'i' => self.perform(Act::Details),
            'c' => self.perform(Act::Copy),
            'x' => self.perform(Act::Cut),
            'v' => self.perform(Act::Paste),
            'z' => self.perform(Act::Undo),
            'N' => self.perform(Act::Create),
            'F' => self.perform(Act::Write),
            '1' | '2' => self.change_look(Look {
                list: letter == '2',
                ..self.look
            }),
            'a' => {
                self.changes.forget();
                if let Some(leaf) = &mut self.leaf {
                    leaf.pick_all();
                }
            }
            'n' if self.pick.is_none() => {
                let folder = self.leaf.as_ref().map(|leaf| leaf.folder.clone());
                self.open_window(folder);
            }
            _ => {}
        }
    }

    fn hover(&mut self) {
        let covered = self.peek.is_some() || self.changes.covers();
        let at = self.pointer.filter(|_| !covered);
        let at = at.and_then(|at| self.on_stage(at));
        if let Some(leaf) = &mut self.leaf {
            leaf.hover(at.filter(|_| !leaf.has_band()));
        }
    }

    fn lay(&mut self, text: &mut Text) {
        self.find_crumbs(text);
        self.measure_labels(text);
        let first = self.form.frame(Spot::View).is_none();
        let sought = self.roomy() || self.seeking || !self.query.is_empty();
        self.seek.set_target(f32::from(sought));
        self.caret
            .set_target(f32::from(self.seeking || self.typing));
        let (width, height) = self.size;
        let wide = f32::from(width >= WIDE);
        self.wide.set_target(wide);
        let side = self.side(height, wide);
        let [left, _, across, _] = self.stage();
        let extras = [self.roomy(), self.can_empty()].map(f32::from);
        let bar = Bar::new((left, width), f32::from(sought), extras);
        self.spacious = bar.fits == 1.0;
        let places = Places::new(self.size);
        let round = |frame: Frame| Place::new(frame, frame[3] / 2.0).still();
        let drawn = |spot, place| (spot, Kind::Drawn, place);
        let corner = theme().corners.min(8.0);
        let rooms = (0..self.rooms.len()).map(|index| {
            let place = Place::new(side.row(index), corner).still();
            drawn(Spot::Room(index), place)
        });
        let mut all: Vec<(Spot, Kind, Place)> = rooms.collect();
        all.extend([
            drawn(Spot::Back, round(bar.back)),
            drawn(Spot::Forward, round(bar.forward)),
            (Spot::View, Kind::Choice(&["", ""]), round(bar.view)),
            drawn(Spot::Empty, round(bar.empty)),
            drawn(Spot::Details, round(bar.toggle)),
            drawn(Spot::Search, round(bar.search)),
            drawn(Spot::Clear, round(bar.clear)),
        ]);
        let view = f32::from(self.look.list);
        let labels = [0, 1, 2, 3].map(|index| self.label(index, view, (left, across)));
        for (index, (frame, _)) in labels.into_iter().enumerate() {
            all.push(drawn(Spot::Order(index), Place::new(frame, 8.0).still()));
        }
        for (index, crumb) in self.crumbs.iter().enumerate() {
            let place = Place::new(crumb.frame, 6.0).still();
            all.push(drawn(Spot::Crumb(index), place));
        }
        let halt = [
            left + across - EDGE - 24.0,
            self.size.1 - FOOT + 6.0,
            24.0,
            24.0,
        ];
        all.push(drawn(Spot::Halt, round(halt)));
        all.push(drawn(Spot::Grow, round(places.grow)));
        all.push(drawn(Spot::Shut, round(places.shut)));
        for (index, frame) in places.deeds.into_iter().enumerate() {
            all.push(drawn(Spot::Deed(index), Place::new(frame, corner).still()));
        }
        all.extend(self.pick_places());
        self.form.lay(all);
        if first {
            self.form.start(Spot::View, view);
            self.seek.jump(f32::from(sought));
            self.wide.jump(wide);
            self.details.start(self.detailed());
        }
        self.open_spots(labels.map(|(_, shown)| shown > 0.5));
    }

    fn open_spots(&mut self, labels: [bool; ORDERS.len()]) {
        let (stop, last) = (self.stop, self.trail.len());
        let (busy, roomy, detailed) = (self.changes.busy(), self.roomy(), self.detailed());
        let asked = !self.query.is_empty();
        let full = self.spacious && self.can_empty();
        let able = [0, 1].map(|deed| self.details.deed(deed).is_some());
        let single = self.leaf.as_ref().is_some_and(|leaf| leaf.sum().count == 1);
        let usable = self.pick.is_some() && self.picked_picture().is_some();
        self.form.open(|spot| match spot {
            Spot::Halt => busy,
            Spot::Use => usable,
            Spot::Back => stop > 0,
            Spot::Forward => stop + 1 < last,
            Spot::Details => roomy,
            Spot::Empty => full,
            Spot::Clear => asked,
            Spot::Order(index) => labels[index],
            Spot::Grow => detailed && single,
            Spot::Shut => detailed,
            Spot::Deed(deed) => detailed && able[deed],
            _ => true,
        });
    }

    fn describe(&mut self) {
        let Some(leaf) = &self.leaf else { return };
        let count = leaf.count();
        let chosen = leaf.chosen.map(|item| &leaf.items[item].entry);
        let sum = leaf.sum();
        let words = match chosen {
            Some(_) if sum.count > 1 => {
                let size = sum.bytes.map(|bytes| format!(", {}", size_words(bytes)));
                format!("{} chosen{}", sum.count, size.unwrap_or_default())
            }
            Some(entry) => {
                let changed = crate::clock::when(entry.changed).unwrap_or_default();
                match entry.shape {
                    Shape::File => format!("{}, {changed}", size_words(entry.size)),
                    Shape::Folder => format!("Folder, {changed}"),
                    Shape::Odd => "Cannot be opened".into(),
                }
            }
            None if !self.query.is_empty() => {
                format!("{count} of {}", leaf.known(self.look))
            }
            None => {
                let ending = if count == 1 { "" } else { "s" };
                let free = leaf.free.map(|free| format!(", {} free", size_words(free)));
                format!("{count} item{ending}{}", free.unwrap_or_default())
            }
        };
        let many = sum.count > 1;
        if std::mem::replace(&mut self.counting, many) && many {
            self.facts.now = words;
        } else {
            self.facts.say(words);
        }
        let empty = count == 0;
        self.void.set_target(f32::from(empty));
        if empty {
            self.void_words = if self.query.is_empty() {
                "Nothing here".into()
            } else {
                format!("Nothing called “{}”", self.query)
            };
        }
    }

    fn update_peek(&mut self) {
        let stage = self.stage();
        let across = self.size.0 - stage[0];
        let lent = self.details.lent && self.detailed();
        let lent = lent.then(|| Places::new(self.size).preview);
        let Some(peek) = &mut self.peek else { return };
        let leaves = [&self.leaf, &self.leaving].into_iter().flatten();
        let Some(leaf) = leaves.into_iter().find(|leaf| peek.lies_in(leaf)) else {
            return peek.close();
        };
        if let Some(name) = peek.take_next()
            && let Some(index) = leaf.find(&name)
        {
            let path = leaf.folder.join(&name);
            self.scout
                .peek(path.clone(), leaf.items[index].entry.kind.name);
            peek.show(name, path);
        }
        let index = leaf.find(&peek.name);
        if index.is_none() {
            peek.close();
        }
        if let Some(index) = index {
            let family = leaf.items[index].family;
            self.symbols.make(family, &[Scale::Show]);
        }
        let home = index.and_then(|index| leaf.icon_of(index));
        let home = home.map(|[x, y, width, height]| [x + stage[0], y + stage[1], width, height]);
        let home = lent.or(home);
        let room = [stage[0], 0.0, across, self.size.1];
        peek.aim(room, index.map(|index| &leaf.items[index]), home);
    }
}

fn group(room: &Room) -> Option<&'static str> {
    let place = matches!(room.icon, Icon::Trash | Icon::Disk);
    Some(if place { "Locations" } else { "Favorites" })
}

impl App for Index {
    fn arrange(&mut self, text: &mut Text) {
        let current = theme();
        self.symbols.wear(&current);
        if std::mem::take(&mut self.stale) {
            self.lay(text);
        }
        self.describe();
        self.ready_to_pick();
        let [left, _, width, height] = self.stage();
        let list = self.look.list;
        let laid_out = |leaf: &mut Leaf| leaf.fit((width, height), list);
        if self.leaf.as_mut().is_some_and(laid_out) {
            self.hover();
        }
        if let Some(leaf) = &mut self.leaf {
            leaf.prepare(text, &mut self.symbols);
            if let Some(wishes) = leaf.wishes() {
                self.scout.wish(wishes);
            }
        }
        if let Some(leaf) = &mut self.leaving {
            leaf.prepare(text, &mut self.symbols);
        }
        self.lift_files(text);
        self.aim_guest();
        self.update_peek();
        self.arrange_changes(text);
        self.arrange_details(text);
        let view = f32::from(self.look.list);
        let stage = (left, width);
        self.open_spots([0, 1, 2, 3].map(|index| self.label(index, view, stage).1 > 0.5));
    }

    fn draw(&self, sheet: &mut Sheet) {
        let ground = self.ground();
        let side = Side::across(self.wide.value);
        sheet.ground([0.0, 0.0, self.size.0, self.size.1], side, ground);
        sheet.hidden = self.peek.as_ref().map_or([0; 4], Peek::covers);
        let rows = self.rooms.iter().enumerate().map(|(index, room)| Row {
            name: &room.name,
            icon: room.icon,
            heat: self.form.heat(Spot::Room(index)),
        });
        let side = self.side(self.size.1, self.wide.value);
        side.draw(sheet, rows, (ground, self.star.value));
        let [_, top, _, height] = self.stage();
        let (left, breadth) = self.breadth();
        let stage = [left, top, breadth, height];
        let view = self.view.value.clamp(0.0, 1.0);
        let extras = [Spot::Details, Spot::Empty].map(|spot| self.form.ready(spot));
        let bar = Bar::new((left, self.size.0), self.seek.value, extras);
        for leaf in self.leaving.iter().chain(&self.leaf) {
            sheet.opacity = leaf.opacity();
            if sheet.opacity > 0.0 {
                sheet.within(stage, |sheet| {
                    let offset = leaf.scroll.offset().round();
                    sheet.shift = (left + leaf.slide.value, top - offset);
                    leaf.draw_stripes(sheet, view * 2.0 - 1.0, breadth);
                    leaf.draw(sheet, &self.symbols, view, breadth);
                });
                sheet.shift = (leaf.slide.value, 0.0);
                self.draw_title(sheet, &bar, leaf);
            }
            (sheet.opacity, sheet.shift) = (1.0, (0.0, 0.0));
        }
        self.draw_lights(sheet, stage);
        self.draw_edges(sheet, stage);
        self.draw_void(sheet, stage);
        self.draw_scroll(sheet, stage);
        self.draw_naming(sheet, stage);
        self.draw_bar(sheet, &bar);
        self.draw_foot(sheet, stage);
        self.draw_details(sheet);
        sheet.hidden = [0; 4];
        if let Some(peek) = &self.peek {
            let mut leaves = self.leaf.iter().chain(&self.leaving);
            let leaf = leaves.find(|leaf| peek.lies_in(leaf));
            let item = leaf.and_then(|leaf| Some(&leaf.items[leaf.find(&peek.name)?]));
            peek.draw(sheet, item, &self.symbols);
        }
        self.form.draw_ring(sheet);
        self.draw_over(sheet);
        let bottom = self.size.1 - FOOT + NOTICE_LOW;
        self.notice.draw(sheet, (left, breadth, bottom));
    }

    fn step(&mut self, elapsed: f32) {
        for leaf in self.leaf.iter_mut().chain(&mut self.leaving) {
            leaf.step(elapsed);
        }
        let peeking = self.peek.is_some();
        self.leaving.take_if(|leaf| leaf.left() && !peeking);
        for spring in [
            &mut self.query_shown,
            &mut self.wide,
            &mut self.seek,
            &mut self.caret,
            &mut self.facts.shown,
            &mut self.void,
            &mut self.view,
            &mut self.star,
            &mut self.awake,
            &mut self.turned,
        ] {
            spring.step(elapsed);
        }
        for spring in &mut self.chosen_order {
            spring.step(elapsed);
        }
        for crumb in self.crumbs.iter_mut().chain(&mut self.old_crumbs) {
            crumb.step(elapsed);
        }
        self.old_crumbs.retain(|crumb| !crumb.gone());
        self.details.step(elapsed);
        let still = self.leaf.as_ref().is_none_or(Leaf::rests);
        let (target, seconds) = if still {
            (0.0, BAR_SECONDS.1)
        } else {
            (1.0, BAR_SECONDS.0)
        };
        self.bar.head_to(target, seconds);
        self.bar.step(elapsed);
        self.notice.step(elapsed);
        self.changes.step(elapsed);
        self.guests.step(elapsed);
        if let Some(pick) = &mut self.pick {
            pick.ready.step(elapsed);
        }
        self.form.step(elapsed);
        if let Some(peek) = &mut self.peek {
            peek.step(elapsed);
            if peek.closed() {
                self.peek = None;
                self.details.lent = false;
                self.hover();
            }
        }
        if !still {
            self.hover();
        }
    }

    fn settled(&self) -> bool {
        let springs = [
            &self.query_shown,
            &self.wide,
            &self.seek,
            &self.caret,
            &self.facts.shown,
            &self.void,
            &self.view,
            &self.star,
            &self.awake,
            &self.turned,
        ];
        let springs = springs.into_iter().chain(&self.chosen_order);
        springs.into_iter().all(Spring::settled)
            && self.bar.value == 0.0
            && self.crumbs.iter().all(Crumb::settled)
            && self.old_crumbs.is_empty()
            && self.details.settled()
            && self.leaf.as_ref().is_none_or(Leaf::settled)
            && self.leaving.is_none()
            && self.peek.as_ref().is_none_or(Peek::settled)
            && self.notice.settled()
            && self.changes.settled()
            && self.guests.settled()
            && self.pick.as_ref().is_none_or(|pick| pick.ready.settled())
            && self.form.settled()
    }

    fn closed(&self) -> bool {
        self.closed
    }

    fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
        self.stale = true;
    }

    fn settings_changed(&mut self) {
        self.stale = true;
    }

    fn style_changed(&mut self) {
        if let Some(leaf) = &mut self.leaf {
            leaf.forget_labels();
        }
        self.stale = true;
    }

    fn activate(&mut self, active: bool) {
        self.awake.set_target(f32::from(active));
        if active {
            let rooms = rooms();
            if rooms != self.rooms && !self.rooms.is_empty() {
                self.rooms = rooms;
                self.stale = true;
                let here = self
                    .leaf
                    .as_ref()
                    .map(|leaf| self.nearest_room(&leaf.folder));
                self.star.set_target(here.unwrap_or(0.0));
            }
        }
    }

    fn point(&mut self, at: Option<Point>) {
        self.pointer = at;
        let covered = self.peeking() || self.changes.covers();
        self.point_for_changes();
        let [left, top, ..] = self.stage();
        let banding = self.leaf.as_mut().zip(at).is_some_and(|(leaf, (x, y))| {
            leaf.drag_band((x - left, y - top));
            leaf.has_band()
        });
        self.form.point(at.filter(|_| !covered && !banding));
        self.hover();
    }

    fn hold(&mut self, held: Held) {
        self.held = held;
        self.aim_guest();
    }

    fn press(&mut self, at: Point) {
        self.notice.hush();
        self.stop_seeking();
        if self.press_for_changes(at) {
            return;
        }
        if let Some(peek) = self.peek.as_mut().filter(|peek| peek.is_open()) {
            if !peek.holds(at) {
                peek.close();
            }
            return;
        }
        if let Some((spot, value)) = self.form.press(at) {
            self.act(spot, value);
            return;
        }
        let at = self.on_stage(at);
        let Held { control, shift } = self.held;
        if let Some((leaf, at)) = self.leaf.as_mut().zip(at) {
            leaf.press_band(at, control || shift);
            let many = leaf.sum().count > 1;
            self.guests.pressed = None;
            match leaf.under(at) {
                Some(item) if shift => leaf.reach(item, control),
                Some(item) if leaf.items[item].picked && (control || many) => {
                    let name = leaf.items[item].entry.name.clone();
                    self.guests.pressed = Some((name, control));
                }
                Some(item) if control => leaf.toggle(item),
                None if control || shift => {}
                item => leaf.choose(item, false),
            }
            self.changes.forget();
        }
    }

    fn press_other(&mut self, at: Point) {
        self.notice.hush();
        if self.press_for_changes(at) || self.peek.is_some() {
            return;
        }
        let inside = self.on_stage(at);
        if let Some((leaf, inside)) = self.leaf.as_mut().zip(inside) {
            match leaf.under(inside) {
                Some(item) if leaf.items[item].picked => leaf.lead(Some(item)),
                item => leaf.choose(item, false),
            }
            self.form.leave();
            self.open_menu(Some(at));
        }
    }

    fn press_twice(&mut self, at: Point) {
        let free = self.peek.is_none()
            && self.held == Held::default()
            && !self.changes.covers()
            && !self.changes.names_at(at);
        let at = self.on_stage(at).filter(|_| free);
        let item = self
            .leaf
            .as_ref()
            .zip(at)
            .and_then(|(leaf, at)| leaf.under(at));
        if let Some(item) = item {
            self.open(item);
        }
    }

    fn release(&mut self) {
        self.release_for_changes();
        let pressed = self.guests.pressed.take();
        if let Some(leaf) = &mut self.leaf {
            let pressed = pressed.filter(|_| !leaf.has_band());
            if let Some((name, control)) = pressed
                && let Some(item) = leaf.find(&name)
            {
                if control {
                    leaf.toggle(item);
                } else {
                    leaf.choose(Some(item), false);
                }
            }
            leaf.drop_band();
        }
        self.form.release();
        self.form.leave();
        self.hover();
    }

    fn scroll(&mut self, turn: Turn) {
        if self.peek.is_some() || self.changes.covers() {
            return;
        }
        if let Some(leaf) = &mut self.leaf {
            leaf.scroll.turn(turn);
        }
    }

    fn key(&mut self, key: Key) {
        self.notice.hush();
        if self.key_for_changes(key) {
            return;
        }
        let focus = self.form.focus();
        match key {
            Key::Back => self.go(false),
            Key::Forward => self.go(true),
            Key::Above => self.above(),
            Key::Control(letter) => self.command(letter),
            Key::Delete => self.perform(Act::Discard),
            Key::Rename => self.perform(Act::Rename),
            Key::Menu => self.open_menu(None),
            Key::Next | Key::Previous => {
                self.form.advance(key == Key::Next, |_| true);
            }
            Key::Close if focus.is_some() => self.form.leave(),
            Key::Press | Key::Space if focus.is_some() => {
                if let Some((spot, value)) = self.form.push() {
                    self.act(spot, value);
                }
            }
            Key::Up | Key::Down | Key::Left | Key::Right if focus.is_some() => {
                if let Some(next) = self.form.toward(key) {
                    self.form.focus_on(next);
                }
            }
            Key::Close => {
                if self.peeking() {
                    self.peek();
                } else if self.seeking || !self.query.is_empty() {
                    self.search(String::new());
                    self.stop_seeking();
                } else if self.pick.is_some() {
                    self.closed = true;
                } else if let Some(leaf) = &mut self.leaf {
                    leaf.choose(None, false);
                }
            }
            Key::Press => self.open_picked(),
            Key::Space if self.typing && !self.query.is_empty() => self.write(' '),
            Key::Space if self.seeking => {}
            Key::Space => self.peek(),
            Key::Letter(letter) => self.write(letter),
            Key::Erase if self.query.is_empty() => {
                if !self.typing && !self.seeking {
                    self.above();
                }
            }
            Key::Erase => {
                let mut query = self.query.clone();
                query.pop();
                self.typing = true;
                self.search(query);
            }
            _ => self.walk(key),
        }
    }

    fn key_released(&mut self) {
        if self.query.is_empty() && self.typing {
            self.typing = false;
            self.stale = true;
        }
    }

    fn woken(&mut self) {
        while let Some(told) = self.scout.news() {
            self.hear(told);
        }
        self.hear_hands();
        self.hear_pictures();
    }

    fn screens_changed(&mut self, screens: &[Screen]) {
        self.screen = wallpaper::size_for(screens.iter().map(|screen| screen.area));
    }

    fn errand(&mut self) -> Option<Errand> {
        let report = |changes: &mut Changes| changes.report.take().map(Errand::Tell);
        let errand = self.changes.errand.take();
        errand.or_else(|| report(&mut self.changes))
    }

    fn paste(&mut self, piece: Option<Piece>) {
        self.take_paste(piece);
    }

    fn grab(&mut self) -> Option<Grab> {
        self.guests.grab.take()
    }

    fn welcomes(&self) -> bool {
        self.pick.is_none()
    }

    fn visited(&mut self, visit: Option<Visit>) {
        self.guest_at(visit);
    }

    fn unpacked(&mut self, load: Option<Load>) {
        self.open_bags(load);
    }

    fn wish(&self) -> Option<Wish> {
        self.wish_for_guest()
    }

    fn receive(&mut self, way: Way) {
        self.take_in(way);
    }
}

impl Index {
    fn write(&mut self, letter: char) {
        if self.peeking() {
            return;
        }
        self.form.leave();
        self.typing = true;
        let query = format!("{}{letter}", self.query);
        self.search(query);
    }

    fn draw_void(&self, sheet: &mut Sheet, [x, y, width, height]: Frame) {
        let shown = self.void.value.clamp(0.0, 1.0);
        if shown > 0.0 {
            let theme = theme();
            let middle = (x + width / 2.0, y + height / 2.0 - 10.0);
            let star = crate::canvas::star((middle.0, middle.1 - 26.0), 15.0, 0.0);
            sheet.path(star, Some(1.5), theme.accent, 0.8 * shown);
            let look = style(14.0, Weight::MEDIUM, theme.muted, Align::Center);
            let room = (width - EDGE * 2.0).max(1.0);
            let at = (middle.0, middle.1 + 14.0);
            sheet.text_within(&self.void_words, at, look, room, shown);
        }
    }

    fn draw_scroll(&self, sheet: &mut Sheet, [x, y, width, height]: Frame) {
        let bar = self.leaf.as_ref().and_then(|leaf| leaf.scroll.bar());
        if let Some((start, share)) = bar {
            let frame = [
                x + width - BAR_WIDTH - 5.0,
                y + height * start,
                BAR_WIDTH,
                height * share,
            ];
            let shown = 0.3 * self.bar.value;
            sheet.panel(frame, BAR_WIDTH / 2.0, theme().text, shown);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::Arc,
        time::{Duration, Instant},
    };

    use super::*;
    use crate::{desk::Desk, widgets::Icon};

    struct House {
        desk: Desk<Index>,
        home: PathBuf,
    }

    impl House {
        fn new(name: &str) -> Self {
            let name = format!("euphony-index-{name}-{}", std::process::id());
            let home = env::temp_dir().join(name);
            for folder in ["inside/deeper/deepest", "music", "pictures"] {
                fs::create_dir_all(home.join(folder)).unwrap();
            }
            for name in [
                "apple.txt",
                "berry.txt",
                "page 2.md",
                "page 10.md",
                ".hidden",
            ] {
                fs::write(home.join(name), name).unwrap();
            }
            for number in 0..80 {
                fs::write(home.join(format!("inside/{number}.txt")), "").unwrap();
            }
            let room = |name: &str, icon| Room {
                name: name.into(),
                path: home.join(name),
                icon,
            };
            let rooms = vec![
                Room {
                    name: "Start".into(),
                    path: home.clone(),
                    icon: Icon::Home,
                },
                room("music", Icon::Note),
                room("pictures", Icon::Picture),
            ];
            let start = Some(home.clone());
            let file = Some(home.join(".looks/index"));
            let index = Index::with(
                Arc::new(|| {}),
                start,
                file,
                rooms,
                Trash::new(home.join(".Trash")),
            );
            let mut house = Self {
                desk: Desk::new(index),
                home,
            };
            house.desk.resize((1080, 660));
            house.reaches("");
            house
        }

        fn until(&mut self, reached: impl Fn(&Index) -> bool) {
            let begun = Instant::now();
            while !reached(&self.desk.app) {
                assert!(begun.elapsed() < Duration::from_secs(5), "never happened");
                std::thread::sleep(Duration::from_millis(1));
                self.desk.app.woken();
                self.desk.frame();
            }
            self.desk.rest();
        }

        fn reaches(&mut self, name: &str) {
            let folder = self.home.join(name);
            self.until(|index| {
                let leaf = index.leaf.as_ref();
                leaf.is_some_and(|leaf| leaf.folder.components().eq(folder.components()))
            });
        }

        fn leaf(&self) -> &Leaf {
            self.desk.app.leaf.as_ref().unwrap()
        }

        fn names(&self) -> Vec<String> {
            let leaf = self.leaf();
            let mut shown: Vec<(usize, String)> = leaf
                .items
                .iter()
                .filter_map(|item| Some((item.slot()?, item.entry.words().into_owned())))
                .collect();
            shown.sort();
            shown.into_iter().map(|(_, name)| name).collect()
        }

        fn chosen(&self) -> Option<String> {
            let leaf = self.leaf();
            let name = |item: usize| leaf.items[item].entry.words().into_owned();
            leaf.chosen.map(name)
        }

        fn keys(&mut self, keys: &[Key]) {
            self.desk.keys(keys);
        }

        fn write(&mut self, words: &str) {
            let keys: Vec<Key> = words.chars().map(Key::Letter).collect();
            self.desk.keys(&keys);
        }

        fn at(&self, name: &str) -> Point {
            let leaf = self.leaf();
            let item = leaf.find(name.as_ref()).unwrap();
            let [x, y, width, height] = leaf.icon_of(item).unwrap();
            let [left, top, ..] = self.desk.app.stage();
            (left + x + width / 2.0, top + y + height / 2.0)
        }

        fn press_twice(&mut self, name: &str) {
            let at = self.at(name);
            self.desk.click(at);
            self.desk.app.press_twice(at);
            self.desk.rest();
        }
    }

    impl Drop for House {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.home);
        }
    }

    impl House {
        fn drag(&mut self, name: &str) -> Option<Load> {
            let from = self.at(name);
            self.desk.app.point(Some(from));
            self.desk.app.press(from);
            self.desk.show();
            self.desk.app.point(Some((from.0 + 9.0, from.1 + 9.0)));
            self.desk.show();
            let grab = self.desk.app.grab();
            self.desk.app.release();
            self.desk.app.point(None);
            self.desk.rest();
            Load::read(&grab?.pieces[0])
        }

        fn hover_with(&mut self, load: &Load, at: Point, own: bool) -> Option<Wish> {
            let visit = Visit {
                at,
                own,
                moves: true,
            };
            self.desk.app.visited(Some(visit));
            self.desk.app.unpacked(Some(load.clone()));
            self.desk.rest();
            self.desk.app.wish()
        }

        fn drop(&mut self, way: Way) {
            self.desk.app.receive(way);
            self.desk.app.visited(None);
        }

        fn room(&self, room: usize) -> Point {
            let [x, y, width, height] = self.desk.app.form.frame(Spot::Room(room)).unwrap();
            (x + width / 2.0, y + height / 2.0)
        }

        fn soon(&mut self, name: &str, there: bool) {
            let path = self.home.join(name);
            self.until(|_| path.exists() == there);
        }
    }

    #[test]
    fn what_is_chosen_is_carried_together() {
        let mut house = House::new("carry");
        let (one, two) = (house.at("apple.txt"), house.at("berry.txt"));
        house.desk.click(one);
        house.desk.app.hold(Held {
            control: true,
            shift: false,
        });
        house.desk.click(two);
        house.desk.app.hold(Held::default());
        let load = house.drag("apple.txt").unwrap();
        let names = ["apple.txt", "berry.txt"].map(|name| house.home.join(name));
        assert_eq!(load.paths, names);
        assert_eq!(house.leaf().picked().len(), 2);
        house.desk.click(one);
        assert_eq!(house.leaf().picked().len(), 1);
        let load = house.drag("page 2.md").unwrap();
        assert_eq!(load.paths, [house.home.join("page 2.md")]);
        assert_eq!(house.chosen().as_deref(), Some("page 2.md"));

        let [left, top, ..] = house.desk.app.stage();
        let bare = (left + 2.0, top + 2.0);
        house.desk.app.point(Some(bare));
        house.desk.app.press(bare);
        house.desk.app.point(Some((bare.0 + 60.0, bare.1 + 60.0)));
        house.desk.show();
        assert!(house.desk.app.grab().is_none());
        house.desk.app.release();
    }

    #[test]
    fn carried_files_land_where_they_are_dropped() {
        let mut house = House::new("land");
        let load = house.drag("apple.txt").unwrap();
        let inside = house.at("inside");
        assert_eq!(
            house.hover_with(&load, inside, true),
            Some(Wish::open(Way::Move))
        );
        assert_eq!(
            house.hover_with(&load, inside, false),
            Some(Wish::open(Way::Copy))
        );
        house.drop(Way::Copy);
        house.soon("inside/apple.txt", true);
        assert!(house.has("apple.txt"));

        let room = house.room(1);
        house.hover_with(&load, room, true);
        house.drop(Way::Move);
        house.soon("music/apple.txt", true);
        assert!(!house.has("apple.txt"));
        house.keys(&[Key::Control('z')]);
        house.soon("apple.txt", true);
        assert!(!house.has("music/apple.txt"));

        assert!(house.hover_with(&load, room, true).is_some());
        house.desk.app.visited(None);
        house.desk.rest();
        assert_eq!(house.desk.app.wish(), None);
        assert!(house.has("apple.txt"));
    }

    #[test]
    fn a_drop_that_makes_no_sense_is_refused() {
        let mut house = House::new("refuse");
        let folder = house.drag("inside").unwrap();
        let inside = house.at("inside");
        assert_eq!(house.hover_with(&folder, inside, true), None);
        let [left, top, width, height] = house.desk.app.stage();
        let bare = (left + width - 8.0, top + height - 8.0);
        assert_eq!(house.hover_with(&folder, bare, true), None);
        house.desk.app.hold(Held {
            control: true,
            shift: false,
        });
        assert_eq!(house.desk.app.wish(), Some(Wish::firm(Way::Copy)));
        house.desk.app.hold(Held::default());
        assert_eq!(house.desk.app.wish(), None);
        assert_eq!(house.hover_with(&folder, (left + 20.0, 8.0), true), None);

        house.desk.app.visited(Some(Visit {
            at: inside,
            own: false,
            moves: true,
        }));
        assert_eq!(house.desk.app.wish(), None);
        house.desk.app.visited(None);
        house.desk.app.visited(Some(Visit {
            at: inside,
            own: false,
            moves: true,
        }));
        assert_eq!(house.desk.app.wish(), Some(Wish::open(Way::Copy)));
        house.desk.app.unpacked(None);
        assert_eq!(house.desk.app.wish(), None);
        house.drop(Way::Copy);
        house.desk.rest();
        assert!(house.has("inside/deeper"));
    }

    #[test]
    fn another_drive_copies_and_trash_only_takes_what_may_leave() {
        let mut house = House::new("drives");
        let trash = house.home.join(".Trash/files");
        fs::create_dir_all(&trash).unwrap();
        let far = Path::new("/dev/shm").join(house.home.file_name().unwrap());
        let load = Load {
            paths: vec![far.clone()],
            cut: false,
        };
        let inside = house.at("inside");
        assert_eq!(
            house.hover_with(&load, inside, true),
            Some(Wish::open(Way::Copy))
        );
        house.desk.app.rooms.push(Room::new(trash, Icon::Trash));
        house.desk.app.stale = true;
        house.desk.rest();
        let bin = house.room(3);
        let load = house.drag("berry.txt").unwrap();
        house.desk.app.visited(Some(Visit {
            at: bin,
            own: true,
            moves: false,
        }));
        house.desk.app.unpacked(Some(load.clone()));
        assert_eq!(house.desk.app.wish(), None);
        assert_eq!(
            house.hover_with(&load, bin, true),
            Some(Wish::firm(Way::Move))
        );
        house.drop(Way::Move);
        house.soon(".Trash/files/berry.txt", true);
        assert!(house.has(".Trash/info/berry.txt.trashinfo"));
        assert!(!house.has("berry.txt"));
    }

    #[test]
    fn carrying_near_an_edge_scrolls_until_the_end() {
        let mut house = House::new("edge");
        house.keys(&[Key::Down, Key::Press]);
        house.reaches("inside");
        let load = Load {
            paths: vec![house.home.join("apple.txt")],
            cut: false,
        };
        let [left, top, _, height] = house.desk.app.stage();
        let low = (left + 40.0, top + height - 4.0);
        house.desk.app.visited(Some(Visit {
            at: low,
            own: true,
            moves: true,
        }));
        house.desk.app.unpacked(Some(load.clone()));
        assert!(!house.desk.app.settled());
        for _ in 0..60 {
            house.desk.frame();
        }
        let near = house.leaf().scroll.offset();
        assert!(near > 100.0);
        let run = |house: &mut House| {
            for _ in 0..900 {
                house.desk.frame();
            }
            assert!(house.desk.app.settled());
            house.leaf().scroll.offset()
        };
        let far = run(&mut house);
        assert!(far > near && house.leaf().scroll.at_end());
        house.hover_with(&load, low, true);
        assert_eq!(house.leaf().scroll.offset(), far);
        house.desk.app.visited(Some(Visit {
            at: (low.0, top + 4.0),
            own: true,
            moves: true,
        }));
        assert_eq!(run(&mut house), 0.0);
    }

    #[test]
    fn walking_through_folders_with_the_keyboard_alone() {
        let mut house = House::new("keys");
        let all = [
            "inside",
            "music",
            "pictures",
            "apple.txt",
            "berry.txt",
            "page 2.md",
            "page 10.md",
        ];
        assert_eq!(house.names(), all);
        assert_eq!(house.chosen(), None);
        house.keys(&[Key::Down]);
        assert_eq!(house.chosen().as_deref(), Some("inside"));
        house.keys(&[Key::Press]);
        house.reaches("inside");
        assert_eq!(house.names()[..3], ["deeper", "0.txt", "1.txt"]);
        house.keys(&[Key::Last]);
        assert_eq!(house.chosen().as_deref(), Some("79.txt"));
        let far = house.leaf().scroll.offset();
        assert!(far > 0.0);

        house.keys(&[Key::Erase]);
        house.reaches("");
        assert_eq!(house.chosen().as_deref(), Some("inside"));
        house.keys(&[Key::Back]);
        house.reaches("inside");
        assert_eq!(house.leaf().scroll.offset(), far);
        assert_eq!(house.chosen().as_deref(), Some("79.txt"));
        house.keys(&[Key::Forward]);
        house.reaches("");
        house.keys(&[Key::Forward]);
        house.reaches("");
        house.keys(&[Key::Close]);
        assert_eq!(house.chosen(), None);
        assert!(!house.desk.app.closed());
    }

    #[test]
    fn typing_keeps_what_fits_and_escape_brings_the_rest_back() {
        let mut house = House::new("typing");
        house.write("PAGE");
        assert_eq!(house.names(), ["page 2.md", "page 10.md"]);
        assert_eq!(house.chosen().as_deref(), Some("page 2.md"));
        house.keys(&[Key::Space, Key::Letter('1')]);
        assert_eq!(house.names(), ["page 10.md"]);
        assert!(house.desk.app.facts.now.starts_with("10 bytes, Today, "));
        house.write("zzz");
        assert!(house.names().is_empty());
        assert_eq!(house.chosen(), None);
        assert_eq!(house.desk.app.facts.now, "0 of 7");
        assert_eq!(house.desk.app.void.value, 1.0);
        house.keys(&[Key::Press, Key::Close]);
        assert_eq!(house.names().len(), 7);
        assert_eq!(house.desk.app.void.value, 0.0);

        house.write("ab");
        house.keys(&[Key::Erase, Key::Erase, Key::Erase, Key::Erase]);
        assert_eq!(house.leaf().folder, house.home);
        assert_eq!(house.names().len(), 7);
        house.desk.app.key_released();
        house.keys(&[Key::Erase]);
        let above = house.home.parent().unwrap().to_owned();
        house.until(|index| index.leaf.as_ref().is_some_and(|leaf| leaf.folder == above));
    }

    #[test]
    fn the_mouse_opens_folders_and_the_side_list_follows() {
        let mut house = House::new("mouse");
        assert_eq!(house.desk.app.star.value, 0.0);
        house.press_twice("music");
        house.reaches("music");
        assert_eq!(house.desk.app.star.value, 1.0);
        assert_eq!(house.desk.app.void_words, "Nothing here");
        let crumbs = &house.desk.app.crumbs;
        assert_eq!(crumbs.last().unwrap().name, "music");
        let [x, y, width, height] = crumbs[crumbs.len() - 2].frame;
        house.desk.click((x + width / 2.0, y + height / 2.0));
        house.reaches("");
        assert_eq!(house.chosen().as_deref(), Some("music"));
        let [x, y, width, height] = house.desk.app.form.frame(Spot::Room(2)).unwrap();
        house.desk.click((x + width / 2.0, y + height / 2.0));
        house.reaches("pictures");
        assert_eq!(house.desk.app.star.value, 2.0);
        let [x, y, width, height] = house.desk.app.form.frame(Spot::Back).unwrap();
        house.desk.click((x + width / 2.0, y + height / 2.0));
        house.reaches("");
        let empty = {
            let [x, y, width, height] = house.desk.app.stage();
            (x + width - 30.0, y + height - 10.0)
        };
        house.desk.click(empty);
        assert_eq!(house.chosen(), None);
    }

    #[test]
    fn a_look_is_kept_and_every_order_can_be_turned() {
        let mut house = House::new("look");
        fs::write(house.home.join("apple.txt"), "x".repeat(5000)).unwrap();
        house.until(|index| {
            let leaf = index.leaf.as_ref().unwrap();
            let apple = leaf.find("apple.txt".as_ref()).unwrap();
            leaf.items[apple].entry.size == 5000
        });
        house.keys(&[Key::Control('2'), Key::Control('h')]);
        assert!(house.names().contains(&".hidden".to_owned()));
        for last in [".hidden", "apple.txt"] {
            let [x, y, width, height] = house.desk.app.form.frame(Spot::Order(2)).unwrap();
            house.desk.click((x + width / 2.0, y + height / 2.0));
            assert_eq!(house.names().last().unwrap(), last);
        }
        let kept = Look::read(&house.home.join(".looks/index"));
        let expected = Look {
            list: true,
            hidden: true,
            details: true,
            sorting: Sorting {
                order: Order::Size,
                reversed: true,
            },
        };
        assert_eq!(kept, expected);
        house.keys(&[Key::Control('1')]);
        assert!(!Look::read(&house.home.join(".looks/index")).list);
    }

    #[test]
    fn a_folder_that_vanishes_leads_to_the_nearest_one_left() {
        let mut house = House::new("vanish");
        let deepest = house.home.join("inside/deeper/deepest");
        house.desk.app.visit(deepest);
        house.reaches("inside/deeper/deepest");
        fs::remove_dir_all(house.home.join("inside/deeper")).unwrap();
        house.reaches("inside");
        assert_eq!(house.desk.app.notice.read().0, "deepest is gone");
        house.desk.app.visit(house.home.join("nowhere"));
        house.until(|index| index.going.is_none());
        let words = "Cannot open nowhere: it is gone";
        assert_eq!(house.desk.app.notice.read(), (words, 1.0));
        assert!(house.leaf().folder.ends_with("inside"));
    }

    #[test]
    fn reading_a_folder_again_never_takes_a_click_away() {
        let mut house = House::new("again");
        house.desk.app.leaf.as_mut().unwrap().free = None;
        house.desk.keys(&[Key::Control('r')]);
        house.until(|index| index.leaf.as_ref().is_some_and(|leaf| leaf.free.is_some()));
        assert!(house.leaf().folder.ends_with(house.home.clone()));
        let music = house.home.join("music");
        house.desk.app.visit(music);
        house.desk.app.key(Key::Control('r'));
        house.reaches("music");
        assert!(!house.desk.app.closed());
        house.desk.keys(&[Key::Control('w')]);
        assert!(house.desk.app.closed());
    }

    #[test]
    fn a_glance_opens_from_the_icon_and_goes_back_into_it() {
        let mut house = House::new("glance");
        house.keys(&[Key::Space]);
        assert!(house.desk.app.peek.is_none());
        let at = house.at("apple.txt");
        house.desk.click(at);
        house.desk.app.key(Key::Space);
        let peek = house.desk.app.peek.as_ref().unwrap();
        assert!(peek.holds(at) && peek.is_open());
        house.desk.rest();
        house.keys(&[Key::Right]);
        let peek = house.desk.app.peek.as_ref().unwrap();
        assert_eq!(peek.name, "berry.txt");
        house.write("a");
        assert!(house.desk.app.query.is_empty());
        house.keys(&[Key::Space]);
        assert!(house.desk.app.peek.is_none());
        house.keys(&[Key::First, Key::Space, Key::Press]);
        house.reaches("inside");
        assert!(house.desk.app.peek.is_none());
    }

    #[test]
    fn nothing_moves_when_nothing_happens() {
        let mut house = House::new("still");
        assert!(house.desk.app.settled());
        fs::write(house.home.join("new.txt"), "").unwrap();
        house.until(|index| {
            let leaf = index.leaf.as_ref().unwrap();
            leaf.find("new.txt".as_ref()).is_some()
        });
        assert_eq!(house.names()[5], "new.txt");
        house.keys(&[Key::Last]);
        fs::remove_file(house.home.join("page 10.md")).unwrap();
        house.until(|index| {
            let leaf = index.leaf.as_ref().unwrap();
            leaf.find("page 10.md".as_ref()).is_none()
        });
        assert_eq!(house.chosen(), None);
        assert_eq!(house.leaf().items.len(), 8);
        assert!(house.desk.app.settled());
    }

    impl House {
        fn finds(&mut self, name: &str) {
            self.until(|index| {
                let leaf = index.leaf.as_ref().unwrap();
                leaf.find(name.as_ref())
                    .is_some_and(|item| leaf.shows(item))
            });
        }

        fn loses(&mut self, name: &str) {
            self.until(|index| {
                let leaf = index.leaf.as_ref().unwrap();
                leaf.find(name.as_ref()).is_none()
            });
        }

        fn choose(&mut self, name: &str) {
            let at = self.at(name);
            self.desk.click(at);
        }

        fn says(&mut self, words: &str) {
            self.until(|index| index.notice.read().0 == words);
        }

        fn carry(&mut self) {
            let Some(Errand::Offer(pieces)) = self.desk.app.errand() else {
                panic!("nothing was copied")
            };
            self.desk.app.key(Key::Control('v'));
            let Some(Errand::Fetch(kinds)) = self.desk.app.errand() else {
                panic!("nothing is pasted")
            };
            let piece = pieces.into_iter().find(|(kind, _)| kinds.contains(kind));
            self.desk.app.paste(piece);
        }

        fn has(&self, name: &str) -> bool {
            self.home.join(name).exists()
        }
    }

    impl House {
        fn click_on(&mut self, spot: Spot) {
            let [x, y, width, height] = self.desk.app.form.frame(spot).unwrap();
            self.desk.click((x + width / 2.0, y + height / 2.0));
        }

        fn told(&self, row: &str) -> Option<&str> {
            let (_, rows) = self.desk.app.details.read();
            let known = |(name, value, _): (&str, _, f32)| (name == row).then_some(value);
            rows.into_iter().find_map(known)
        }

        fn tells(&mut self, title: &str, row: &str, value: &str) {
            self.until(|index| {
                let (name, rows) = index.details.read();
                name == title && rows.contains(&(row, value, 1.0))
            });
        }
    }

    #[test]
    fn the_details_tell_about_what_is_chosen() {
        let mut house = House::new("details");
        let own = name_of(&house.home);
        house.tells(&own, "Access", "Read and write");
        assert_eq!(house.told("Items"), Some("7"));
        assert!(house.told("Free space").is_some());
        house.choose("apple.txt");
        house.tells("apple.txt", "Access", "Read and write");
        assert_eq!(house.told("Kind"), Some("Plain text document"));
        assert_eq!(house.told("Size"), Some("9 bytes"));
        assert!(house.told("Created").unwrap().starts_with("Today, "));
        assert_eq!(
            (house.told("Items"), house.told("Free space")),
            (None, None)
        );
        house.choose("inside");
        house.tells("inside", "Items", "81");
        house.keys(&[Key::Control('a')]);
        house.tells("7 items", "Files", "4");
        assert_eq!(house.told("Folders"), Some("3"));

        house.choose("berry.txt");
        house.tells("berry.txt", "Kind", "Plain text document");
        house.click_on(Spot::Deed(1));
        house.write("cherry");
        house.keys(&[Key::Press]);
        house.finds("cherry.txt");
        house.tells("cherry.txt", "Size", "9 bytes");
        house.click_on(Spot::Grow);
        assert!(house.desk.app.peeking());
        house.keys(&[Key::Close]);
        house.click_on(Spot::Shut);
        assert!(!Look::read(&house.home.join(".looks/index")).details);
        let [_, _, width, _] = house.desk.app.stage();
        assert_eq!(house.desk.app.breadth().1, width);
        house.keys(&[Key::Control('i')]);
        house.tells("cherry.txt", "Size", "9 bytes");
    }

    #[test]
    fn what_two_files_share_stays_still_between_them() {
        let mut house = House::new("steady");
        house.choose("apple.txt");
        house.tells("apple.txt", "Size", "9 bytes");
        house.desk.app.key(Key::Right);
        let mut hidden = false;
        for _ in 0..100 {
            house.desk.frame();
            let (_, rows) = house.desk.app.details.read();
            assert!(rows.contains(&("Kind", "Plain text document", 1.0)));
            assert!(rows.contains(&("Size", "9 bytes", 1.0)));
            hidden |= house.desk.app.details.read().0 == "berry.txt";
        }
        assert!(hidden);
        house.tells("berry.txt", "Size", "9 bytes");
    }

    #[test]
    fn empty_rows_carry_no_stripes() {
        let mut house = House::new("stripes");
        house.keys(&[Key::Control('2')]);
        assert_eq!(house.desk.app.leaf.as_ref().unwrap().striped(), 7.0);
        house.keys(&[Key::Letter('a'), Key::Letter('p')]);
        let shown = house.desk.app.leaf.as_ref().unwrap();
        assert_eq!(shown.striped(), shown.count() as f32);
        assert!(shown.count() < 7);
    }

    #[test]
    fn a_narrow_window_leaves_the_details_out() {
        let mut house = House::new("narrow");
        house.choose("apple.txt");
        house.desk.resize((700, 660));
        house.desk.rest();
        assert_eq!(house.desk.app.details.across(), 0.0);
        let menu = house.desk.app.acts();
        assert!(menu.iter().all(|row| row.id != change::Act::Details));
        house.keys(&[Key::Control('i')]);
        house.says("Details need a wider window");
        house.desk.resize((1080, 660));
        house.desk.rest();
        house.tells("apple.txt", "Size", "9 bytes");
    }

    #[test]
    fn the_search_box_can_be_clicked_emptied_and_left() {
        let mut house = House::new("search");
        house.click_on(Spot::Search);
        assert_eq!(house.desk.app.caret.value, 1.0);
        house.write("page");
        assert_eq!(house.names(), ["page 2.md", "page 10.md"]);
        house.click_on(Spot::Clear);
        assert_eq!(house.names().len(), 7);
        assert!(house.desk.app.seeking);
        house.write("berry");
        house.keys(&[Key::Close]);
        assert_eq!(house.names().len(), 7);
        house.keys(&[Key::Close, Key::Control('f')]);
        assert!(house.desk.app.seeking);
        house.keys(&[Key::Right]);
        assert!(!house.desk.app.seeking);
        assert_eq!(house.desk.app.caret.value, 0.0);

        house.desk.resize((520, 660));
        house.desk.rest();
        let wide = |house: &House| house.desk.app.form.frame(Spot::Search).unwrap()[2];
        let small = wide(&house);
        house.click_on(Spot::Search);
        assert!(wide(&house) > small * 3.0);
        house.keys(&[Key::Close]);
        assert_eq!(wide(&house), small);
    }

    #[test]
    fn the_way_here_only_changes_where_it_differs() {
        let mut house = House::new("crumbs");
        let frames = |house: &House| -> Vec<(String, f32)> {
            let crumbs = house.desk.app.crumbs.iter();
            crumbs
                .map(|crumb| (crumb.name.clone(), crumb.frame[0]))
                .collect()
        };
        house.desk.resize((1700, 660));
        house.desk.rest();
        let start = frames(&house);
        house.press_twice("inside");
        house.reaches("inside");
        let deeper = frames(&house);
        assert_eq!(deeper[..start.len()], start);
        assert_eq!(deeper.last().unwrap().0, "inside");
        house.keys(&[Key::Above]);
        house.reaches("");
        assert_eq!(frames(&house), start);
        assert!(house.desk.app.old_crumbs.is_empty());
        for width in [1080, 800, 480] {
            house.desk.resize((width, 660));
            house.desk.rest();
            let last = house.desk.app.crumbs.last().unwrap();
            assert_eq!(last.folder, house.home);
            let [left, _, width, _] = house.desk.app.stage();
            assert!(last.frame[0] + last.frame[2] < left + width);
        }
    }

    #[test]
    fn a_new_folder_waits_for_its_name() {
        let mut house = House::new("create");
        house.keys(&[Key::Control('N')]);
        house.finds("New Folder");
        assert_eq!(house.chosen().as_deref(), Some("New Folder"));
        house.write("poe/ms");
        house.keys(&[Key::Space, Key::Letter('1'), Key::Press]);
        house.finds("poems 1");
        assert!(house.has("poems 1") && !house.has("New Folder"));
        assert_eq!(house.chosen().as_deref(), Some("poems 1"));
        assert_eq!(house.leaf().items.len(), 9);
        house.keys(&[Key::Control('z')]);
        house.finds("New Folder");
        house.keys(&[Key::Control('z')]);
        house.loses("New Folder");
        assert!(!house.has("New Folder"));
        assert_eq!(house.desk.app.notice.read().0, "The new folder is undone");
    }

    #[test]
    fn a_new_file_waits_for_its_name_too() {
        let mut house = House::new("write");
        house.keys(&[Key::Control('F')]);
        house.finds("New File.txt");
        house.write("poem");
        house.keys(&[Key::Press]);
        house.finds("poem.txt");
        assert!(house.has("poem.txt") && !house.has("New File.txt"));
        house.keys(&[Key::Control('z')]);
        house.finds("New File.txt");
        house.keys(&[Key::Control('z')]);
        house.loses("New File.txt");
        assert!(!house.has("poem.txt") && !house.has("New File.txt"));
        assert_eq!(house.desk.app.notice.read().0, "The new file is undone");
    }

    #[test]
    fn a_name_that_is_taken_is_refused_and_escape_changes_nothing() {
        let mut house = House::new("rename");
        house.keys(&[Key::Rename]);
        house.choose("apple.txt");
        house.keys(&[Key::Rename]);
        house.write("berry");
        house.keys(&[Key::Press]);
        let words = "There is already a “berry.txt” here";
        assert_eq!(house.desk.app.notice.read().0, words);
        house.keys(&[Key::Close, Key::Rename]);
        house.write("cherry");
        house.keys(&[Key::Close]);
        assert_eq!(house.names()[3], "apple.txt");
        house.keys(&[Key::Rename]);
        house.write("zebra");
        let away = house.at("music");
        house.desk.click(away);
        house.finds("zebra.txt");
        assert_eq!(
            fs::read(house.home.join("zebra.txt")).unwrap(),
            b"apple.txt"
        );
        assert_eq!(house.names().last().unwrap(), "zebra.txt");
        assert!(!house.has("apple.txt"));
    }

    #[test]
    fn files_are_copied_and_moved_through_the_clipboard() {
        let mut house = House::new("paste");
        house.choose("apple.txt");
        house.keys(&[Key::Control('c')]);
        house.carry();
        house.finds("apple (2).txt");
        assert_eq!(house.chosen().as_deref(), Some("apple (2).txt"));
        house.keys(&[Key::Control('x')]);
        house.press_twice("music");
        house.reaches("music");
        house.carry();
        house.finds("apple (2).txt");
        assert!(!house.has("apple (2).txt") && house.has("music/apple (2).txt"));
        house.keys(&[Key::Control('v')]);
        house.desk.app.paste(None);
        assert_eq!(
            house.desk.app.notice.read().0,
            "There are no files to paste"
        );
        house.keys(&[Key::Control('z')]);
        house.loses("apple (2).txt");
        assert!(house.has("apple (2).txt"));
    }

    #[test]
    fn deleting_goes_to_trash_and_only_there_for_good() {
        let mut house = House::new("trash");
        house.choose("berry.txt");
        house.keys(&[Key::Delete]);
        house.says("berry.txt is in Trash");
        house.loses("berry.txt");
        assert_eq!(house.chosen().as_deref(), Some("page 2.md"));
        assert!(house.has(".Trash/files/berry.txt"));
        assert_eq!(house.desk.app.rooms.last().unwrap().icon, Icon::Trash);
        house.keys(&[Key::Control('z')]);
        house.finds("berry.txt");
        assert_eq!(house.chosen().as_deref(), Some("berry.txt"));

        house.keys(&[Key::Delete]);
        house.loses("berry.txt");
        house.desk.app.visit(house.home.join(".Trash/files"));
        house.reaches(".Trash/files");
        house.keys(&[Key::First, Key::Delete, Key::Press]);
        assert!(house.has(".Trash/files/berry.txt"));
        house.keys(&[Key::Rename, Key::Control('N'), Key::Delete, Key::Close]);
        assert!(house.has(".Trash/files/berry.txt"));
        house.keys(&[Key::Delete, Key::Right, Key::Press]);
        house.loses("berry.txt");
        assert!(!house.has(".Trash/files/berry.txt"));
        assert!(!house.has(".Trash/info/berry.txt.trashinfo"));
    }

    #[test]
    fn a_button_empties_trash_after_asking() {
        let mut house = House::new("empty");
        let ready = |house: &House| house.desk.app.form.ready(Spot::Empty);
        assert_eq!(ready(&house), 0.0);
        house.choose("apple.txt");
        house.keys(&[Key::Delete]);
        house.loses("apple.txt");
        house.choose("berry.txt");
        house.keys(&[Key::Delete]);
        house.loses("berry.txt");
        assert_eq!(ready(&house), 0.0);

        house.desk.app.visit(house.home.join(".Trash/files"));
        house.reaches(".Trash/files");
        assert_eq!(ready(&house), 1.0);
        house.click_on(Spot::Empty);
        house.keys(&[Key::Press]);
        assert!(house.has(".Trash/files/apple.txt"));
        assert!(house.has(".Trash/files/berry.txt"));

        house.write("app");
        assert_eq!(house.names(), ["apple.txt"]);
        house.click_on(Spot::Empty);
        house.keys(&[Key::Right, Key::Press]);
        house.loses("apple.txt");
        house.loses("berry.txt");
        assert!(!house.has(".Trash/files/apple.txt"));
        assert!(!house.has(".Trash/info/berry.txt.trashinfo"));
        assert!(house.has("page 2.md"));
        assert_eq!(ready(&house), 0.0);
    }

    #[test]
    fn the_menu_offers_what_fits_the_place() {
        let mut house = House::new("menu");
        let at = house.at("apple.txt");
        house.desk.app.press_other(at);
        house.desk.rest();
        assert_eq!(house.chosen().as_deref(), Some("apple.txt"));
        house.keys(&[Key::Up, Key::Press]);
        house.loses("apple.txt");
        house.desk.app.visit(house.home.join(".Trash/files"));
        house.reaches(".Trash/files");
        let at = house.at("apple.txt");
        house.desk.app.press_other(at);
        house.desk.rest();
        house.keys(&[Key::Down, Key::Down, Key::Press]);
        house.loses("apple.txt");
        assert!(house.has("apple.txt"));
        house.keys(&[Key::Menu, Key::Close]);
        assert!(house.desk.app.settled());
        house.keys(&[Key::Menu, Key::Last, Key::Press]);
        assert_eq!(house.desk.app.notice.read().0, "Trash is empty");
    }

    impl House {
        fn picked(&self) -> Vec<String> {
            let leaf = self.leaf();
            let name = |item: usize| leaf.items[item].entry.words().into_owned();
            leaf.picked().into_iter().map(name).collect()
        }

        fn hold(&mut self, control: bool, shift: bool) {
            self.desk.app.hold(Held { control, shift });
        }
    }

    #[test]
    fn several_files_are_chosen_with_the_keys_every_desktop_uses() {
        let mut house = House::new("several");
        house.choose("music");
        house.hold(true, false);
        house.choose("berry.txt");
        house.choose("page 2.md");
        assert_eq!(house.picked(), ["music", "berry.txt", "page 2.md"]);
        assert_eq!(house.desk.app.facts.now, "3 chosen");
        house.choose("music");
        assert_eq!(house.picked(), ["berry.txt", "page 2.md"]);
        assert_eq!(house.desk.app.facts.now, "2 chosen, 18 bytes");
        house.choose("berry.txt");
        house.hold(false, true);
        house.choose("pictures");
        assert_eq!(house.picked(), ["pictures", "apple.txt", "berry.txt"]);
        house.keys(&[Key::Left]);
        assert_eq!(house.chosen().as_deref(), Some("music"));
        assert_eq!(house.picked().len(), 4);
        house.keys(&[Key::Last, Key::Left]);
        assert_eq!(house.picked(), ["berry.txt", "page 2.md"]);
        house.hold(false, false);
        house.keys(&[Key::Control('a')]);
        assert_eq!(house.picked().len(), 7);
        house.write("page");
        assert_eq!(house.picked(), ["page 2.md"]);
        house.keys(&[Key::Control('a'), Key::Rename]);
        let words = "Names are changed one at a time";
        assert_eq!(house.desk.app.notice.read().0, words);
        assert_eq!(house.picked(), ["page 2.md", "page 10.md"]);
        house.keys(&[Key::Close, Key::Right]);
        assert_eq!(house.picked().len(), 1);
        house.keys(&[Key::Close]);
        assert!(house.picked().is_empty());
    }

    #[test]
    fn several_files_travel_together_and_come_back_together() {
        let mut house = House::new("together");
        let two = ["apple.txt", "berry.txt"];
        house.choose("apple.txt");
        house.hold(false, true);
        house.choose("berry.txt");
        house.hold(false, false);
        house.keys(&[Key::Delete]);
        house.says("2 items are in Trash");
        house.loses("berry.txt");
        assert_eq!(house.chosen().as_deref(), Some("page 2.md"));
        house.keys(&[Key::Control('z')]);
        house.until(|index| index.leaf.as_ref().unwrap().picked().len() == 2);
        assert_eq!(house.picked(), two);

        house.keys(&[Key::Control('x')]);
        let words = "2 items move to where you paste them";
        assert_eq!(house.desk.app.notice.read().0, words);
        house.press_twice("music");
        house.reaches("music");
        house.carry();
        house.until(|index| index.leaf.as_ref().unwrap().picked().len() == 2);
        assert_eq!(house.picked(), two);
        assert!(house.has("music/apple.txt") && !house.has("berry.txt"));

        let at = house.at("berry.txt");
        house.desk.app.press_other(at);
        house.desk.rest();
        assert_eq!(house.picked(), two);
        assert_eq!(house.chosen().as_deref(), Some("berry.txt"));
        house.keys(&[Key::Down, Key::Down, Key::Press]);
        let words = "2 items are copied";
        assert_eq!(house.desk.app.notice.read().0, words);
        house.carry();
        house.until(|index| index.leaf.as_ref().unwrap().items.len() == 4);
        assert_eq!(house.picked(), ["apple (2).txt", "berry (2).txt"]);
    }

    #[test]
    fn a_picture_becomes_the_wallpaper_from_the_menu() {
        let mut house = House::new("wallpaper");
        let picture = house.home.join("music/sky.png");
        let image = crate::image::Image {
            pixels: vec![[90, 60, 30, 255]; 64 * 40],
            width: 64,
            height: 40,
        };
        crate::pngs::write(fs::File::create(&picture).unwrap(), &image, &[]).unwrap();
        let wall = house.home.join(".looks/wallpaper");
        house.desk.app.wall = Some(wall.clone());
        house.desk.app.screen = (64, 40);
        let offers = |house: &House| {
            let acts = house.desk.app.acts();
            acts.iter().any(|row| row.id == Act::Wallpaper)
        };
        house.choose("apple.txt");
        assert!(!offers(&house));
        house.press_twice("music");
        house.reaches("music");
        house.choose("sky.png");
        assert!(offers(&house));
        house.desk.app.perform(Act::Wallpaper);
        house.until(|index| !index.pictures.is_busy());
        assert_eq!(wallpaper::source_of(&wall), Some(picture.clone()));
        fs::write(&picture, "nothing").unwrap();
        house.desk.app.perform(Act::Wallpaper);
        house.until(|index| !index.pictures.is_busy());
        let words = house.desk.app.notice.read().0.to_owned();
        assert!(words.starts_with("Not used as wallpaper"), "{words}");
        assert_eq!(wallpaper::source_of(&wall), Some(picture));
    }

    #[test]
    fn a_band_over_free_space_picks_what_it_touches() {
        let mut house = House::new("band");
        let [left, top, ..] = house.desk.app.stage();
        let (near, far) = (house.at("music"), house.at("pictures"));
        house.desk.app.point(Some((left + 4.0, top + 4.0)));
        house.desk.app.press((left + 4.0, top + 4.0));
        house.desk.app.point(Some(near));
        house.desk.frame();
        assert_eq!(house.picked(), ["inside", "music"]);
        house.desk.app.point(Some(far));
        house.desk.frame();
        house.desk.app.release();
        house.desk.rest();
        assert_eq!(house.picked(), ["inside", "music", "pictures"]);
        assert_eq!(house.desk.app.facts.now, "3 chosen");

        house.desk.app.press(near);
        house.desk.app.point(Some(far));
        house.desk.frame();
        assert!(!house.leaf().has_band());
        assert!(house.desk.app.grab().is_some());
        house.desk.app.release();
        house.desk.rest();
        assert_eq!(house.picked(), ["inside", "music", "pictures"]);
        house.desk.click(near);
        assert_eq!(house.picked(), ["music"]);
    }

    #[test]
    fn a_program_runs_only_after_it_was_allowed() {
        use std::os::unix::fs::PermissionsExt;
        let mut house = House::new("program");
        let program = house.home.join("music/A tool.AppImage");
        let mark = house.home.join("music/it ran");
        fs::write(&program, "#!/bin/sh\necho yes > 'it ran'\n").unwrap();
        let mode = || fs::metadata(&program).unwrap().permissions().mode() & 0o777;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o644)).unwrap();
        house.press_twice("music");
        house.reaches("music");
        house.press_twice("A tool.AppImage");
        house.until(|index| index.changes.covers());
        house.keys(&[Key::Close]);
        house.until(|index| !index.changes.covers());
        assert_eq!((mode(), mark.exists()), (0o644, false));
        house.press_twice("A tool.AppImage");
        house.until(|index| index.changes.covers());
        house.keys(&[Key::Next, Key::Press]);
        house.until(|_| mark.exists());
        assert_eq!(mode(), 0o744);
        fs::remove_file(&mark).unwrap();
        house.press_twice("A tool.AppImage");
        house.until(|_| mark.exists());
        assert!(!house.desk.app.changes.covers());
        fs::write(&program, "#!/bin/sh\nexit 3\n").unwrap();
        house.press_twice("A tool.AppImage");
        house.until(|index| index.notice.read().0 == "A tool.AppImage did not start");
    }

    #[test]
    fn a_taken_place_is_a_question_and_nothing_else_moves_meanwhile() {
        let mut house = House::new("question");
        fs::write(house.home.join("music/apple.txt"), "old").unwrap();
        house.choose("apple.txt");
        house.keys(&[Key::Control('c')]);
        house.press_twice("music");
        house.reaches("music");
        house.carry();
        house.until(|index| index.changes.covers());
        house.write("abc");
        house.keys(&[Key::Erase]);
        assert!(house.desk.app.query.is_empty());
        house.keys(&[Key::Next, Key::Press]);
        let path = house.home.join("music/apple.txt");
        let begun = Instant::now();
        while fs::read(&path).unwrap_or_default() != b"apple.txt" {
            assert!(begun.elapsed() < Duration::from_secs(5));
        }
        assert_eq!(
            fs::read(house.home.join(".Trash/files/apple.txt")).unwrap(),
            b"old"
        );
    }

    #[test]
    fn picking_shows_folders_and_pictures_and_answers_with_one() {
        let mut house = House::new("pick");
        let middle = |house: &House, spot| {
            let [x, y, width, height] = house.desk.app.form.frame(spot).unwrap();
            (x + width / 2.0, y + height / 2.0)
        };
        fs::write(house.home.join("pictures/sky.PNG"), "").unwrap();
        fs::write(house.home.join("pictures/words.txt"), "").unwrap();
        fs::create_dir_all(house.home.join("pictures/old.png")).unwrap();
        house.desk.app.pick = Some(Pick::default());
        house.desk.app.stale = true;
        house.desk.app.visit(house.home.join("pictures"));
        house.reaches("pictures");
        assert_eq!(house.names(), ["old.png", "sky.PNG"]);
        let answer = |house: &House| {
            let pick = house.desk.app.pick.as_ref().unwrap();
            pick.answer().map(PathBuf::from)
        };
        for name in ["old.png", "sky.PNG"] {
            let leaf = house.desk.app.leaf.as_mut().unwrap();
            let item = leaf.find(name.as_ref());
            leaf.choose(item, false);
            house.desk.rest();
            house.desk.app.perform(Act::Discard);
            house.desk.app.perform(Act::Rename);
            assert!(!house.desk.app.changes.busy());
            assert_eq!(answer(&house), None);
            let at = middle(&house, Spot::Use);
            house.desk.click(at);
        }
        assert_eq!(answer(&house), Some(house.home.join("pictures/sky.PNG")));
        assert!(house.desk.app.closed());
        house.desk.app.pick = Some(Pick::default());
        house.desk.app.closed = false;
        house.desk.keys(&[Key::Close]);
        assert!(house.desk.app.closed() && answer(&house).is_none());
    }
}
