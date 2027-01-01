use std::{
    collections::HashMap,
    future::poll_fn,
    path::PathBuf,
    pin::Pin,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use zbus::{
    Connection, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant,
    connection::Builder, export::futures_core::Stream, message::Type,
};

use crate::{
    config::{ART_PIXELS, PLAYER_FILE, PLAYER_PATIENCE, SEEK_PATIENCE, SONG_LETTERS},
    image::Image,
    lists,
    notes::shortened,
    paths, sites,
    text::capitalized,
    wallpaper::{self, QUICK},
};

const PLAYERS: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const NO_SONG: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
const REPEATER: &str = "org.mpris.MediaPlayer2.playerctld";

type Properties = HashMap<String, OwnedVariant>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    Previous,
    Toggle,
    Next,
    Look,
    Pick(u32),
    Seek(u32, Duration),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub art: Option<PathBuf>,
}

#[derive(Clone)]
pub struct Track {
    pub key: u32,
    pub players: Vec<(u32, String)>,
    pub song: Song,
    pub art: Option<Image>,
    pub playing: bool,
    pub goes_back: bool,
    pub goes_on: bool,
    pub seeks: bool,
    pub length: Option<Duration>,
    pub place: Option<(Duration, Instant)>,
}

enum Heard {
    Ready,
    Wish(Wish),
    Owner(String, String),
    Changed(String, Properties),
    Moved,
    Lost,
}

#[derive(Default)]
struct Player {
    key: u32,
    app: String,
    name: String,
    owner: String,
    song: Song,
    playing: bool,
    stopped: bool,
    goes_back: bool,
    goes_on: bool,
    seeks: bool,
    length: Option<Duration>,
    id: Option<OwnedObjectPath>,
    site: Option<String>,
}

struct Desk {
    connection: Connection,
    players: Vec<Player>,
    met: u32,
    current: Option<u32>,
    sought: Option<(Duration, Instant)>,
    art: (Option<PathBuf>, Option<Image>),
}

impl Track {
    pub fn app(&self) -> &str {
        let player = self.players.iter().find(|(key, _)| *key == self.key);
        player.map_or("", |(_, app)| app)
    }

    pub fn passed(&self) -> Option<Duration> {
        let (place, since) = self.place?;
        let moved = if self.playing {
            since.elapsed()
        } else {
            Duration::ZERO
        };
        let passed = place + moved;
        Some(self.length.map_or(passed, |length| passed.min(length)))
    }
}

impl Wish {
    fn method(self) -> Option<&'static str> {
        match self {
            Self::Previous => Some("Previous"),
            Self::Toggle => Some("PlayPause"),
            Self::Next => Some("Next"),
            Self::Look | Self::Pick(_) | Self::Seek(..) => None,
        }
    }
}

impl Player {
    fn learn(&mut self, properties: Properties) {
        for (name, value) in properties {
            match name.as_str() {
                "PlaybackStatus" => {
                    let status = String::try_from(value).unwrap_or_default();
                    self.playing = status == "Playing";
                    self.stopped = status == "Stopped";
                }
                "CanGoNext" => self.goes_on = bool::try_from(value).unwrap_or(false),
                "CanGoPrevious" => self.goes_back = bool::try_from(value).unwrap_or(false),
                "CanSeek" => self.seeks = bool::try_from(value).unwrap_or(false),
                "Metadata" => {
                    if let Ok(mut metadata) = Properties::try_from(value) {
                        let id = metadata.remove("mpris:trackid");
                        let id = id.and_then(|id| OwnedObjectPath::try_from(id).ok());
                        self.id = id.filter(|id| id.as_str() != NO_SONG);
                        let address = metadata.remove("xesam:url");
                        let address = address.and_then(|it| String::try_from(it).ok());
                        let browser = sites::is_browser(&short_name(&self.name));
                        self.site = address.and_then(|it| sites::name(&it, browser));
                        (self.song, self.length) = read_song(metadata);
                    }
                }
                _ => {}
            }
        }
    }

