use std::{collections::HashMap, f32::consts::TAU};

use cosmic_text::Weight;

use crate::{
    apps::{App, search},
    canvas::Canvas,
    caret::{self, Caret},
    config::{
        CARET_GAP, CLOSE_SECONDS, ICON_FADE, ICON_SHARE, IDLE_RADIUS, IDLE_STRENGTH,
        MAX_FRAME_STEP, MAX_RESULTS, OPEN_SECONDS, PLANETS, PREVIEW_GAP, RESULT_HEIGHT,
        RESULT_ICON, RINGS, RUNNING_RADIUS, SEARCH_HEIGHT, SEARCH_MARGIN, SEARCH_WIDTH, STARS,
        SWIRL, TRACK_GAP, TRACK_OPACITY, VEIL_SECONDS,
    },
    image::Image,
    spring::{Ramp, Spring, fade, glide},
    stack::Stack,
    text::{Align, Style, Text},
    theme::theme,
};

const LABEL_LIMIT: usize = 16;
const STAR_COLUMN: f32 = 48.0;
const STAGGER: f32 = 0.35;

type Point = (f32, f32);

struct Node {
    app: App,
    running: bool,
    ring: usize,
    angle: f32,
    reach: f32,
    lift: Spring,
}

impl Node {
    fn radius(&self) -> f32 {
        if self.running {
            RUNNING_RADIUS
        } else {
            IDLE_RADIUS
        }
    }

    fn position(&self, size: Point, time: f32, progress: f32) -> Point {
        let ring = &RINGS[self.ring];
        let angle = self.angle + time / ring.seconds * TAU - (1.0 - progress) * SWIRL;
        let reach = self.reach * progress;
        (
            size.0 * (0.5 + angle.cos() * ring.width * reach),
            size.1 * (0.5 + angle.sin() * ring.height * reach),
        )
    }
}

#[derive(PartialEq)]
pub struct OpenWindow {
    pub id: String,
    pub app_id: String,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Launch(App),
    Focus(String),
}

struct Search {
    query: String,
    origin: Point,
    results: Vec<usize>,
    selected: usize,
}

struct Icon {
    image: Option<Image>,
    fade: Ramp,
}

pub enum Direction {
    Next,
    Previous,
}

pub struct Orbit {
    apps: Vec<App>,
    favorites: Vec<String>,
    windows: Vec<OpenWindow>,
    nodes: Vec<Node>,
    seed: u32,
    size: Point,
    pointer: Option<Point>,
    selected: Option<usize>,
    search: Option<Search>,
    faded: Option<Search>,
    shade: Spring,
    listening: bool,
    pub caret: Caret,
    stacks: Vec<Stack>,
    icons: HashMap<String, Option<Icon>>,
    ring: Option<usize>,
    glow: Spring,
    reveal: Ramp,
    veil: Ramp,
    drift: Spring,
    time: f32,
    focus: [Spring; 3],
    sky: Option<f32>,
    closing: bool,
}

impl Orbit {
    pub fn new(apps: Vec<App>, favorites: Vec<String>, seed: u32) -> Self {
        let mut drift = Spring::default();
        drift.jump(1.0);
        Self {
            apps,
            favorites,
            windows: Vec::new(),
            nodes: Vec::new(),
            seed,
            size: (0.0, 0.0),
            pointer: None,
            selected: None,
            search: None,
            faded: None,
            shade: Spring::default(),
            listening: false,
            caret: Caret::default(),
            stacks: Vec::new(),
            icons: HashMap::new(),
            ring: None,
            glow: Spring::default(),
            reveal: Ramp::new(OPEN_SECONDS),
            veil: Ramp::new(VEIL_SECONDS),
            drift,
            time: 0.0,
            focus: Default::default(),
            sky: None,
            closing: false,
        }
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.size = (width, height);
        self.sky = None;
        self.arrange();
    }

    pub fn set_windows(&mut self, windows: Vec<OpenWindow>) {
        if windows == self.windows {
            return;
        }
        self.windows = windows;
        let owners: Vec<(String, &str)> = self
            .windows
            .iter()
            .map(|window| (find(&self.apps, &window.app_id).id, window.id.as_str()))
            .collect();
        self.stacks
            .retain(|stack| owners.iter().any(|(app, _)| *app == stack.app));
        for (app, _) in &owners {
            if !self.stacks.iter().any(|stack| stack.app == *app) {
                self.stacks.push(Stack::new(app.clone()));
            }
        }
        for stack in &mut self.stacks {
            let own = owners.iter().filter(|(app, _)| *app == stack.app);
            let own: Vec<&str> = own.map(|(_, window)| *window).collect();
            stack.sync(&own);
        }
        self.arrange();
    }

