use cosmic_text::Weight;

use crate::{
    app::{App, Key, Point, Screen, Turn},
    apps,
    finder::Seen,
    form::{Form, Kind, Place},
    icons,
    image::Picture,
    live::every_screen,
    screens::title,
    scroll::Scroll,
    sheet::{Frame, Sheet},
    spring::Spring,
    text::{Align, Text},
    theme::{ground, theme},
    widgets::{Icon, button, fit, icon_sized, style},
};

const MARGIN: f32 = 24.0;
const TITLE: f32 = 36.0;
const HINT: f32 = 60.0;
const TOP: f32 = 84.0;
const ROW: f32 = 54.0;
const RADIUS: f32 = 12.0;
const SIGN: f32 = 32.0;
const FOOT: f32 = 68.0;
const BUTTON: (f32, f32) = (92.0, 34.0);
const CHOSEN: f32 = 0.24;
const WARM: f32 = 0.06;
const QUIET: f32 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Row(usize),
    Cancel,
    Share,
}

struct Offer {
    wish: String,
    name: String,
    detail: String,
    sign: Option<Picture>,
    chosen: Spring,
}

pub struct Sharing {
    words: String,
    screens: bool,
    offers: Vec<Offer>,
    chosen: Option<String>,
    form: Form<Spot>,
    scroll: Scroll,
    size: (f32, f32),
    awake: Spring,
    ready: Spring,
    stale: bool,
    answer: Option<String>,
    closed: bool,
}

impl Sharing {
    pub fn new(asker: &str, screens: bool, windows: Vec<Seen>) -> Self {
        let apps = apps::installed();
        let app = |id: &str| apps.iter().find(|app| app.matches(id));
        let offers = windows.into_iter().map(|window| {
            let app = app(&window.app);
            let name = app.map_or(window.app.as_str(), |app| &app.name);
            let titled = !window.title.trim().is_empty();
            Offer {
                wish: format!("window {}", window.id),
                name: if titled { &window.title } else { name }.to_owned(),
                detail: name.to_owned(),
                sign: app.and_then(icons::of_app).map(Picture::new),
                chosen: Spring::default(),
            }
        });
        let words = app(asker).filter(|_| !asker.is_empty());
        Self {
            words: words.map_or("Share your screen".into(), |app| {
                format!("Share with {}", app.name)
            }),
            screens,
            offers: offers.collect(),
            chosen: None,
            form: Form::default(),
            scroll: Scroll::default(),
            size: (0.0, 0.0),
            awake: Spring::default(),
            ready: Spring::default(),
            stale: true,
            answer: None,
            closed: false,
        }
    }

    fn room(&self) -> f32 {
        (self.size.1 - TOP - FOOT).max(ROW)
    }

    fn lay(&mut self) {
        let across = self.size.0 - MARGIN * 2.0;
        let mut places = Vec::new();
        for index in 0..self.offers.len() {
            let frame = [MARGIN, TOP + index as f32 * ROW, across, ROW - 4.0];
            let place = Place::new(frame, RADIUS);
            places.push((Spot::Row(index), Kind::Drawn, place));
        }
        let top = self.size.1 - FOOT + (FOOT - BUTTON.1) / 2.0;
        let right = self.size.0 - MARGIN - BUTTON.0;
        let still = |x: f32| Place::new([x, top, BUTTON.0, BUTTON.1], BUTTON.1 / 2.0).still();
        let cancel = still(right - BUTTON.0 - 10.0);
        places.push((Spot::Cancel, Kind::Button("Cancel"), cancel));
        places.push((Spot::Share, Kind::Button("Share"), still(right)));
        self.form.lay(places);
        self.scroll.fit(self.offers.len() as f32 * ROW, self.room());
        self.form.scrolled(self.scroll.offset());
    }

    fn choose(&mut self, index: usize) {
        for (place, offer) in self.offers.iter_mut().enumerate() {
            offer.chosen.set_target(f32::from(place == index));
        }
        self.chosen = self.offers.get(index).map(|offer| offer.wish.clone());
        self.ready.set_target(f32::from(self.chosen.is_some()));
    }

    fn act(&mut self, spot: Spot) {
        match spot {
            Spot::Row(index) => self.choose(index),
            Spot::Cancel => self.closed = true,
            Spot::Share => self.share(),
        }
    }

    fn share(&mut self) {
        if self.chosen.is_some() {
            self.answer = self.chosen.take();
            self.closed = true;
        }
    }

    fn over(&self, at: Point) -> bool {
        (TOP..TOP + self.room()).contains(&at.1) || at.1 > self.size.1 - FOOT
    }

    fn reveal(&mut self, spot: Option<Spot>) {
        if let Some(Spot::Row(index)) = spot {
            let top = index as f32 * ROW;
            self.scroll.reveal(top, top + ROW);
        }
    }

