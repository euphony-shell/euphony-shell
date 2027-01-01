use std::{
    collections::{HashMap, VecDeque},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use zbus::{OwnedVariant, connection::Builder, interface};

use crate::{
    config::{
        NOTE_FLOOD, NOTE_FLOOD_WINDOW, NOTE_ICON, NOTE_LETTERS, NOTE_LONGEST, NOTE_PICTURE_SIDE,
        NOTE_RAW_LETTERS, NOTE_SECONDS, NOTE_SHORTEST,
    },
    guide, icons,
    image::{Image, Layout, Shrinker},
    pngs,
};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const DEFAULT_ACTION: &str = "default";
const CRITICAL: u8 = 2;

type Hints = HashMap<String, OwnedVariant>;
type Wording<'a> = (
    &'a str,
    u32,
    &'a str,
    &'a str,
    String,
    Vec<&'a str>,
    HashMap<&'a str, OwnedVariant>,
    i32,
);
type RawImage = (i32, i32, i32, bool, i32, i32, Vec<u8>);

pub struct Note {
    pub id: u32,
    pub app: String,
    pub title: String,
    pub body: String,
    pub icon: Option<Image>,
    pub lasts: Option<Duration>,
    pub opens: bool,
}

pub enum Event {
    Show(Note),
    Close(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Chosen(u32),
    Closed(u32, Reason),
}

struct Server<Report> {
    last: u32,
    recent: VecDeque<Instant>,
    report: Report,
}

pub fn serve(report: impl Fn(Event) + Send + Sync + 'static) -> mpsc::Sender<Reply> {
    let (replies, inbox) = mpsc::channel();
    thread::spawn(move || {
        let server = Server {
            last: 0,
            recent: VecDeque::new(),
            report,
        };
        let connected =
            zbus::block_on(Builder::session().name(NAME).serve_at(PATH, server).build());
        let connection = match connected {
            Ok(connection) => connection,
            Err(error) => {
                eprintln!("notifications are shown by something else: {error}");
                return;
            }
        };
        if let Err(error) = zbus::block_on(guide::join(&connection)) {
            eprintln!("folders are shown by something else: {error}");
        }
        for reply in inbox {
            let nobody = None::<&str>;
            let sent = match reply {
                Reply::Chosen(id) => zbus::block_on(connection.emit_signal(
                    nobody,
                    PATH,
                    NAME,
                    "ActionInvoked",
                    &(id, DEFAULT_ACTION),
                )),
                Reply::Closed(id, reason) => zbus::block_on(connection.emit_signal(
                    nobody,
                    PATH,
                    NAME,
                    "NotificationClosed",
                    &(id, reason as u32),
                )),
            };
            if let Err(error) = sent {
                eprintln!("an application missed the end of its notification: {error}");
            }
        }
    });
    replies
}

pub fn send(app: &'static str, icon: &'static str, title: String, body: String) {
    thread::spawn(move || {
        let told = zbus::block_on(async {
            let words = wording(app, icon, &title, &body);
            let connection = zbus::Connection::session().await?;
            connection
                .call_method(Some(NAME), PATH, Some(NAME), "Notify", &words)
                .await
        });
        if let Err(error) = told {
            eprintln!("cannot send a notification: {error}");
        }
    });
}

fn wording<'a>(app: &'a str, icon: &'a str, title: &'a str, body: &str) -> Wording<'a> {
    let body = plain_to_marked(body);
    (app, 0, icon, title, body, Vec::new(), HashMap::new(), -1)
}