    pub fn step(&mut self, elapsed: f32) {
        let paused = self.selected.is_some() || self.search.is_some();
        self.drift.set_target(if paused { 0.0 } else { 1.0 });
        self.drift.step(elapsed);
        self.time += elapsed.min(MAX_FRAME_STEP) * self.drift.value.max(0.0);
        for icon in self.icons.values_mut().flatten() {
            icon.fade.step(elapsed);
        }
        self.reveal.step(elapsed);
        self.veil.step(elapsed);
        for spring in &mut self.focus {
            spring.step(elapsed);
        }
        self.glow.set_target(f32::from(self.selected.is_some()));
        self.glow.step(elapsed);
        self.shade.set_target(f32::from(self.search.is_some()));
        self.shade.step(elapsed);
        self.caret.step(elapsed);
        if self.shade.rests_at(false) {
            self.faded = None;
        }
        for (index, node) in self.nodes.iter_mut().enumerate() {
            node.lift
                .set_target(f32::from(self.selected == Some(index)));
            node.lift.step(elapsed);
        }
        let shown = self
            .previewed()
            .map(|index| self.nodes[index].app.id.clone());
        for stack in &mut self.stacks {
            stack.step(elapsed, shown.as_ref() == Some(&stack.app));
        }
    }

    pub fn listen(&mut self, listening: bool) {
        self.listening = listening;
        self.follow_typing();
    }

    fn follow_typing(&mut self) {
        self.caret.follow(self.listening && self.search.is_some());
    }

    pub fn drifting(&self) -> bool {
        self.resting() && self.drift.rests_at(true)
    }

    pub fn settled(&self) -> bool {
        let paused = self.selected.is_some() || self.search.is_some();
        paused && self.resting() && self.drift.rests_at(false)
    }

    fn resting(&self) -> bool {
        let shown = self.previewed().map(|index| &self.nodes[index].app.id);
        let lifted =
            |(index, node): (usize, &Node)| node.lift.rests_at(self.selected == Some(index));
        self.reveal.settled()
            && self.focus.iter().all(Spring::settled)
            && self.glow.rests_at(self.selected.is_some())
            && self.shade.rests_at(self.search.is_some())
            && self.caret.settled()
            && self.nodes.iter().enumerate().all(lifted)
            && self
                .stacks
                .iter()
                .all(|stack| stack.settled(shown == Some(&stack.app)))
            && self
                .icons
                .values()
                .flatten()
                .all(|icon| icon.fade.settled())
    }

    fn previewed(&self) -> Option<usize> {
        self.selected
            .filter(|&index| self.nodes[index].running && self.search.is_none() && !self.closing)
    }

    fn stack_of(&self, index: usize) -> Option<&Stack> {
        let id = &self.nodes[index].app.id;
        self.stacks.iter().find(|stack| stack.app == *id)
    }

    pub fn missing_icons(&mut self) -> Vec<(String, String)> {
        let results = self.search.iter().flat_map(|search| &search.results);
        let wanted = self
            .nodes
            .iter()
            .map(|node| &node.app)
            .chain(results.map(|&index| &self.apps[index]));
        let mut missing = Vec::new();
        for app in wanted {
            if !self.icons.contains_key(&app.id) {
                self.icons.insert(app.id.clone(), None);
                missing.push((app.id.clone(), app.icon.clone()));
            }
        }
        missing
    }

    pub fn add_icon(&mut self, app: String, image: Option<Image>) {
        let fade = Ramp::new(ICON_FADE);
        self.icons.insert(app, Some(Icon { image, fade }));
    }

    pub fn missing_preview(&self) -> Option<&str> {
        let stack = self.stack_of(self.previewed()?)?;
        stack.missing().filter(|_| self.reveal.settled())
    }

    pub fn add_preview(&mut self, window: &str, image: Option<Image>) {
        let stack = self.stacks.iter_mut().find(|stack| stack.owns(window));
        match (stack, image) {
            (Some(stack), Some(image)) => stack.fill(window, image),
            (Some(stack), None) => stack.discard(window),
            (None, _) => {}
        }
    }

    pub fn scroll(&mut self, point: Point, steps: f32) -> bool {
        let Some(index) = self.preview_holds(point) else {
            return false;
        };
        let id = &self.nodes[index].app.id;
        let stack = self.stacks.iter_mut().find(|stack| stack.app == *id);
        stack.is_some_and(|stack| stack.scroll(steps))
    }

    fn preview_bounds(&self, index: usize, (width, height): Point) -> [f32; 4] {
        let (x, y) = self.position(index);
        let radius = self.nodes[index].radius();
        let left = (x - width / 2.0)
            .min(self.size.0 - width - SEARCH_MARGIN)
            .max(SEARCH_MARGIN);
        let above = y - radius - PREVIEW_GAP - height;
        let top = if above >= SEARCH_MARGIN {
            above
        } else {
            y + radius + PREVIEW_GAP * 1.6
        };
        [left.round(), top.round(), width, height]
    }

    fn open_stack(&self) -> Option<(usize, &Stack, [f32; 4])> {
        let index = self.previewed()?;
        let stack = self.stack_of(index).filter(|stack| stack.open())?;
        Some((index, stack, self.preview_bounds(index, stack.size())))
    }

