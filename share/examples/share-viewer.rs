#[macro_use]
extern crate euphony_ui;

use std::{
    cell::RefCell, collections::HashMap, env, error::Error, fs, future::poll_fn, os::fd::OwnedFd,
    pin::Pin, rc::Rc, sync::mpsc, thread, time::Instant,
};

use euphony_share::looks;
use pipewire::{
    context::ContextRc,
    keys,
    main_loop::MainLoopRc,
    properties::properties,
    spa::{pod::Pod, utils::Direction},
    stream::{StreamBox, StreamFlags, StreamState},
};
use zbus::{
    Connection, MessageStream, OwnedObjectPath, OwnedVariant, Variant, export::futures_core::Stream,
};

const DESKTOP: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CASTS: &str = "org.freedesktop.portal.ScreenCast";

type Words = HashMap<String, OwnedVariant>;
type Streams = Vec<(u32, Words)>;

struct Caller {
    connection: Connection,
    messages: MessageStream,
}

struct Seen {
    count: usize,
    begun: Instant,
}

impl Caller {
    async fn property(&self, name: &str) -> Result<u32, Box<dyn Error>> {
        let answer = self
            .connection
            .call_method(
                Some(DESKTOP),
                PATH,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(CASTS, name),
            )
            .await?;
        Ok(u32::try_from(answer.body().deserialize::<OwnedVariant>()?)?)
    }

    async fn response(&mut self) -> Result<Words, Box<dyn Error>> {
        loop {
            let messages = &mut self.messages;
            let message = poll_fn(|context| Pin::new(&mut *messages).poll_next(context)).await;
            let message = message.ok_or("the bus is gone")??;
            let header = message.header();
            if header.member().is_some_and(|name| name == "Response") {
                let (code, words): (u32, Words) = message.body().deserialize()?;
                println!("response {code}");
                return if code == 0 {
                    Ok(words)
                } else {
                    Err("this was refused".into())
                };
            }
        }
    }
}

async fn ask(kinds: u32) -> Result<(Connection, OwnedFd, u32, (i32, i32)), Box<dyn Error>> {
    let connection = Connection::session().await?;
    let mut caller = Caller {
        messages: MessageStream::from(connection.clone()),
        connection,
    };
    let known = (
        caller.property("AvailableSourceTypes").await?,
        caller.property("AvailableCursorModes").await?,
    );
    println!("offers {} {}", known.0, known.1);
    let call = caller.connection.clone();
    let options = HashMap::from([
        ("handle_token", Variant::from("one")),
        ("session_handle_token", Variant::from("viewer")),
    ]);
    call.call_method(Some(DESKTOP), PATH, Some(CASTS), "CreateSession", &options)
        .await?;
    let made = caller.response().await?;
    let session = made.get("session_handle").ok_or("no session")?;
    let session = OwnedObjectPath::try_from(String::try_from(session.clone())?)?;
    let options = HashMap::from([
        ("handle_token", Variant::from("two")),
        ("types", Variant::from(kinds)),
        ("cursor_mode", Variant::from(2_u32)),
    ]);
    let body = (&session, options);
    call.call_method(Some(DESKTOP), PATH, Some(CASTS), "SelectSources", &body)
        .await?;
    caller.response().await?;
    let options = HashMap::from([("handle_token", Variant::from("three"))]);
    let body = (&session, "", options);
    call.call_method(Some(DESKTOP), PATH, Some(CASTS), "Start", &body)
        .await?;
    let mut started = caller.response().await?;
    let streams = Streams::try_from(started.remove("streams").ok_or("no streams")?)?;
    let (node, facts) = streams.into_iter().next().ok_or("no stream")?;
    let size = facts.get("size").ok_or("no size")?.clone();
    let size: (i32, i32) = size.try_into()?;
    let options: HashMap<&str, Variant> = HashMap::new();
    let body = (&session, options);
    let answer = call
        .call_method(
            Some(DESKTOP),
            PATH,
            Some(CASTS),
            "OpenPipeWireRemote",
            &body,
        )
        .await?;
    let remote: zbus::OwnedFd = answer.body().deserialize()?;
    println!("node {node} {} {}", size.0, size.1);
    Ok((call, remote.into(), node, size))
}

fn main() -> Result<(), Box<dyn Error>> {
    let words: Vec<String> = env::args().skip(1).collect();
    let [kinds, file] = words.as_slice() else {
        return Err("usage: share-viewer KINDS FILE".into());
    };
    let file = file.clone();
    let (_call, remote, node, size) = zbus::block_on(ask(kinds.parse()?))?;
    let size = (size.0 as u32, size.1 as u32);
    pipewire::init();
    let main = MainLoopRc::new(None)?;
    let context = ContextRc::new(&main, None)?;
    let core = context.connect_fd_rc(remote, None)?;
    let stream = StreamBox::new(
        &core,
        "share-viewer",
        properties! { *keys::MEDIA_TYPE => "Video", *keys::MEDIA_CATEGORY => "Capture" },
    )?;
    let (pictures, inbox) = mpsc::channel::<Vec<u8>>();
    let keeper = thread::spawn(move || {
        let fresh = format!("{file}.new");
        while let Ok(first) = inbox.recv() {
            let last = inbox.try_iter().last().unwrap_or(first);
            let kept = fs::write(&fresh, last).and_then(|()| fs::rename(&fresh, &file));
            if let Err(error) = kept {
                log!("a picture was not kept: {error}");
            }
        }
    });
    let seen = Rc::new(RefCell::new(Seen {
        count: 0,
        begun: Instant::now(),
    }));
    let listener = stream
        .add_local_listener::<()>()
        .state_changed({
            let (seen, main) = (seen.clone(), main.clone());
            move |_, _, old, new| {
                log!("viewer: {old:?} to {new:?}");
                let ended = matches!(new, StreamState::Error(_) | StreamState::Unconnected);
                if ended || (seen.borrow().count > 0 && new == StreamState::Paused) {
                    main.quit();
                }
            }
        })
        .process({
            let seen = seen.clone();
            move |stream, _| {
                let Some(mut buffer) = stream.dequeue_buffer() else {
                    return;
                };
                let data = &mut buffer.datas_mut()[0];
                let length = data.chunk().size() as usize;
                let mut seen = seen.borrow_mut();
                if let Some(pixels) = data.data().and_then(|data| data.get(..length)) {
                    if seen.count == 0 {
                        println!("first after {:?}", seen.begun.elapsed());
                        seen.begun = Instant::now();
                    }
                    seen.count += 1;
                    let _ = pictures.send(pixels.to_vec());
                }
            }
        })
        .register()?;
    let bytes = looks(size);
    let look = Pod::from_bytes(&bytes).ok_or("no look")?;
    stream.connect(
        Direction::Input,
        Some(node),
        StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
        &mut [look],
    )?;
    main.run();
    let (count, time) = (seen.borrow().count, seen.borrow().begun.elapsed());
    println!("ended {count} {}", time.as_millis());
    drop(listener);
    keeper.join().map_err(|_| "the pictures were not kept")?;
    Ok(())
}