fn plain_to_marked(words: &str) -> String {
    words
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[interface(name = "org.freedesktop.Notifications")]
impl<Report: Fn(Event) + Send + Sync + 'static> Server<Report> {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        app_name: String,
        replaces: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        mut hints: Hints,
        timeout: i32,
    ) -> u32 {
        let id = if replaces > 0 {
            replaces
        } else {
            self.last = self.last.wrapping_add(1).max(1);
            self.last
        };
        if crowded(&mut self.recent, Instant::now()) {
            return id;
        }
        let urgency = hints
            .get("urgency")
            .and_then(|urgency| u8::try_from(urgency).ok());
        let app = shortened(&app_name, NOTE_LETTERS).to_owned();
        let title = readable(&summary);
        (self.report)(Event::Show(Note {
            id,
            title: if title.is_empty() { app.clone() } else { title },
            app,
            body: readable(&body),
            icon: picture(&app_icon, &mut hints),
            lasts: lasts(timeout, urgency == Some(CRITICAL)),
            opens: actions.iter().step_by(2).any(|key| key == DEFAULT_ACTION),
        }));
        id
    }

    fn close_notification(&self, id: u32) {
        (self.report)(Event::Close(id));
    }

    fn get_capabilities(&self) -> Vec<&'static str> {
        vec!["body", "actions", "icon-static"]
    }

    fn get_server_information(&self) -> (&'static str, &'static str, &'static str, &'static str) {
        ("Horizon", "Euphony", env!("CARGO_PKG_VERSION"), "1.2")
    }
}

fn crowded(recent: &mut VecDeque<Instant>, now: Instant) -> bool {
    while recent
        .front()
        .is_some_and(|when| now.duration_since(*when) >= NOTE_FLOOD_WINDOW)
    {
        recent.pop_front();
    }
    if recent.len() >= NOTE_FLOOD {
        return true;
    }
    recent.push_back(now);
    false
}

pub fn shortened(text: &str, letters: usize) -> &str {
    text.char_indices()
        .nth(letters)
        .map_or(text, |(end, _)| &text[..end])
}

fn readable(text: &str) -> String {
    let clean = plain(shortened(text, NOTE_RAW_LETTERS));
    shortened(&clean, NOTE_LETTERS).to_owned()
}

fn lasts(timeout: i32, critical: bool) -> Option<Duration> {
    match u64::try_from(timeout) {
        _ if critical => None,
        Ok(0) => Some(NOTE_LONGEST),
        Ok(milliseconds) => {
            Some(Duration::from_millis(milliseconds).clamp(NOTE_SHORTEST, NOTE_LONGEST))
        }
        Err(_) => Some(NOTE_SECONDS),
    }
}

fn picture(app_icon: &str, hints: &mut Hints) -> Option<Image> {
    let drawn = ["image-data", "image_data", "icon_data"]
        .into_iter()
        .find_map(|name| hints.remove(name))
        .and_then(|raw| RawImage::try_from(raw).ok())
        .and_then(unpack);
    let mut named = |name: &str| {
        hints
            .remove(name)
            .and_then(|value| String::try_from(value).ok())
    };
    drawn.or_else(|| {
        [
            named("image-path"),
            Some(app_icon.into()),
            named("desktop-entry"),
        ]
        .into_iter()
        .flatten()
        .find_map(|name| icons::load(name.strip_prefix("file://").unwrap_or(&name)))
    })
}

fn unpack((width, height, stride, _, bits, channels, data): RawImage) -> Option<Image> {
    let side = |length: i32| {
        usize::try_from(length)
            .ok()
            .filter(|length| (1..=NOTE_PICTURE_SIDE).contains(length))
    };
    let (width, height) = (side(width)?, side(height)?);
    let (stride, channels) = (
        usize::try_from(stride).ok()?,
        usize::try_from(channels).ok()?,
    );
    let row = width.checked_mul(channels)?;
    let needed = stride.checked_mul(height - 1)?.checked_add(row)?;
    if bits != 8 || !(3..=4).contains(&channels) || stride < row || data.len() < needed {
        return None;
    }
    let layout = Layout {
        swapped: true,
        opaque: false,
    };
    let limit = (NOTE_ICON * 2.0, NOTE_ICON * 2.0);
    let mut shrinker = Shrinker::new((width as u32, height as u32), layout, limit)?;
    let mut line = Vec::with_capacity(width);
    for start in (0..height).map(|y| y * stride) {
        line.clear();
        for pixel in data.get(start..start + row)?.chunks_exact(channels) {
            let alpha = pixel.get(3).copied().unwrap_or(255);
            line.push(pngs::premultiply(&[pixel[0], pixel[1], pixel[2], alpha]));
        }
        shrinker.add(&line);
    }
    shrinker.done()
}

