use std::{
    collections::HashMap,
    env,
    io::{self, BufRead, BufReader},
    os::unix::process::CommandExt,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
};

use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Variant, interface};

use crate::{config::SHARER, later::Later};

const NAME: &str = "org.freedesktop.impl.portal.desktop.euphony";
const PATH: &str = "/org/freedesktop/portal/desktop";
const DESKTOP: &str = "org.freedesktop.portal.Desktop";
const CASTS: &str = "org.freedesktop.portal.ScreenCast";
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
const SESSION: &str = "org.freedesktop.impl.portal.Session";
pub const SCREENS: u32 = 1;
pub const WINDOWS: u32 = 2;
const DRAWN_POINTER: u32 = 2;
const DONE: u32 = 0;
const REFUSED: u32 = 1;
const FAILED: u32 = 2;

type Words = HashMap<String, OwnedVariant>;
type Answer = (u32, Words);

#[derive(Default)]
struct Share {
    kinds: u32,
    line: Option<ChildStdin>,
}

#[derive(Clone, Default)]
struct Shares(Arc<Mutex<HashMap<OwnedObjectPath, Share>>>);

#[derive(Clone, Default)]
struct Asking(Arc<Mutex<Option<Child>>>);

struct Portal {
    shares: Shares,
}

struct Session {
    path: OwnedObjectPath,
    shares: Shares,
}

struct Request {
    asking: Asking,
}

#[derive(Debug, PartialEq, Eq)]
struct Node {
    id: u32,
    size: (i32, i32),
}

impl Shares {
    fn lock(&self) -> MutexGuard<'_, HashMap<OwnedObjectPath, Share>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Asking {
    fn lock(&self) -> MutexGuard<'_, Option<Child>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn serve() {
    thread::spawn(|| {
        let joined = zbus::block_on(async {
            let portal = Portal {
                shares: Shares::default(),
            };
            let connection = zbus::connection::Builder::session()
                .serve_at(PATH, portal)
                .name(NAME)
                .build()
                .await?;
            Ok::<_, zbus::Error>(connection)
        });
        match joined {
            Ok(connection) => {
                match zbus::block_on(was_missed(&connection)) {
                    Ok(true) => wake_portal(),
                    Ok(false) => {}
                    Err(error) => eprintln!("screens may not be shared: {error}"),
                }
                loop {
                    thread::park();
                }
            }
            Err(error) => eprintln!("screens are shared by something else: {error}"),
        }
    });
}

async fn was_missed(connection: &Connection) -> zbus::Result<bool> {
    let there: bool = connection
        .call_method(Some(BUS), BUS_PATH, Some(BUS), "NameHasOwner", &DESKTOP)
        .await?
        .body()
        .deserialize()?;
    if !there {
        return Ok(false);
    }
    let known = connection
        .call_method(
            Some(DESKTOP),
            PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(CASTS, "AvailableSourceTypes"),
        )
        .await;
    let known = known.and_then(|answer| answer.body().deserialize::<OwnedVariant>());
    Ok(known.ok().and_then(|kinds| u32::try_from(kinds).ok()) == Some(0))
}

fn wake_portal() {
    let woken = Command::new("systemctl")
        .args(["--user", "try-restart", "xdg-desktop-portal.service"])
        .stdin(Stdio::null())
        .status();
    if let Err(error) = woken {
        eprintln!("cannot start the portal again: {error}");
    }
}

impl Node {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.trim().split(' ');
        if fields.next() != Some("node") {
            return None;
        }
        Some(Self {
            id: fields.next()?.parse().ok()?,
            size: (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?),
        })
    }
}

fn number(words: &Words, name: &str) -> Option<u32> {
    u32::try_from(words.get(name)?).ok()
}

fn first_line(output: impl io::Read) -> String {
    let mut line = String::new();
    let _ = BufReader::new(output).read_line(&mut line);
    line.trim_end().to_owned()
}

fn choose(asking: &Asking, kinds: u32, app: &str) -> io::Result<Option<(u32, String)>> {
    let mut child = Command::new(env::current_exe()?)
        .args(["share", &kinds.to_string(), app])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let output = child.stdout.take();
    *asking.lock() = Some(child);
    let chosen = output.map(first_line).unwrap_or_default();
    if let Some(mut child) = asking.lock().take() {
        child.wait()?;
    }
    let kind = match chosen.split_once(' ') {
        Some(("screen", _)) => SCREENS,
        Some(("window", _)) => WINDOWS,
        None if chosen == "screens" => SCREENS,
        _ => return Ok(None),
    };
    Ok((kind & kinds != 0).then_some((kind, chosen)))
}

fn begin(chosen: &str) -> io::Result<(Child, Node)> {
    let own = env::current_exe()?;
    let mut child = Command::new(own.with_file_name(SHARER))
        .args(chosen.splitn(2, ' '))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let line = child.stdout.take().map(first_line).unwrap_or_default();
    match Node::parse(&line) {
        Some(node) => Ok((child, node)),
        None => {
            drop(child.stdin.take());
            child.wait()?;
            Err(io::Error::other("there is no picture to share"))
        }
    }
}