    fn label(&self) -> &str {
        self.site.as_deref().unwrap_or(&self.app)
    }

    fn is_worth_showing(&self) -> bool {
        !self.stopped && !self.song.title.is_empty()
    }
}

fn one_line(words: &str, letters: usize) -> String {
    let words = shortened(words, letters).split_whitespace();
    words.collect::<Vec<_>>().join(" ")
}

fn read_song(mut metadata: Properties) -> (Song, Option<Duration>) {
    let mut words = |name: &str| {
        metadata
            .remove(name)
            .and_then(|value| String::try_from(value).ok())
            .unwrap_or_default()
    };
    let line = |words: &str| one_line(words, SONG_LETTERS);
    let title = line(&words("xesam:title"));
    let art = words("mpris:artUrl");
    let art = art
        .strip_prefix("file://")
        .filter(|path| path.starts_with('/'))
        .map(paths::decode);
    let artists = metadata
        .remove("xesam:artist")
        .and_then(|value| Vec::<String>::try_from(value).ok())
        .unwrap_or_default();
    let length = metadata.remove("mpris:length").and_then(|value| {
        let signed = i64::try_from(&*value).ok();
        signed
            .and_then(|length| u64::try_from(length).ok())
            .or_else(|| u64::try_from(&*value).ok())
    });
    let song = Song {
        title,
        artist: line(&artists.join(", ")),
        art,
    };
    let length = length.filter(|length| *length > 0);
    (song, length.map(Duration::from_micros))
}

pub fn serve(report: impl Fn(Option<Track>) + Send + 'static) -> mpsc::Sender<Wish> {
    let (wishes, wished) = mpsc::channel();
    let (tell, heard) = mpsc::channel();
    let teller = tell.clone();
    thread::spawn(move || {
        for wish in wished {
            if teller.send(Heard::Wish(wish)).is_err() {
                return;
            }
        }
    });
    thread::spawn(move || {
        let desk = match zbus::block_on(Desk::open(&tell)) {
            Ok(desk) => desk,
            Err(error) => {
                eprintln!("music cannot be followed: {error}");
                return;
            }
        };
        desk.follow(&heard, report);
    });
    wishes
}

pub(crate) struct Messages(MessageStream);

impl Messages {
    pub(crate) async fn next(&mut self) -> Option<Message> {
        loop {
            let message = poll_fn(|context| Pin::new(&mut self.0).poll_next(context)).await?;
            match message {
                Ok(message) if message.message_type() == Type::Signal => return Some(message),
                _ => {}
            }
        }
    }
}