    fn preview_holds(&self, point: Point) -> Option<usize> {
        let (index, _, bounds) = self.open_stack()?;
        let (x, y) = self.position(index);
        let radius = self.nodes[index].radius();
        let edge = if bounds[1] < y {
            bounds[1] + bounds[3]
        } else {
            bounds[1]
        };
        let bridge = [x - radius, y.min(edge), radius * 2.0, (y - edge).abs()];
        (contains(bounds, point) || contains(bridge, point)).then_some(index)
    }

    pub fn finished(&self) -> bool {
        self.closing && self.reveal.settled()
    }

    pub fn veil(&self) -> f32 {
        fade(self.veil.value)
    }

    pub fn close(&mut self) {
        self.closing = true;
        self.reveal.head_to(0.0, CLOSE_SECONDS);
        self.veil.head_to(0.0, CLOSE_SECONDS);
    }

    pub fn escape(&mut self) {
        if self.search.is_some() {
            self.hide_search();
        } else {
            self.close();
        }
    }

    fn hide_search(&mut self) {
        self.faded = self.search.take();
        self.follow_typing();
    }

    pub fn hover(&mut self, point: Point) -> bool {
        self.pointer = Some(point);
        if let Some(row) = self.result_at(point) {
            return self
                .search
                .as_mut()
                .is_some_and(|search| std::mem::replace(&mut search.selected, row) != row);
        }
        match self.preview_holds(point).or_else(|| self.node_at(point)) {
            Some(node) if self.search.is_none() && self.selected != Some(node) => {
                self.select(node);
                true
            }
            None if self.search.is_none() => self.selected.take().is_some(),
            _ => false,
        }
    }

    pub fn click(&mut self, point: Point) -> Option<Action> {
        if let Some(row) = self.result_at(point) {
            let search = self.search.as_ref()?;
            let [x, _, width, _] = self.search_bounds(search);
            if point.0 >= x + width - STAR_COLUMN {
                self.toggle_favorite(search.results[row]);
                return None;
            }
            return Some(Action::Launch(self.apps[search.results[row]].clone()));
        }
        if let Some(search) = &self.search {
            if !contains(self.search_bounds(search), point) {
                self.hide_search();
            }
            return None;
        }
        if let Some((_, stack, bounds)) = self.open_stack()
            && contains(bounds, point)
        {
            return stack.front().map(|window| Action::Focus(window.into()));
        }
        match self.node_at(point) {
            Some(node) => Some(Action::Launch(self.nodes[node].app.clone())),
            None if self.preview_holds(point).is_some() => None,
            None => {
                self.close();
                None
            }
        }
    }

    pub fn open_search(&mut self, origin: Point) {
        self.pointer = Some(origin);
        self.faded = None;
        self.search = Some(Search {
            query: String::new(),
            origin,
            results: Vec::new(),
            selected: 0,
        });
        self.follow_typing();
        self.caret.wake();
    }

    pub fn type_text(&mut self, text: &str) {
        if text.chars().any(char::is_control) {
            return;
        }
        if self.search.is_none() {
            let center = (self.size.0 / 2.0, self.size.1 / 2.0);
            self.open_search(self.pointer.unwrap_or(center));
        }
        self.edit(|query| query.push_str(text));
    }

    pub fn erase(&mut self) {
        self.edit(|query| {
            query.pop();
        });
    }

    pub fn advance(&mut self, direction: Direction) {
        let step = |current: usize, count: usize| match direction {
            Direction::Next => (current + 1) % count,
            Direction::Previous => (current + count - 1) % count,
        };
        if let Some(search) = &mut self.search {
            if !search.results.is_empty() {
                search.selected = step(search.selected, search.results.len());
            }
        } else if !self.nodes.is_empty() {
            let count = self.nodes.len();
            let node = match (self.selected, &direction) {
                (Some(current), _) => step(current, count),
                (None, Direction::Next) => 0,
                (None, Direction::Previous) => count - 1,
            };
            self.select(node);
        }
    }

    pub fn confirm(&self) -> Option<App> {
        match &self.search {
            Some(search) => {
                let index = *search.results.get(search.selected)?;
                Some(self.apps[index].clone())
            }
            None => Some(self.nodes[self.selected?].app.clone()),
        }
    }

    fn edit(&mut self, change: impl FnOnce(&mut String)) {
        if let Some(search_box) = &mut self.search {
            change(&mut search_box.query);
            search_box.results = search(&self.apps, &search_box.query, MAX_RESULTS);
            search_box.selected = 0;
            self.caret.wake();
        }
    }

    pub fn toggle_selected_favorite(&mut self) {
        let result = self
            .search
            .as_ref()
            .and_then(|search| search.results.get(search.selected).copied());
        if let Some(index) = result {
            self.toggle_favorite(index);
        }
    }

    pub fn favorites(&self) -> &[String] {
        &self.favorites
    }