    fn draw_offer(&self, sheet: &mut Sheet, index: usize) {
        let (offer, theme) = (&self.offers[index], theme());
        let Some(frame) = self.form.frame(Spot::Row(index)) else {
            return;
        };
        let [x, y, across, down] = frame;
        let heat = self.form.heat(Spot::Row(index)) * WARM;
        sheet.panel(frame, RADIUS, theme.text, heat);
        let chosen = offer.chosen.value.clamp(0.0, 1.0) * CHOSEN;
        sheet.panel(frame, RADIUS, theme.accent, chosen);
        let middle = y + down / 2.0;
        let sign: Frame = [x + 12.0, middle - SIGN / 2.0, SIGN, SIGN];
        match &offer.sign {
            Some(picture) => sheet.picture(picture, fit(sign, &picture.image, 1.0), 0.0, 1.0),
            None => {
                let center = (sign[0] + SIGN / 2.0, middle);
                icon_sized(sheet, Icon::Screens, center, 1.4, (theme.text, 0.9));
            }
        }
        let (left, room) = (x + SIGN + 26.0, across - SIGN - 40.0);
        let look = style(13.5, Weight::SEMIBOLD, theme.text, Align::Start);
        sheet.text_within(&offer.name, (left, middle - 9.0), look, room, 1.0);
        let look = style(12.0, Weight::MEDIUM, theme.muted, Align::Start);
        sheet.text_within(&offer.detail, (left, middle + 10.0), look, room, 1.0);
    }

    pub fn answer(&self) -> Option<&str> {
        self.answer.as_deref()
    }
}

impl Drop for Sharing {
    fn drop(&mut self) {
        if let Some(answer) = self.answer() {
            println!("{answer}");
        }
    }
}

impl App for Sharing {
    fn arrange(&mut self, _: &mut Text) {
        if std::mem::take(&mut self.stale) {
            self.lay();
        }
    }

    fn draw(&self, sheet: &mut Sheet) {
        let theme = theme();
        let whole = [0.0, 0.0, self.size.0, self.size.1];
        sheet.panel(whole, 0.0, ground(self.awake.value), 1.0);
        let room = self.size.0 - MARGIN * 2.0;
        let look = style(18.0, Weight::SEMIBOLD, theme.text, Align::Start);
        sheet.text_within(&self.words, (MARGIN, TITLE), look, room, 1.0);
        let look = style(12.5, Weight::MEDIUM, theme.muted, Align::Start);
        let hint = "Choose what it may see. You can stop it from the notch.";
        sheet.text_within(hint, (MARGIN, HINT), look, room, 1.0);
        if self.offers.is_empty() {
            let look = style(13.5, Weight::MEDIUM, theme.muted, Align::Center);
            let place = (self.size.0 / 2.0, TOP + self.room() / 2.0);
            sheet.text("There is no window to share", place, look, 1.0);
        }
        sheet.within([0.0, TOP, self.size.0, self.room()], |sheet| {
            let shift = sheet.shift;
            sheet.shift.1 -= self.scroll.offset().round();
            for index in 0..self.offers.len() {
                self.draw_offer(sheet, index);
            }
            sheet.shift = shift;
        });
        for (spot, words, ready) in [
            (Spot::Cancel, "Cancel", 1.0),
            (Spot::Share, "Share", self.ready.value.clamp(0.0, 1.0)),
        ] {
            if let Some(frame) = self.form.frame(spot) {
                let opacity = QUIET + (1.0 - QUIET) * ready;
                button(sheet, frame, words, self.form.heat(spot) * ready, opacity);
            }
        }
        self.form.draw_ring(sheet);
    }

    fn step(&mut self, elapsed: f32) {
        self.awake.step(elapsed);
        self.ready.step(elapsed);
        self.scroll.step(elapsed);
        self.form.scrolled(self.scroll.offset());
        self.form.step(elapsed);
        for offer in &mut self.offers {
            offer.chosen.step(elapsed);
        }
    }

    fn settled(&self) -> bool {
        self.awake.settled()
            && self.ready.settled()
            && self.scroll.settled()
            && self.form.settled()
            && self.offers.iter().all(|offer| offer.chosen.settled())
    }

    fn closed(&self) -> bool {
        self.closed
    }

    fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
        self.stale = true;
    }

    fn activate(&mut self, active: bool) {
        self.awake.set_target(f32::from(active));
    }

    fn screens_changed(&mut self, screens: &[Screen]) {
        if !self.screens {
            return;
        }
        self.offers
            .retain(|offer| offer.wish.starts_with("window "));
        let count = screens.len();
        let screens = screens.iter().map(|screen| Offer {
            wish: format!("screen {}", screen.name),
            name: match title(&screen.name) {
                "Laptop" => "Laptop screen".into(),
                other => format!("Screen {other}"),
            },
            detail: format!("{} × {}", screen.area.width, screen.area.height),
            sign: None,
            chosen: Spring::default(),
        });
        let every = (count > 1).then(|| Offer {
            wish: "screens".into(),
            name: every_screen(count).into(),
            detail: "In one picture".into(),
            sign: None,
            chosen: Spring::default(),
        });
        self.offers
            .splice(0..0, screens.chain(every).collect::<Vec<_>>());
        let wish = self.chosen.take();
        let kept = self
            .offers
            .iter()
            .position(|offer| Some(&offer.wish) == wish.as_ref());
        self.choose(kept.unwrap_or(usize::MAX));
        self.stale = true;
    }

    fn point(&mut self, at: Option<Point>) {
        let at = at.filter(|at| self.over(*at));
        self.form.point(at);
    }

    fn press(&mut self, at: Point) {
        if self.over(at)
            && let Some((spot, _)) = self.form.press(at)
        {
            self.act(spot);
        }
    }

    fn press_twice(&mut self, at: Point) {
        self.press(at);
        if at.1 < self.size.1 - FOOT {
            self.share();
        }
    }

    fn release(&mut self) {
        self.form.release();
    }

    fn scroll(&mut self, turn: Turn) {
        self.scroll.turn(turn);
    }

    fn key(&mut self, key: Key) {
        match key {
            Key::Close => self.closed = true,
            Key::Next | Key::Down | Key::Right => {
                let next = self.form.advance(true, |_| true);
                self.reveal(next);
            }
            Key::Previous | Key::Up | Key::Left => {
                let next = self.form.advance(false, |_| true);
                self.reveal(next);
            }
            Key::Press | Key::Space => {
                if let Some(spot) = self.form.focus() {
                    self.act(spot);
                    if key == Key::Press && matches!(spot, Spot::Row(_)) {
                        self.share();
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{desk::Desk, places::Area};

    fn desk(screens: bool, count: usize) -> Desk<Sharing> {
        let window = |index: usize| Seen {
            id: format!("w{index}"),
            app: "nothing-installed".into(),
            title: format!("Window {index}"),
        };
        let mut sharing = Sharing::new("", screens, (0..count).map(window).collect());
        sharing.screens_changed(&[Screen {
            name: "eDP-1".into(),
            area: Area {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
        }]);
        let mut desk = Desk::new(sharing);
        desk.resize((480, 460));
        desk
    }

    fn middle(desk: &Desk<Sharing>, spot: Spot) -> Point {
        let [x, y, across, down] = desk.app.form.frame(spot).unwrap();
        (x + across / 2.0, y + down / 2.0)
    }

    #[test]
    fn nothing_is_shared_before_it_is_chosen() {
        let mut desk = desk(true, 2);
        desk.click(middle(&desk, Spot::Share));
        assert!(!desk.app.closed() && desk.app.answer().is_none());
        desk.click(middle(&desk, Spot::Row(1)));
        assert!(!desk.app.closed());
        desk.click(middle(&desk, Spot::Share));
        assert!(desk.app.closed());
        assert_eq!(desk.app.answer(), Some("window w0"));
    }

    #[test]
    fn leaving_shares_nothing() {
        let mut one = desk(true, 1);
        one.click(middle(&one, Spot::Row(0)));
        one.keys(&[Key::Close]);
        assert!(one.app.closed() && one.app.answer().is_none());
        let mut two = desk(true, 1);
        two.click(middle(&two, Spot::Row(0)));
        two.click(middle(&two, Spot::Cancel));
        assert!(two.app.closed() && two.app.answer().is_none());
    }

    #[test]
    fn the_keyboard_is_enough_and_screens_can_be_left_out() {
        let mut desk = desk(true, 0);
        desk.keys(&[Key::Down, Key::Press]);
        assert_eq!(desk.app.answer(), Some("screen eDP-1"));
        let mut windows = self::desk(false, 30);
        windows.keys(&[Key::Up, Key::Up, Key::Up, Key::Press]);
        assert_eq!(windows.app.answer(), Some("window w29"));
        assert!(self::desk(false, 0).app.offers.is_empty());
    }

    #[test]
    fn several_screens_can_be_shared_together() {
        let mut desk = desk(true, 1);
        let screen = |name: &str, x: i32| Screen {
            name: name.into(),
            area: Area::new((x, 0), (1920, 1080)),
        };
        desk.app
            .screens_changed(&[screen("eDP-1", 0), screen("HDMI-A-1", 1920)]);
        desk.rest();
        desk.click(middle(&desk, Spot::Row(2)));
        desk.click(middle(&desk, Spot::Share));
        assert_eq!(desk.app.answer(), Some("screens"));
    }

    #[test]
    fn a_new_screen_never_changes_the_choice() {
        let mut desk = desk(true, 2);
        desk.click(middle(&desk, Spot::Row(2)));
        desk.app.screens_changed(&[]);
        desk.rest();
        desk.click(middle(&desk, Spot::Share));
        assert_eq!(desk.app.answer(), Some("window w1"));
    }
}