pub(crate) async fn hear(
    connection: &Connection,
    rules: &[MatchRule<'_>],
) -> zbus::Result<Messages> {
    let messages = Messages(MessageStream::from(connection.clone()));
    for rule in rules {
        let rule = rule.to_string();
        connection
            .call_method(Some(BUS), BUS_PATH, Some(BUS), "AddMatch", &rule)
            .await?;
    }
    Ok(messages)
}

async fn listen(connection: Connection, rules: Vec<MatchRule<'static>>, tell: mpsc::Sender<Heard>) {
    let mut messages = match hear(&connection, &rules).await {
        Ok(messages) => messages,
        Err(error) => {
            eprintln!("music cannot be followed: {error}");
            return;
        }
    };
    if tell.send(Heard::Ready).is_err() {
        return;
    }
    while let Some(message) = messages.next().await {
        let heard = understand(&message);
        if heard.is_some_and(|heard| tell.send(heard).is_err()) {
            return;
        }
    }
    let _ = tell.send(Heard::Lost);
}

fn understand(message: &Message) -> Option<Heard> {
    let header = message.header();
    let sender = header.sender()?.to_string();
    let body = message.body();
    match header.member()?.as_str() {
        "NameOwnerChanged" if sender == BUS => {
            let (name, _, owner): (String, String, String) = body.deserialize().ok()?;
            is_player(&name).then_some(Heard::Owner(name, owner))
        }
        "PropertiesChanged" => {
            let (interface, changed, _): (String, Properties, Vec<String>) =
                body.deserialize().ok()?;
            (interface == PLAYER).then_some(Heard::Changed(sender, changed))
        }
        "Seeked" => Some(Heard::Moved),
        _ => None,
    }
}

fn is_player(name: &str) -> bool {
    let ours = name.strip_prefix(PLAYERS);
    ours.is_some_and(|rest| rest.starts_with('.')) && name != REPEATER
}

impl Desk {
    async fn open(tell: &mpsc::Sender<Heard>) -> zbus::Result<Self> {
        let connection = Builder::session()
            .method_timeout(PLAYER_PATIENCE)
            .build()
            .await?;
        let owners = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(BUS)
            .member("NameOwnerChanged")
            .arg0ns(PLAYERS)
            .build()?;
        let changes = MatchRule::builder()
            .msg_type(Type::Signal)
            .path(PATH)
            .build()?;
        let rules = vec![owners.to_owned(), changes.to_owned()];
        let (heard, tell) = (connection.clone(), tell.clone());
        thread::spawn(move || zbus::block_on(listen(heard, rules, tell)));
        Ok(Self {
            connection,
            players: Vec::new(),
            met: 0,
            current: None,
            sought: None,
            art: (None, None),
        })
    }

    fn follow(mut self, inbox: &mpsc::Receiver<Heard>, report: impl Fn(Option<Track>)) {
        loop {
            let first = match self.sought {
                Some((_, since)) => {
                    let left = SEEK_PATIENCE.saturating_sub(since.elapsed());
                    inbox.recv_timeout(left)
                }
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match first {
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => self.sought = None,
                Ok(_) => {}
            }
            for heard in first.into_iter().chain(inbox.try_iter()) {
                match heard {
                    Heard::Ready => self.meet_everyone(),
                    Heard::Owner(name, owner) => self.meet(name, owner),
                    Heard::Changed(owner, changed) => self.learn(&owner, changed),
                    Heard::Wish(Wish::Pick(key)) => self.pick(key),
                    Heard::Wish(Wish::Seek(key, place)) => self.seek(key, place),
                    Heard::Wish(wish) => self.carry_out(wish),
                    Heard::Moved => self.sought = None,
                    Heard::Lost => {
                        report(None);
                        return;
                    }
                }
            }
            self.settle();
            report(self.track());
        }
    }

    fn settle(&mut self) {
        let picked = picked();
        let chosen = choose(&self.players, picked.as_deref(), self.current);
        if chosen != self.current {
            self.sought = None;
        }
        self.current = chosen;
    }

    fn meet_everyone(&mut self) {
        let answer = zbus::block_on(self.connection.call_method(
            Some(BUS),
            BUS_PATH,
            Some(BUS),
            "ListNames",
            &(),
        ));
        let names = answer.and_then(|answer| answer.body().deserialize::<Vec<String>>());
        for name in names.unwrap_or_default() {
            if is_player(&name) {
                let owner = zbus::block_on(self.connection.call_method(
                    Some(BUS),
                    BUS_PATH,
                    Some(BUS),
                    "GetNameOwner",
                    &name,
                ));
                if let Ok(owner) = owner.and_then(|owner| owner.body().deserialize::<String>()) {
                    self.meet(name, owner);
                }
            }
        }
    }

    fn meet(&mut self, name: String, owner: String) {
        self.players.retain(|player| player.name != name);
        if owner.is_empty() {
            return;
        }
        let known = zbus::block_on(self.connection.call_method(
            Some(owner.as_str()),
            PATH,
            Some(PROPERTIES),
            "GetAll",
            &PLAYER,
        ));
        self.met += 1;
        let mut player = Player {
            key: self.met,
            app: self.app_name(&name, &owner),
            name,
            owner,
            ..Player::default()
        };
        if let Ok(known) = known.and_then(|known| known.body().deserialize::<Properties>()) {
            player.learn(known);
        }
        if player.playing {
            self.players.push(player);
        } else {
            self.players.insert(0, player);
        }
    }

    fn learn(&mut self, owner: &str, changed: Properties) {
        let Some(index) = self.players.iter().position(|player| player.owner == owner) else {
            return;
        };
        let was_playing = self.players[index].playing;
        let song = self.players[index].song.clone();
        self.players[index].learn(changed);
        if self.players[index].song != song {
            self.sought = None;
        }
        if self.players[index].playing && !was_playing {
            let player = self.players.remove(index);
            self.players.push(player);
        }
    }

    fn app_name(&self, name: &str, owner: &str) -> String {
        let answer = zbus::block_on(self.connection.call_method(
            Some(owner),
            PATH,
            Some(PROPERTIES),
            "Get",
            &(PLAYERS, "Identity"),
        ));
        let told = answer.and_then(|answer| answer.body().deserialize::<OwnedVariant>());
        let told = told.ok().and_then(|told| String::try_from(told).ok());
        let told = told.map(|told| one_line(&told, SONG_LETTERS));
        told.filter(|told| !told.is_empty())
            .unwrap_or_else(|| short_name(name))
    }

    fn chosen(&self) -> Option<&Player> {
        self.players
            .iter()
            .find(|player| Some(player.key) == self.current && player.is_worth_showing())
    }

    fn pick(&mut self, key: u32) {
        let Some(player) = self.players.iter().find(|player| player.key == key) else {
            return;
        };
        if let Some(file) = lists::runtime(PLAYER_FILE)
            && let Err(error) = lists::write_to(&file, std::slice::from_ref(&player.name))
        {
            eprintln!("the picked player cannot be remembered: {error}");
        }
    }

    fn carry_out(&self, wish: Wish) {
        let (Some(player), Some(method)) = (self.chosen(), wish.method()) else {
            return;
        };
        let asked = zbus::block_on(self.connection.call_method(
            Some(player.owner.as_str()),
            PATH,
            Some(PLAYER),
            method,
            &(),
        ));
        if let Err(error) = asked {
            eprintln!("the music player did not answer: {error}");
        }
    }

    fn seek(&mut self, key: u32, place: Duration) {
        let Some(player) = self.chosen().filter(|it| it.key == key && it.seeks) else {
            return;
        };
        let micros = |place: Duration| i64::try_from(place.as_micros()).unwrap_or(i64::MAX);
        let owner = Some(player.owner.as_str());
        let asked = if let Some(id) = &player.id {
            let body = (id, micros(place));
            let call = self
                .connection
                .call_method(owner, PATH, Some(PLAYER), "SetPosition", &body);
            zbus::block_on(call)
        } else {
            let Some(now) = self.position(player) else {
                return;
            };
            let away = micros(place) - micros(now);
            let call = self
                .connection
                .call_method(owner, PATH, Some(PLAYER), "Seek", &away);
            zbus::block_on(call)
        };
        match asked {
            Ok(_) => self.sought = Some((place, Instant::now())),
            Err(error) => eprintln!("the music player did not answer: {error}"),
        }
    }

    fn position(&self, player: &Player) -> Option<Duration> {
        let answer = zbus::block_on(self.connection.call_method(
            Some(player.owner.as_str()),
            PATH,
            Some(PROPERTIES),
            "Get",
            &(PLAYER, "Position"),
        ));
        let value = answer.ok()?.body().deserialize::<OwnedVariant>().ok()?;
        let place = i64::try_from(&*value).ok()?;
        u64::try_from(place).ok().map(Duration::from_micros)
    }

    fn track(&mut self) -> Option<Track> {
        let player = self.chosen()?;
        let place = self
            .sought
            .or_else(|| Some((self.position(player)?, Instant::now())));
        let art =
            (player.song.art != self.art.0).then(|| player.song.art.as_deref().and_then(draw_art));
        let players = names(&self.players);
        let mut track = Track {
            key: player.key,
            players,
            song: player.song.clone(),
            art: None,
            playing: player.playing,
            goes_back: player.goes_back,
            goes_on: player.goes_on,
            seeks: player.seeks,
            length: player.length,
            place,
        };
        if let Some(art) = art {
            self.art = (track.song.art.clone(), art);
        }
        track.art = self.art.1.clone();
        Some(track)
    }
}

fn names(players: &[Player]) -> Vec<(u32, String)> {
    let shown = || players.iter().filter(|it| it.is_worth_showing());
    let name = |player: &Player| {
        let same = shown().filter(|it| it.label() == player.label()).count();
        let name = if same > 1 {
            &player.app
        } else {
            player.label()
        };
        (player.key, name.to_owned())
    };
    let mut names: Vec<_> = shown().map(name).collect();
    names.sort_unstable_by_key(|(key, _)| *key);
    names
}

fn picked() -> Option<String> {
    lists::read_from(&lists::runtime(PLAYER_FILE)?)?
        .into_iter()
        .next()
}

fn choose(players: &[Player], picked: Option<&str>, current: Option<u32>) -> Option<u32> {
    let shown = || players.iter().rev().filter(|it| it.is_worth_showing());
    let current = || shown().find(|player| Some(player.key) == current);
    shown()
        .find(|player| Some(player.name.as_str()) == picked)
        .or_else(|| current().filter(|player| player.playing))
        .or_else(|| shown().find(|player| player.playing))
        .or_else(current)
        .or_else(|| shown().next())
        .map(|player| player.key)
}

fn short_name(name: &str) -> String {
    let rest = name.strip_prefix(PLAYERS).unwrap_or(name);
    let rest = rest.trim_start_matches('.');
    capitalized(rest.split('.').next().unwrap_or(rest))
}

fn draw_art(path: &std::path::Path) -> Option<Image> {
    let pixels = wallpaper::cover(path, (ART_PIXELS, ART_PIXELS), QUICK).ok()?;
    let solid = |&[b, g, r, _]: &[u8; 4]| [b, g, r, 255];
    Some(Image {
        pixels: pixels.as_chunks::<4>().0.iter().map(solid).collect(),
        width: ART_PIXELS as usize,
        height: ART_PIXELS as usize,
    })
}

#[cfg(test)]
mod tests {
    use zbus::Variant;

    use super::*;

    fn properties(pairs: Vec<(&str, Variant<'static>)>) -> Properties {
        let owned = |value: Variant<'static>| OwnedVariant::try_from(value).unwrap();
        pairs
            .into_iter()
            .map(|(name, value)| (name.to_owned(), owned(value)))
            .collect()
    }

    #[test]
    fn a_song_is_read_and_a_faraway_picture_is_left_alone() {
        let (song, length) = read_song(properties(vec![
            ("xesam:title", "Clair\n de Lune".into()),
            ("xesam:artist", vec!["Debussy", "Ravel"].into()),
            ("mpris:artUrl", "file:///tmp/my%20art.png".into()),
            ("mpris:length", 300_000_000_i64.into()),
        ]));
        assert_eq!(song.title, "Clair de Lune");
        assert_eq!(song.artist, "Debussy, Ravel");
        assert_eq!(song.art, Some("/tmp/my art.png".into()));
        assert_eq!(length, Some(Duration::from_secs(300)));
        let (song, length) = read_song(properties(vec![
            ("mpris:artUrl", "https://example.com/art.png".into()),
            ("mpris:length", (-1_i64).into()),
        ]));
        assert_eq!((song, length), (Song::default(), None));
    }

    #[test]
    fn an_endless_title_is_cut() {
        let endless = "é".repeat(SONG_LETTERS * 3);
        let (song, _) = read_song(properties(vec![
            ("xesam:title", endless.clone().into()),
            ("xesam:artist", vec![endless; 3].into()),
        ]));
        assert_eq!(song.title.chars().count(), SONG_LETTERS);
        assert_eq!(song.artist.chars().count(), SONG_LETTERS);
    }

    #[test]
    fn only_real_players_count() {
        assert!(is_player("org.mpris.MediaPlayer2.vlc"));
        assert!(!is_player("org.mpris.MediaPlayer2"));
        assert!(!is_player(REPEATER));
    }

    #[test]
    fn a_stopped_or_nameless_player_is_not_shown() {
        let mut player = Player::default();
        player.learn(properties(vec![("PlaybackStatus", "Playing".into())]));
        assert!(player.playing && !player.is_worth_showing());
        player.song.title = "Song".into();
        assert!(player.is_worth_showing());
        player.learn(properties(vec![("PlaybackStatus", "Stopped".into())]));
        assert!(!player.playing && !player.is_worth_showing());
    }

    #[test]
    fn a_browser_is_told_by_the_site_that_plays() {
        let player = |key: u32, app: &str, address: &'static str| {
            let mut player = Player {
                key,
                app: app.into(),
                name: format!("org.mpris.MediaPlayer2.{}.instance1", app.to_lowercase()),
                ..Player::default()
            };
            player.learn(properties(vec![(
                "Metadata",
                HashMap::from([
                    ("xesam:title".to_owned(), Variant::from("Song")),
                    ("xesam:url".to_owned(), Variant::from(address)),
                ])
                .into(),
            )]));
            player
        };
        let told = |players: &[Player]| -> Vec<String> {
            names(players).into_iter().map(|(_, name)| name).collect()
        };
        let firefox = player(1, "Firefox", "https://open.spotify.com/lyrics");
        let vlc = player(2, "VLC", "file:///home/song.mp3");
        assert_eq!(told(&[firefox, vlc]), ["Spotify", "VLC"]);
        let firefox = player(1, "Firefox", "https://www.youtube.com/watch");
        let brave = player(2, "Brave", "https://www.youtube.com/watch");
        assert_eq!(told(&[firefox, brave]), ["Firefox", "Brave"]);
    }

    #[test]
    fn a_picked_player_stays_until_it_ends() {
        let player = |key: u32, name: &str, playing| Player {
            key,
            name: name.into(),
            playing,
            song: Song {
                title: "Song".into(),
                ..Song::default()
            },
            ..Player::default()
        };
        let mut players = vec![player(1, "spotify", true), player(2, "brave", true)];
        assert_eq!(choose(&players, None, None), Some(2));
        assert_eq!(choose(&players, None, Some(1)), Some(1));
        assert_eq!(choose(&players, Some("spotify"), Some(2)), Some(1));
        players[0].playing = false;
        assert_eq!(choose(&players, None, Some(1)), Some(2));
        assert_eq!(choose(&players, Some("spotify"), Some(1)), Some(1));
        players[0].stopped = true;
        assert_eq!(choose(&players, Some("spotify"), Some(1)), Some(2));
        players[1].playing = false;
        assert_eq!(choose(&players, None, Some(2)), Some(2));
        assert_eq!(choose(&[], Some("spotify"), Some(2)), None);
    }

    #[test]
    fn a_player_without_a_name_is_told_by_its_address() {
        assert_eq!(short_name("org.mpris.MediaPlayer2.vlc"), "Vlc");
        let long = "org.mpris.MediaPlayer2.brave.instance12";
        assert_eq!(short_name(long), "Brave");
    }

    #[test]
    fn a_paused_song_stands_still_and_never_passes_its_end() {
        let mut track = Track {
            key: 1,
            players: Vec::new(),
            song: Song::default(),
            art: None,
            playing: false,
            goes_back: true,
            goes_on: true,
            seeks: true,
            length: Some(Duration::from_secs(60)),
            place: Instant::now()
                .checked_sub(Duration::from_secs(90))
                .map(|since| (Duration::from_secs(10), since)),
        };
        assert_eq!(track.passed(), Some(Duration::from_secs(10)));
        track.playing = true;
        assert_eq!(track.passed(), track.length);
    }
}