    fn toggle_favorite(&mut self, index: usize) {
        let app = &self.apps[index];
        let before = self.favorites.len();
        self.favorites.retain(|id| !app.matches(id));
        if self.favorites.len() == before {
            self.favorites.push(app.id.clone());
        }
        self.arrange();
    }

    fn is_favorite(&self, app: &App) -> bool {
        self.favorites.iter().any(|id| app.matches(id))
    }

    fn position(&self, index: usize) -> Point {
        let progress = self.progress(index);
        self.nodes[index].position(self.size, self.time, progress)
    }

    fn progress(&self, index: usize) -> f32 {
        let delay = STAGGER * index as f32 / self.nodes.len() as f32;
        glide((self.reveal.value - delay) / (1.0 - STAGGER))
    }

    fn select(&mut self, index: usize) {
        let (x, y) = self.position(index);
        let radius = self.nodes[index].radius() + 7.0;
        self.selected = Some(index);
        let previous = self.ring.replace(index).filter(|_| self.glow.value > 0.0);
        let offsets = match previous {
            Some(previous) => {
                let (from_x, from_y) = self.position(previous);
                let [dx, dy, _] = [0, 1, 2].map(|axis: usize| self.focus[axis].value);
                [from_x + dx - x, from_y + dy - y, self.focus[2].value]
            }
            None => [0.0, 0.0, radius],
        };
        for ((spring, from), target) in self.focus.iter_mut().zip(offsets).zip([0.0, 0.0, radius]) {
            spring.jump(from);
            spring.set_target(target);
        }
    }

    fn arrange(&mut self) {
        let mut running: Vec<String> = self.windows.iter().map(|w| w.app_id.clone()).collect();
        running.sort_unstable();
        running.dedup();
        let nodes = arrange(&self.apps, &self.favorites, &running, self.seed);
        let mut previous = std::mem::replace(&mut self.nodes, nodes);
        let place = |index: usize| {
            let id = &previous[index].app.id;
            self.nodes.iter().position(|node| node.app.id == *id)
        };
        let (selected, ring) = (self.selected.and_then(place), self.ring.and_then(place));
        for node in &mut self.nodes {
            if let Some(old) = previous.iter_mut().find(|old| old.app.id == node.app.id) {
                node.lift = std::mem::take(&mut old.lift);
            }
        }
        (self.selected, self.ring) = (None, ring.filter(|_| selected.is_none()));
        if let Some(index) = selected {
            self.select(index);
        }
    }

    fn node_at(&self, (x, y): Point) -> Option<usize> {
        (0..self.nodes.len()).find(|&index| {
            let position = self.position(index);
            (position.0 - x).hypot(position.1 - y) <= self.nodes[index].radius() + 6.0
        })
    }

    fn search_bounds(&self, search: &Search) -> [f32; 4] {
        let tallest = SEARCH_HEIGHT + RESULT_HEIGHT * MAX_RESULTS as f32 + 8.0;
        let fit = |origin: f32, length: f32, available: f32| {
            origin
                .min(available - length - SEARCH_MARGIN)
                .max(SEARCH_MARGIN)
        };
        let results = search.results.len() as f32 * RESULT_HEIGHT;
        [
            fit(search.origin.0, SEARCH_WIDTH, self.size.0),
            fit(search.origin.1, tallest, self.size.1),
            SEARCH_WIDTH,
            SEARCH_HEIGHT + results + if search.results.is_empty() { 0.0 } else { 8.0 },
        ]
    }

    fn result_at(&self, point: Point) -> Option<usize> {
        let search = self.search.as_ref()?;
        let bounds = self.search_bounds(search);
        let row = (point.1 - bounds[1] - SEARCH_HEIGHT) / RESULT_HEIGHT;
        (contains(bounds, point) && row >= 0.0 && (row as usize) < search.results.len())
            .then_some(row as usize)
    }

    pub fn draw(&mut self, canvas: &mut Canvas, text: &mut Text) {
        let reveal = self.reveal.value;
        let shade = self.shade.value.clamp(0.0, 1.0);
        let dim = 1.0 - 0.7 * shade;
        let brightness = reveal * dim;
        canvas.still = self.sky.replace(brightness) == Some(brightness);
        self.draw_sky(canvas, text, brightness);
        canvas.still = false;

        for index in 0..self.nodes.len() {
            self.draw_node(canvas, text, index, dim);
        }
        if let Some(index) = self.ring {
            let glow = self.glow.value.clamp(0.0, 1.0) * (1.0 - shade);
            let (x, y) = self.position(index);
            let [dx, dy, radius] = [0, 1, 2].map(|axis: usize| self.focus[axis].value);
            canvas.ring((x + dx, y + dy), radius, 2.5, theme().accent, reveal * glow);
        }
        for (index, node) in self.nodes.iter().enumerate() {
            let stack = self.stacks.iter().find(|stack| stack.app == node.app.id);
            if let Some(stack) = stack.filter(|stack| stack.visible()) {
                let bounds = self.preview_bounds(index, stack.size());
                let center = self.position(index);
                let side = if center.0 < self.size.0 / 2.0 {
                    1.0
                } else {
                    -1.0
                };
                stack.draw(canvas, bounds, (center, node.radius()), side, reveal);
            }
        }
        if let Some(search) = self.search.as_ref().or(self.faded.as_ref()) {
            self.draw_search(canvas, text, search, reveal * fade(shade));
        }
    }