fn start(
    shares: &Shares,
    connection: &Connection,
    session: &OwnedObjectPath,
    asking: &Asking,
    app: &str,
) -> io::Result<Option<Words>> {
    let Some(kinds) = shares.lock().get(session).map(|share| share.kinds) else {
        return Err(io::Error::other("nothing was asked for"));
    };
    let Some((kind, chosen)) = choose(asking, kinds, app)? else {
        return Ok(None);
    };
    let (mut child, node) = begin(&chosen)?;
    let line = child.stdin.take();
    match shares.lock().get_mut(session) {
        Some(share) => share.line = line,
        None => drop(line),
    }
    let (shares, connection, path) = (shares.clone(), connection.clone(), session.clone());
    thread::spawn(move || {
        if let Err(error) = child.wait() {
            eprintln!("cannot follow a shared screen: {error}");
        }
        if shares.lock().remove(&path).is_some() {
            let nobody = None::<&str>;
            let told =
                zbus::block_on(connection.emit_signal(nobody, &path, SESSION, "Closed", &()));
            if let Err(error) = told {
                eprintln!("an application missed the end of its screen: {error}");
            }
            let _ = zbus::block_on(connection.object_server().remove::<Session, _>(&path));
        }
    });
    let facts = HashMap::from([
        ("size", Variant::from(node.size)),
        ("source_type", Variant::from(kind)),
    ]);
    let streams = Variant::from(vec![(node.id, facts)]);
    let streams = OwnedVariant::try_from(streams).map_err(io::Error::other)?;
    Ok(Some(HashMap::from([("streams".into(), streams)])))
}

#[interface(name = "org.freedesktop.impl.portal.ScreenCast")]
impl Portal {
    async fn create_session(
        &self,
        _handle: ObjectPath<'_>,
        session_handle: OwnedObjectPath,
        _app_id: String,
        _options: Words,
        #[zbus(connection)] connection: &Connection,
    ) -> zbus::fdo::Result<Answer> {
        let session = Session {
            path: session_handle.clone(),
            shares: self.shares.clone(),
        };
        let kept = Share {
            kinds: SCREENS,
            line: None,
        };
        self.shares.lock().insert(session_handle.clone(), kept);
        connection
            .object_server()
            .at(session_handle, session)
            .await?;
        Ok((DONE, Words::new()))
    }

    fn select_sources(
        &self,
        _handle: ObjectPath<'_>,
        session_handle: OwnedObjectPath,
        _app_id: String,
        options: Words,
    ) -> Answer {
        let kinds = number(&options, "types").unwrap_or(SCREENS) & (SCREENS | WINDOWS);
        match self.shares.lock().get_mut(&session_handle) {
            Some(share) if kinds != 0 => {
                share.kinds = kinds;
                (DONE, Words::new())
            }
            _ => (FAILED, Words::new()),
        }
    }

    async fn start(
        &self,
        handle: OwnedObjectPath,
        session_handle: OwnedObjectPath,
        app_id: String,
        _parent_window: String,
        _options: Words,
        #[zbus(connection)] connection: &Connection,
    ) -> zbus::fdo::Result<Answer> {
        let (asking, answer) = (Asking::default(), Later::default());
        let request = Request {
            asking: asking.clone(),
        };
        let server = connection.object_server();
        server.at(&handle, request).await?;
        let (shares, later) = (self.shares.clone(), answer.clone());
        let own = connection.clone();
        thread::spawn(move || {
            later.finish(start(&shares, &own, &session_handle, &asking, &app_id));
        });
        let answer = answer.await;
        server.remove::<Request, _>(&handle).await?;
        Ok(match answer {
            Ok(Some(words)) => (DONE, words),
            Ok(None) => (REFUSED, Words::new()),
            Err(error) => {
                eprintln!("cannot share a screen: {error}");
                (FAILED, Words::new())
            }
        })
    }

    #[zbus(property)]
    fn available_source_types(&self) -> u32 {
        SCREENS | WINDOWS
    }

    #[zbus(property)]
    fn available_cursor_modes(&self) -> u32 {
        DRAWN_POINTER
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        3
    }
}

#[interface(name = "org.freedesktop.impl.portal.Session")]
impl Session {
    async fn close(&self, #[zbus(connection)] connection: &Connection) -> zbus::fdo::Result<()> {
        self.shares.lock().remove(&self.path);
        let server = connection.object_server();
        server.remove::<Self, _>(&self.path).await?;
        Ok(())
    }

    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        1
    }
}

#[interface(name = "org.freedesktop.impl.portal.Request")]
impl Request {
    fn close(&self) {
        if let Some(child) = &mut *self.asking.lock()
            && let Err(error) = child.kill()
        {
            eprintln!("cannot take back a question: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_answer_names_a_node() {
        let node = Node {
            id: 42,
            size: (1920, 1080),
        };
        assert_eq!(Node::parse("node 42 1920 1080\n"), Some(node));
        for line in ["", "node", "node 42 1920", "node x 1 1", "path 42 1 1"] {
            assert_eq!(Node::parse(line), None, "{line}");
        }
    }
}
