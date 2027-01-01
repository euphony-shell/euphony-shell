use std::{cell::Cell, time::Duration};

use euphony_ui::{
    canvas::Canvas,
    config::OWN_BUTTONS_FILE,
    controls::{self, BUTTONS, BUTTONS_WIDTH, Button, Lights},
    lists,
    mono::Family,
    text::Text,
    theme::theme,
};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::element::{Id, memory::MemoryRenderBuffer},
    },
    desktop::{Window, WindowSurfaceType, layer_map_for_output},
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::State,
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{Logical, Point, Rectangle, Size, Transform},
};

use crate::{
    clients::{draws_its_own_frame, is_filled, is_fullscreen},
    config::{GRIP, LABEL_WIDTH, SNAP_GAP, TITLE_HEIGHT, TITLE_LEFT, TITLE_TWICE},
    drag::{Drag, Edges},
    glass::Mark,
    handlers::decorate,
    inlay,
    motion::Slide,
    snap::{snapped, square_edges},
    state::Euphony,
};

type Rect = Rectangle<i32, Logical>;

pub struct Titles {
    text: Option<Text>,
    list: Vec<Title>,
    pressed: Option<(Window, Button)>,
    clicked: Option<(Window, Duration)>,
}

pub struct Title {
    window: Window,
    name: String,
    active: bool,
    presence: Slide,
    loose: Slide,
    hover: [Slide; 3],
    awake: Slide,
    pointed: Option<Button>,
    drawn: [f64; 4],
    stale: bool,
    pub label: MemoryRenderBuffer,
    pub buttons: MemoryRenderBuffer,
    pub back: Id,
    pub line: Id,
    pub glass: Mark,
}

pub enum Hit {
    Content(WlSurface, Point<f64, Logical>),
    Title,
    Button(Button),
    Edge(Edges),
}

impl Default for Titles {
    fn default() -> Self {
        Self {
            text: Text::new(),
            list: Vec::new(),
            pressed: None,
            clicked: None,
        }
    }
}

fn picture(width: usize, paint: impl FnOnce(&mut Canvas)) -> MemoryRenderBuffer {
    let height = TITLE_HEIGHT as usize;
    let mut pixels = vec![0; width * height * 4];
    let mut touched = Vec::new();
    if let Some(mut canvas) = Canvas::new(&mut pixels, width as u32, height as u32, &mut touched) {
        paint(&mut canvas);
    }
    MemoryRenderBuffer::from_slice(
        &pixels,
        Fourcc::Argb8888,
        (width as i32, height as i32),
        1,
        Transform::Normal,
        None,
    )
}

fn draw_buttons([minimize, resize, close, awake]: [f64; 4]) -> MemoryRenderBuffer {
    picture(BUTTONS_WIDTH as usize, |canvas| {
        let middle = TITLE_HEIGHT as f32 / 2.0;
        let lights = Lights {
            hover: [minimize, resize, close].map(|hover| hover as f32),
            awake: awake as f32,
        };
        controls::draw_buttons(canvas, BUTTONS_WIDTH, middle, &lights, 1.0);
    })
}

impl Title {
    pub fn alpha(&self) -> f32 {
        self.presence.value().clamp(0.0, 1.0) as f32
    }

    pub fn roundness(&self) -> f64 {
        self.presence
            .value()
            .min(self.loose.value())
            .clamp(0.0, 1.0)
    }

    fn free(&self) -> f64 {
        f64::from(!is_filled(&self.window))
    }

    fn wanted(&self) -> f64 {
        f64::from(is_titled(&self.window))
    }

    fn moving(&self) -> bool {
        !self.presence.rests_at(self.wanted())
            || !self.loose.rests_at(self.free())
            || !self.awake.rests_at(f64::from(self.active))
            || self
                .hover
                .iter()
                .zip(BUTTONS)
                .any(|(hover, button)| !hover.rests_at(f64::from(self.pointed == Some(button))))
    }

    fn advance(&mut self, now: Duration) {
        self.presence.advance(self.wanted(), now);
        self.loose.advance(self.free(), now);
        self.awake.advance(f64::from(self.active), now);
        for (hover, button) in self.hover.iter_mut().zip(BUTTONS) {
            hover.advance(f64::from(self.pointed == Some(button)), now);
        }
        let [minimize, resize, close] = self.hover.each_ref().map(Slide::value);
        let lights = [minimize, resize, close, self.awake.value()];
        if lights != self.drawn {
            self.drawn = lights;
            self.buttons = draw_buttons(lights);
        }
    }