    fn draw_sky(&self, canvas: &mut Canvas, text: &mut Text, brightness: f32) {
        for star in 0..STARS {
            let position = (noise(star, 1) * self.size.0, noise(star, 2) * self.size.1);
            let radius = 0.6 + noise(star, 3) * 1.1;
            let opacity = (0.15 + noise(star, 4) * 0.4) * brightness;
            canvas.circle(position, radius, theme().text, opacity);
        }
        let center = (self.size.0 / 2.0, self.size.1 / 2.0);
        for (index, ring) in RINGS.iter().enumerate() {
            if self.nodes.iter().all(|node| node.ring != index) {
                continue;
            }
            let (across, down) = (self.size.0 * ring.width, self.size.1 * ring.height);
            let around = TAU * ((across * across + down * down) / 2.0).sqrt();
            let dots = (around / TRACK_GAP) as u32;
            for dot in 0..dots {
                let angle = dot as f32 / dots as f32 * TAU;
                let position = (
                    center.0 + angle.cos() * across,
                    center.1 + angle.sin() * down,
                );
                canvas.circle(position, 0.8, theme().text, TRACK_OPACITY * brightness);
            }
        }
        let root = style(64.0, Weight::SEMIBOLD, theme().text, Align::Center);
        text.draw(canvas, "/", center, root, brightness);
    }

    fn draw_node(&self, canvas: &mut Canvas, text: &mut Text, index: usize, dim: f32) {
        let node = &self.nodes[index];
        let visible = (self.progress(index) * 1.4 - 0.2).clamp(0.0, 1.0) * dim;
        if visible <= 0.0 {
            return;
        }
        let (x, y) = self.position(index);
        let strength = if node.running {
            1.0
        } else {
            let lift = node.lift.value.clamp(0.0, 1.0);
            IDLE_STRENGTH + (1.0 - IDLE_STRENGTH) * lift
        };
        let shown = visible * strength;
        self.draw_icon(canvas, text, &node.app, ((x, y), node.radius()), shown);
        if node.running {
            let below = (x, y + node.radius() + 34.0);
            canvas.circle(below, 2.5, theme().accent, visible);
        }
        let color = if node.running {
            theme().text
        } else {
            theme().muted
        };
        let label = floating(13.0, Weight::MEDIUM, color);
        let below = (x, y + node.radius() + 18.0);
        text.draw(canvas, &shorten(&node.app.name), below, label, visible);
    }

    fn draw_icon(
        &self,
        canvas: &mut Canvas,
        text: &mut Text,
        app: &App,
        (center, radius): (Point, f32),
        opacity: f32,
    ) {
        let Some(Some(icon)) = self.icons.get(&app.id) else {
            return;
        };
        let opacity = opacity * fade(icon.fade.value);
        if let Some(image) = &icon.image {
            let side = radius * 2.0 * ICON_SHARE;
            let (width, height) = (image.width as f32, image.height as f32);
            let scale = side / width.max(height);
            let (width, height) = (width * scale, height * scale);
            let frame = [
                center.0 - width / 2.0,
                center.1 - height / 2.0,
                width,
                height,
            ];
            canvas.image(image, frame, 0.0, opacity);
            return;
        }
        let color = PLANETS[hash(&app.id) as usize % PLANETS.len()];
        canvas.circle(center, radius, color, opacity);
        let initials = floating(radius * 0.72, Weight::SEMIBOLD, theme().on_accent);
        text.draw(canvas, &initials_of(&app.name), center, initials, opacity);
    }