fn plain(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let tag = &rest[start + 1..];
        let is_tag = tag.starts_with(|first: char| first == '/' || first.is_ascii_alphabetic());
        match tag.find('>').filter(|_| is_tag) {
            Some(end) => {
                clean.push_str(&rest[..start]);
                rest = &tag[end + 1..];
            }
            None => {
                clean.push_str(&rest[..=start]);
                rest = tag;
            }
        }
    }
    clean.push_str(rest);
    for (code, letter) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ] {
        clean = clean.replace(code, letter);
    }
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_removed_but_the_words_stay() {
        assert_eq!(
            plain("<b>Hi</b>  &amp; <a href=\"x\">bye</a>\n"),
            "Hi & bye"
        );
        assert_eq!(plain("1 < 2 and 3 > 2"), "1 < 2 and 3 > 2");
        assert_eq!(plain("&amp;lt;"), "&lt;");
        assert_eq!(plain("broken <b"), "broken <b");
    }

    #[test]
    fn own_words_have_the_shape_everybody_expects() {
        use zbus::zvariant::DynamicType;
        let words = wording("Momento", "", "Saved", "a < b");
        assert_eq!(words.signature().to_string(), "(susssasa{sv}i)");
        assert_eq!(words.4, "a &lt; b");
    }

    #[test]
    fn urgent_notes_wait_and_others_leave() {
        assert_eq!(lasts(1000, true), None);
        assert_eq!(lasts(-1, false), Some(NOTE_SECONDS));
        assert_eq!(lasts(1, false), Some(NOTE_SHORTEST));
        assert_eq!(lasts(0, false), Some(NOTE_LONGEST));
        assert_eq!(lasts(i32::MAX, false), Some(NOTE_LONGEST));
    }

    #[test]
    fn broken_pictures_are_refused() {
        let good = (2, 1, 8, true, 8, 4, vec![255; 8]);
        assert!(unpack(good).is_some());
        assert!(unpack((2, 2, 8, true, 8, 4, vec![255; 9])).is_none());
        assert!(unpack((-1, 1, 8, true, 8, 4, vec![255; 8])).is_none());
        assert!(unpack((2, 1, 2, true, 8, 4, vec![255; 8])).is_none());
        assert!(unpack((0, 0, 0, true, 8, 4, vec![])).is_none());
        let unpadded = (2, 2, 12, true, 8, 4, vec![255; 20]);
        assert!(unpack(unpadded).is_some());
    }

    #[test]
    fn pictures_are_checked_before_any_room_is_taken() {
        let wide = NOTE_PICTURE_SIDE as i32 + 1;
        assert!(unpack((wide, 1, wide * 4, true, 8, 4, vec![255; 64])).is_none());
        assert!(unpack((i32::MAX, i32::MAX, i32::MAX, true, 8, 4, vec![255; 64])).is_none());
        assert!(unpack((4, 4, 16, true, 8, 4, vec![255; 16])).is_none());
        assert!(unpack((2, 2, i32::MAX, true, 8, 4, vec![255; 64])).is_none());
    }

    #[test]
    fn long_words_are_cut_short() {
        let long = "é".repeat(NOTE_RAW_LETTERS * 2);
        assert_eq!(readable(&long).chars().count(), NOTE_LETTERS);
        assert_eq!(readable("<b>short</b>"), "short");
        assert_eq!(shortened("abc", 2), "ab");
        assert_eq!(shortened("ab", 5), "ab");
    }

    #[test]
    fn a_flood_of_notes_is_held_back() {
        let mut recent = VecDeque::new();
        let start = Instant::now();
        for _ in 0..NOTE_FLOOD {
            assert!(!crowded(&mut recent, start));
        }
        assert!(crowded(&mut recent, start));
        assert!(!crowded(&mut recent, start + NOTE_FLOOD_WINDOW));
    }
}