    fn wake(&mut self, now: Duration) {
        for slide in
            self.hover
                .iter_mut()
                .chain([&mut self.presence, &mut self.loose, &mut self.awake])
        {
            slide.wake(now);
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}

#[derive(Default)]
struct Uncrowned(Cell<bool>);

fn uncrowned(window: &Window) -> &Cell<bool> {
    &window.user_data().get_or_insert(Uncrowned::default).0
}

#[derive(Default)]
struct OwnButtons(Cell<bool>);

pub fn has_own_buttons(window: &Window) -> bool {
    window
        .user_data()
        .get_or_insert(OwnButtons::default)
        .0
        .get()
}

pub fn is_titled(window: &Window) -> bool {
    let bare = !is_filled(window) || (!is_fullscreen(window) && uncrowned(window).get());
    bare && !has_own_buttons(window)
}

pub fn below_title(frame: Rect, window: &Window) -> Rect {
    let height = if is_titled(window) { TITLE_HEIGHT } else { 0 };
    Rect::new(
        frame.loc + Point::from((0, height)),
        Size::from((frame.size.w, (frame.size.h - height).max(1))),
    )
}

pub fn title_place(content: Rect) -> Rect {
    Rect::new(
        content.loc - Point::from((0, TITLE_HEIGHT)),
        (content.size.w, TITLE_HEIGHT).into(),
    )
}

impl Titles {
    pub fn of(&self, window: &Window) -> Option<&Title> {
        self.list
            .iter()
            .find(|title| &title.window == window)
            .filter(|title| title.alpha() > 0.0)
    }

    pub fn take(&mut self, window: &Window) -> Option<Title> {
        let index = self.list.iter().position(|title| &title.window == window)?;
        Some(self.list.remove(index))
    }

    pub fn let_go(&mut self) {
        self.pressed = None;
    }

    pub fn forget(&mut self, window: &Window) {
        self.list.retain(|title| &title.window != window);
        self.pressed.take_if(|(pressed, _)| pressed == window);
        self.clicked.take_if(|(clicked, _)| clicked == window);
    }

    pub fn write_with(&mut self, font: Option<&Family>) {
        if let Some(text) = Text::open(font) {
            self.text = Some(text);
            self.repaint();
        }
    }

    pub fn repaint(&mut self) {
        for title in &mut self.list {
            title.stale = true;
            title.buttons = draw_buttons(title.drawn);
            (title.back, title.line) = (Id::new(), Id::new());
        }
    }

    pub fn moving(&self) -> bool {
        self.list.iter().any(Title::moving)
    }

    pub fn advance(&mut self, now: Duration) {
        for title in &mut self.list {
            title.advance(now);
        }
    }

    fn update(&mut self, window: &Window, name: String, active: bool, now: Duration) {
        let known = self.list.iter().position(|title| &title.window == window);
        if let Some(index) = known {
            let title = &mut self.list[index];
            title.wake(now);
            if !std::mem::take(&mut title.stale) && title.name == name && title.active == active {
                return;
            }
        }
        let label = picture(LABEL_WIDTH as usize, |canvas| {
            if let Some(text) = &mut self.text {
                let position = (TITLE_LEFT, TITLE_HEIGHT as f32 / 2.0);
                let color = if active { theme().text } else { theme().muted };
                controls::draw_title(canvas, text, &name, position, color, 1.0);
            }
        });
        match known {
            Some(index) => {
                let title = &mut self.list[index];
                (title.back, title.line) = (Id::new(), Id::new());
                (title.name, title.active, title.label) = (name, active, label);
            }
            None => {
                let mut presence = Slide::starting(now);
                presence.jump(f64::from(is_titled(window)));
                let mut loose = Slide::starting(now);
                loose.jump(f64::from(!is_filled(window)));
                let mut awake = Slide::starting(now);
                awake.jump(f64::from(active));
                let drawn = [0.0, 0.0, 0.0, awake.value()];
                self.list.push(Title {
                    window: window.clone(),
                    name,
                    active,
                    presence,
                    loose,
                    hover: [Slide::starting(now); 3],
                    pointed: None,
                    awake,
                    drawn,
                    stale: false,
                    label,
                    buttons: draw_buttons(drawn),
                    back: Id::new(),
                    line: Id::new(),
                    glass: Mark::default(),
                });
            }
        }
    }

    fn point_at(&mut self, target: Option<(&Window, Button)>, now: Duration) {
        for title in &mut self.list {
            let button = target
                .filter(|(window, _)| **window == title.window)
                .map(|(_, button)| button);
            if title.pointed != button {
                title.wake(now);
                title.pointed = button;
            }
        }
    }
}

impl Euphony {
    pub fn choose_buttons(&self, window: &Window) {
        let app_id = self.app_id_of(window);
        let own = lists::read(OWN_BUTTONS_FILE)
            .unwrap_or_default()
            .iter()
            .any(|id| id.eq_ignore_ascii_case(&app_id))
            || draws_its_own_frame(window);
        let buttons = window.user_data().get_or_insert(OwnButtons::default);
        buttons.0.set(own);
        square_edges(window);
        if let Some(toplevel) = window.toplevel().filter(|_| own) {
            decorate(toplevel, own);
        }
    }

    pub fn crown(&self, window: &Window, output: &Output) {
        let reserved = layer_map_for_output(output).non_exclusive_zone().loc.y > 0;
        uncrowned(window).set(!reserved && !self.has_horizon(output));
    }

    pub fn refresh_titles(&mut self) {
        let now = self.clock.now().into();
        let active = self.active_window();
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        for window in windows {
            if let Some(output) = self.screen_of(&window) {
                self.crown(&window, &output);
            }
            let name = self.title_of(&window);
            self.titles
                .update(&window, name, Some(&window) == active.as_ref(), now);
        }
    }

    pub fn window_under(&self, at: Point<f64, Logical>) -> Option<(Window, Hit)> {
        self.space.elements().rev().find_map(|window| {
            let place = self.space.element_geometry(window)?;
            let corner = place.loc - window.geometry().loc;
            if let Some((surface, corner)) = inlay::under(window, corner, at) {
                return Some((window.clone(), Hit::Content(surface, corner.to_f64())));
            }
            let content = window.surface_under(at - corner.to_f64(), WindowSurfaceType::ALL);
            let inside = place.to_f64().contains(at);
            let hit = match content {
                Some((surface, offset)) if inside || !is_titled(window) => {
                    Hit::Content(surface, (offset + corner).to_f64())
                }
                found => match frame_part(window, place, at) {
                    Some(hit) => hit,
                    None => {
                        let (surface, offset) = found?;
                        Hit::Content(surface, (offset + corner).to_f64())
                    }
                },
            };
            Some((window.clone(), hit))
        })
    }

    pub fn point_at_titles(&mut self, at: Point<f64, Logical>, covered: bool) {
        let target = match self.window_under(at).filter(|_| !covered) {
            Some((window, Hit::Button(button))) => Some((window, button)),
            _ => None,
        };
        let now = self.clock.now().into();
        let target = target.as_ref().map(|(window, button)| (window, *button));
        self.titles.point_at(target, now);
    }

    pub fn press_frame(&mut self, window: &Window, hit: &Hit, button: u32, now: Duration) {
        match hit {
            Hit::Content(..) => {}
            Hit::Edge(edges) => self.drag(window, Drag::Resize(*edges), button),
            Hit::Button(pressed) => self.titles.pressed = Some((window.clone(), *pressed)),
            Hit::Title => {
                let twice = self.titles.clicked.take().is_some_and(|(last, at)| {
                    &last == window && now.saturating_sub(at) < TITLE_TWICE
                });
                if twice {
                    self.fill(window, State::Maximized, !is_filled(window), None);
                } else {
                    self.titles.clicked = Some((window.clone(), now));
                    self.drag(window, Drag::Move, button);
                }
            }
        }
    }

    pub fn release_frame(&mut self, at: Point<f64, Logical>) {
        let Some((window, button)) = self.titles.pressed.take() else {
            return;
        };
        let still = matches!(
            self.window_under(at),
            Some((under, Hit::Button(released))) if under == window && released == button
        );
        if !still {
            return;
        }
        match button {
            Button::Close => self.ask_to_close(&window),
            Button::Minimize => self.minimize(&window),
            Button::Resize => self.fill(&window, State::Maximized, !is_filled(&window), None),
        }
    }
}

fn frame_part(window: &Window, place: Rect, at: Point<f64, Logical>) -> Option<Hit> {
    if !is_titled(window) {
        return None;
    }
    let title = title_place(place).to_f64();
    let frame = title.merge(place.to_f64());
    if title.contains(at) {
        let spot = at - title.loc;
        let size = (title.size.w as f32, title.size.h as f32);
        return Some(
            controls::button_at((spot.x as f32, spot.y as f32), size)
                .map_or(Hit::Title, Hit::Button),
        );
    }
    if is_filled(window) {
        return None;
    }
    let side = |at: f64, start: f64, length: f64| {
        if at < start {
            (-1, start - at)
        } else if at >= start + length {
            (1, at - start - length)
        } else {
            (0, 0.0)
        }
    };
    let (x, across) = side(at.x, frame.loc.x, frame.size.w);
    let (y, down) = side(at.y, frame.loc.y, frame.size.h);
    let grip = if snapped(window).is_some() {
        f64::from(SNAP_GAP) / 2.0
    } else {
        GRIP
    };
    let near = (x, y) != (0, 0) && across < grip && down < grip;
    near.then(|| Hit::Edge(Edges::new(x, y)))
}