    fn draw_search(&self, canvas: &mut Canvas, text: &mut Text, search: &Search, opacity: f32) {
        let bounds = self.search_bounds(search);
        let [x, y, width, _] = bounds;
        canvas.rounded(bounds, 16.0, theme().raised, opacity);
        let (label, color) = if search.query.is_empty() {
            ("Search apps", theme().muted)
        } else {
            (search.query.as_str(), theme().text)
        };
        let query = style(16.0, Weight::MEDIUM, color, Align::Start);
        let slash = style(18.0, Weight::SEMIBOLD, theme().accent, Align::Start);
        let middle = y + SEARCH_HEIGHT / 2.0;
        canvas.clip([x + 12.0, y, x + width - 12.0, y + bounds[3]]);
        text.draw(canvas, "/", (x + 18.0, middle), slash, opacity);
        let (left, room) = (x + 36.0, width - 54.0);
        let typed = if search.query.is_empty() {
            0.0
        } else {
            text.width(label, query) + CARET_GAP
        };
        let hidden = (typed - room).max(0.0);
        canvas.clip([left - CARET_GAP - 1.0, y, x + width - 12.0, y + bounds[3]]);
        text.draw(canvas, label, (left - hidden, middle), query, opacity);
        let end = if typed > 0.0 {
            left + typed - hidden
        } else {
            left - CARET_GAP
        };
        caret::draw(canvas, (end, middle), 16.0, opacity * self.caret.glow());
        canvas.clip([0.0, 0.0, self.size.0, self.size.1]);
        for (row, &index) in search.results.iter().enumerate() {
            let top = y + SEARCH_HEIGHT + row as f32 * RESULT_HEIGHT;
            let color = if row == search.selected {
                let highlight = [x + 8.0, top, width - 16.0, RESULT_HEIGHT];
                canvas.rounded(highlight, 10.0, theme().accent, opacity);
                theme().on_accent
            } else {
                theme().text
            };
            let name = style(14.0, Weight::MEDIUM, color, Align::Start);
            let app = &self.apps[index];
            let middle = top + RESULT_HEIGHT / 2.0;
            let icon = ((x + 20.0 + RESULT_ICON / 2.0, middle), RESULT_ICON / 2.0);
            self.draw_icon(canvas, text, app, icon, opacity);
            let position = (x + 32.0 + RESULT_ICON, middle);
            canvas.clip([x + 12.0, top, x + width - STAR_COLUMN, top + RESULT_HEIGHT]);
            text.draw(canvas, &app.name, position, name, opacity);
            let star = (x + width - 28.0, top + RESULT_HEIGHT / 2.0);
            canvas.star(star, 8.0, self.is_favorite(app), color, opacity);
            canvas.clip([0.0, 0.0, self.size.0, self.size.1]);
        }
    }
}

fn installed(apps: &[App], id: &str) -> Option<App> {
    apps.iter().find(|app| app.matches(id)).cloned()
}

fn find(apps: &[App], id: &str) -> App {
    installed(apps, id).unwrap_or_else(|| App::unknown(id))
}

fn arrange(apps: &[App], favorites: &[String], running: &[String], seed: u32) -> Vec<Node> {
    let mut near: Vec<App> = Vec::new();
    for app in favorites.iter().filter_map(|id| installed(apps, id)) {
        if !near.contains(&app) {
            near.push(app);
        }
    }
    let mut far: Vec<App> = Vec::new();
    for id in running {
        let app = find(apps, id);
        if !near.contains(&app) && !far.contains(&app) {
            far.push(app);
        }
    }

    let mut rings: [Vec<App>; RINGS.len()] = Default::default();
    let outermost = RINGS.len() - 1;
    for (apps, first) in [(far, outermost), (near, 0)] {
        for app in apps {
            let free = (first..RINGS.len()).find(|&ring| rings[ring].len() < RINGS[ring].capacity);
            if let Some(ring) = free {
                rings[ring].push(app);
            }
        }
    }

    let mut nodes = Vec::new();
    for (ring, mut apps) in rings.into_iter().enumerate() {
        let shuffle = |app: &App| noise(hash(&app.id) ^ seed, 5);
        apps.sort_by(|a, b| shuffle(a).total_cmp(&shuffle(b)));
        let spacing = TAU / apps.len() as f32;
        let turn = noise(seed, 7 + ring as u32) * TAU;
        nodes.extend(apps.into_iter().enumerate().map(|(slot, app)| {
            let own = hash(&app.id) ^ seed;
            let jitter = (noise(own, 6) - 0.5) / 3.0;
            Node {
                running: running.iter().any(|id| app.matches(id)),
                ring,
                angle: turn + (slot as f32 + jitter) * spacing,
                reach: 1.0 + (noise(own, 8) - 0.5) * 0.05,
                lift: Spring::default(),
                app,
            }
        }));
    }
    nodes
}

fn contains([x, y, width, height]: [f32; 4], point: Point) -> bool {
    (x..x + width).contains(&point.0) && (y..y + height).contains(&point.1)
}

fn initials_of(name: &str) -> String {
    let mut words = name
        .split_whitespace()
        .filter_map(|word| word.chars().next());
    let first = words.next();
    let last = words.next_back();
    first
        .into_iter()
        .chain(last)
        .flat_map(char::to_uppercase)
        .collect()
}

fn shorten(name: &str) -> String {
    if name.chars().count() <= LABEL_LIMIT {
        return name.into();
    }
    let kept: String = name.chars().take(LABEL_LIMIT - 1).collect();
    format!("{}…", kept.trim_end())
}

fn style(size: f32, weight: Weight, color: [u8; 4], align: Align) -> Style {
    Style {
        size,
        weight,
        color,
        align,
        floating: false,
    }
}

fn floating(size: f32, weight: Weight, color: [u8; 4]) -> Style {
    Style {
        floating: true,
        ..style(size, weight, color, Align::Center)
    }
}

fn hash(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

fn noise(seed: u32, channel: u32) -> f32 {
    let mut value = seed.wrapping_mul(0x9e37_79b9) ^ channel.wrapping_mul(0x85eb_ca6b);
    value = (value ^ (value >> 15)).wrapping_mul(0x2c1b_3c6d);
    value = (value ^ (value >> 12)).wrapping_mul(0x297a_2d39);
    (value ^ (value >> 15)) as f32 / u32::MAX as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Point = (1920.0, 1080.0);
    const FAVORITES: [&str; 14] = [
        "firefox", "terminal", "files", "code", "godot", "aseprite", "krita", "blender", "discord",
        "telegram", "steam", "obs", "mail", "music",
    ];

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(ToString::to_string).collect()
    }

    fn apps() -> Vec<App> {
        FAVORITES.iter().map(|id| App::unknown(id)).collect()
    }

    fn orbit() -> Orbit {
        let mut orbit = Orbit::new(apps(), ids(&FAVORITES[..12]), 7);
        orbit.resize(SCREEN.0, SCREEN.1);
        orbit
    }

    fn finish_opening(orbit: &mut Orbit) {
        for _ in 0..300 {
            orbit.step(1.0 / 144.0);
        }
    }

    #[test]
    fn nodes_never_overlap_while_orbiting() {
        let strangers: Vec<String> = (0..16).map(|index| format!("stranger{index}")).collect();
        let running = [ids(&FAVORITES), strangers].concat();
        for seed in 0..40 {
            let nodes = arrange(&apps(), &ids(&FAVORITES), &running, seed);
            assert_eq!(nodes.len(), 30);
            for time in (0..600).step_by(7) {
                let positions: Vec<Point> = nodes
                    .iter()
                    .map(|node| node.position(SCREEN, time as f32, 1.0))
                    .collect();
                for (index, a) in positions.iter().enumerate() {
                    for b in &positions[index + 1..] {
                        assert!((a.0 - b.0).hypot(a.1 - b.1) > RUNNING_RADIUS * 2.0 + 8.0);
                    }
                }
            }
        }
    }

    #[test]
    fn favorites_stay_closest() {
        let nodes = arrange(&apps(), &ids(&["steam"]), &ids(&["firefox", "steam"]), 1);
        assert_eq!(nodes[0].app.id, "steam");
        assert_eq!((nodes[0].ring, nodes[1].ring), (0, 2));
    }

    #[test]
    fn hovering_pauses_the_orbit() {
        let mut orbit = orbit();
        finish_opening(&mut orbit);
        assert!(orbit.drifting() && !orbit.settled());
        let target = orbit.position(3);
        assert!(orbit.hover(target));
        finish_opening(&mut orbit);
        assert!(orbit.settled());
        let resting = orbit.position(3);
        orbit.step(1.0 / 144.0);
        assert_eq!(orbit.position(3), resting);
        assert!(orbit.hover((2.0, 2.0)));
        finish_opening(&mut orbit);
        assert!(orbit.drifting());
    }

    fn windows(windows: &[(&str, &str)]) -> Vec<OpenWindow> {
        let open = windows.iter().map(|(id, app_id)| OpenWindow {
            id: id.to_string(),
            app_id: app_id.to_string(),
        });
        open.collect()
    }

    fn picture() -> Option<Image> {
        Some(Image {
            pixels: vec![[255; 4]; 400 * 250],
            width: 400,
            height: 250,
        })
    }

    #[test]
    fn icons_launch_and_previews_focus() {
        let mut orbit = orbit();
        orbit.set_windows(windows(&[
            ("a", "firefox"),
            ("b", "firefox"),
            ("c", "steam"),
        ]));
        finish_opening(&mut orbit);
        let firefox = orbit.nodes.iter().position(|n| n.app.id == "firefox");
        let icon = orbit.position(firefox.unwrap());
        orbit.hover(icon);
        while let Some(window) = orbit.missing_preview().map(String::from) {
            assert_ne!(window, "c");
            orbit.add_preview(&window, picture());
            assert!(!orbit.settled());
        }
        finish_opening(&mut orbit);
        assert!(orbit.settled());

        let icon = orbit.position(firefox.unwrap());
        assert!(matches!(orbit.click(icon), Some(Action::Launch(app)) if app.id == "firefox"));
        let (_, _, [x, y, width, height]) = orbit.open_stack().unwrap();
        let middle = (x + width / 2.0, y + height / 2.0);
        assert!(!orbit.hover(middle));
        assert_eq!(orbit.click(middle), Some(Action::Focus("b".into())));
        assert!(orbit.scroll(middle, 1.0) && !orbit.settled());
        assert_eq!(orbit.click(middle), Some(Action::Focus("a".into())));
        assert!(!orbit.scroll((2.0, 2.0), 1.0));

        let edge = if y < icon.1 { y + height } else { y };
        let gap = edge + (icon.1 - edge).signum() * 2.0;
        assert_eq!(orbit.click((icon.0, gap)), None);
        assert!(!orbit.closing);

        orbit.hover((2.0, 2.0));
        orbit.step(1.0 / 144.0);
        assert!(orbit.stack_of(firefox.unwrap()).unwrap().open());
        finish_opening(&mut orbit);
        assert!(orbit.drifting() && !orbit.stacks.iter().any(Stack::visible));
        orbit.set_windows(windows(&[("c", "steam")]));
        assert_eq!(orbit.stacks.len(), 1);
    }

    #[test]
    fn failed_previews_are_not_requested_again() {
        let mut orbit = orbit();
        orbit.set_windows(windows(&[("a", "firefox")]));
        finish_opening(&mut orbit);
        let firefox = orbit.nodes.iter().position(|n| n.app.id == "firefox");
        orbit.hover(orbit.position(firefox.unwrap()));
        assert_eq!(orbit.missing_preview(), Some("a"));
        orbit.add_preview("a", None);
        assert_eq!(orbit.missing_preview(), None);
    }

    #[test]
    fn previews_fit_the_screen_around_the_whole_orbit() {
        let mut orbit = orbit();
        let open: Vec<(&str, &str)> = FAVORITES.iter().map(|id| (*id, *id)).collect();
        orbit.set_windows(windows(&open));
        finish_opening(&mut orbit);
        for time in 0..200 {
            orbit.time = time as f32;
            for index in 0..orbit.nodes.len() {
                let [x, y, width, height] = orbit.preview_bounds(index, (412.0, 298.0));
                assert!(x >= 0.0 && x + width <= SCREEN.0);
                assert!(y >= 0.0 && y + height <= SCREEN.1);
            }
        }
    }

    #[test]
    fn search_and_focus_fade_out() {
        let mut orbit = orbit();
        finish_opening(&mut orbit);
        orbit.advance(Direction::Next);
        finish_opening(&mut orbit);
        assert!(orbit.glow.value == 1.0 && orbit.nodes[0].lift.value == 1.0);
        orbit.hover((2.0, 2.0));
        orbit.step(1.0 / 144.0);
        assert!(orbit.ring.is_some() && orbit.glow.value > 0.8);
        orbit.type_text("f");
        orbit.step(1.0 / 144.0);
        assert!(orbit.shade.value > 0.0 && orbit.shade.value < 0.2);
        finish_opening(&mut orbit);
        orbit.escape();
        orbit.step(1.0 / 144.0);
        assert!(orbit.search.is_none() && orbit.faded.is_some());
        finish_opening(&mut orbit);
        assert!(orbit.faded.is_none() && orbit.drifting());
    }

    #[test]
    fn star_toggles_a_favorite() {
        let mut orbit = orbit();
        orbit.type_text("music");
        let [x, y, width, _] = orbit.search_bounds(orbit.search.as_ref().unwrap());
        let star = (x + width - 28.0, y + SEARCH_HEIGHT + RESULT_HEIGHT / 2.0);
        assert!(orbit.click(star).is_none());
        assert_eq!(orbit.favorites().last().unwrap(), "music");
        orbit.toggle_selected_favorite();
        assert!(!orbit.favorites().contains(&"music".to_string()));
    }

    #[test]
    fn search_box_stays_on_screen() {
        let mut orbit = orbit();
        orbit.open_search((1919.0, 1079.0));
        orbit.type_text("e");
        let [x, y, width, height] = orbit.search_bounds(orbit.search.as_ref().unwrap());
        assert!(x + width <= SCREEN.0 && y + height <= SCREEN.1);
        assert!(orbit.confirm().is_some());
    }

    #[test]
    fn escape_closes_the_search_first() {
        let mut orbit = orbit();
        orbit.type_text("f");
        orbit.escape();
        assert!(orbit.search.is_none() && !orbit.closing);
        orbit.escape();
        finish_opening(&mut orbit);
        assert!(orbit.finished());
    }

    #[test]
    fn backdrop_fades_both_ways() {
        let mut orbit = orbit();
        assert_eq!(orbit.veil(), 0.0);
        orbit.step(1.0 / 144.0);
        assert!(orbit.veil() > 0.0 && orbit.veil() < 0.1);
        finish_opening(&mut orbit);
        assert_eq!(orbit.veil(), 1.0);
        orbit.close();
        orbit.step(1.0 / 144.0);
        assert!(orbit.veil() > 0.9 && orbit.veil() < 1.0);
        finish_opening(&mut orbit);
        assert!(orbit.finished() && orbit.veil() == 0.0);
    }

    #[test]
    fn tab_wraps_around() {
        let mut orbit = orbit();
        orbit.advance(Direction::Previous);
        assert_eq!(orbit.selected, Some(11));
        orbit.advance(Direction::Next);
        assert_eq!(orbit.selected, Some(0));
    }

    #[test]
    fn labels_are_shortened() {
        assert_eq!(shorten("Visual Studio Code"), "Visual Studio C…");
        assert_eq!(initials_of("Visual Studio Code"), "VC");
        assert_eq!(initials_of("firefox"), "F");
    }
}
