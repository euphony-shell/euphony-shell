#[macro_use]
extern crate euphony_ui;

use std::{
    cell::RefCell,
    env,
    error::Error,
    fs::File,
    io,
    os::unix::fs::FileExt,
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use euphony_share::{PIXEL, RATE, looks, room};
use euphony_ui::remote::Remote;
use pipewire::{
    channel::{self, Sender},
    context::ContextRc,
    keys,
    main_loop::MainLoopRc,
    properties::properties,
    spa::{param::ParamType, pod::Pod, utils::Direction},
    stream::{StreamFlags, StreamRc, StreamState},
};

const PATIENCE: Duration = Duration::from_secs(5);
const PACE: Duration = Duration::from_micros(1_000_000 / RATE as u64);

enum Cue {
    Shot,
    Rested,
    Cut,
}

struct Stage {
    remote: Remote,
    film: File,
    size: (u32, u32),
    asked: Instant,
    waiting: bool,
    fresh: bool,
    streaming: bool,
    told: bool,
    resting: bool,
    rests: mpsc::Sender<Duration>,
}

fn rolling(line: &str) -> Option<((u32, u32), &str)> {
    let mut fields = line.split('\t');
    let known = fields.next() == Some("rolling");
    let size = (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
    fields.next().filter(|_| known).map(|path| (size, path))
}

impl Stage {
    fn send(&mut self, stream: &StreamRc) -> io::Result<bool> {
        let Some(mut buffer) = stream.dequeue_buffer() else {
            return Ok(false);
        };
        let stride = self.size.0 as usize * PIXEL;
        let length = stride * self.size.1 as usize;
        let data = buffer.datas_mut().first_mut();
        let data = data.ok_or_else(|| io::Error::other("a buffer has no room"))?;
        let filled = match data.data().and_then(|room| room.get_mut(..length)) {
            Some(room) => self.film.read_exact_at(room, 0),
            None => Err(io::Error::other("a buffer is too small")),
        };
        let chunk = data.chunk_mut();
        *chunk.offset_mut() = 0;
        *chunk.stride_mut() = stride as i32;
        *chunk.size_mut() = if filled.is_ok() { length as u32 } else { 0 };
        filled.map(|()| true)
    }

    fn go_on(&mut self, stream: &StreamRc) -> Result<(), Box<dyn Error>> {
        if !self.streaming || self.resting {
            return Ok(());
        }
        if self.fresh {
            if !self.send(stream)? {
                return self.rest(PACE);
            }
            self.fresh = false;
        }
        if self.waiting {
            return Ok(());
        }
        let left = PACE.saturating_sub(self.asked.elapsed());
        if !left.is_zero() {
            return self.rest(left);
        }
        self.remote.ask("next")?;
        self.asked = Instant::now();
        self.waiting = true;
        Ok(())
    }

    fn rest(&mut self, time: Duration) -> Result<(), Box<dyn Error>> {
        self.resting = true;
        Ok(self.rests.send(time)?)
    }
}

fn listen(
    answers: impl Iterator<Item = String> + Send + 'static,
    rests: mpsc::Receiver<Duration>,
    cues: Sender<Cue>,
) {
    let (watch, clock) = (cues.clone(), cues.clone());
    thread::spawn(move || {
        for time in rests {
            thread::sleep(time);
            if clock.send(Cue::Rested).is_err() {
                return;
            }
        }
    });
    thread::spawn(move || {
        for line in answers {
            match line.as_str() {
                "shot" if cues.send(Cue::Shot).is_err() => return,
                "cut" => break,
                _ => {}
            }
        }
        let _ = cues.send(Cue::Cut);
    });
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        let _ = watch.send(Cue::Cut);
    });
}

fn first_answer(mut remote: Remote, wish: &str) -> Result<(Remote, String), Box<dyn Error>> {
    let mut answers = remote.answers()?;
    let (sender, first) = mpsc::channel();
    remote.ask(&format!("share {wish}"))?;
    thread::spawn(move || sender.send(answers.next()));
    let line = first.recv_timeout(PATIENCE)?;
    Ok((remote, line.ok_or("the window manager is gone")?))
}

fn share(wish: &str) -> Result<(), Box<dyn Error>> {
    let (remote, line) = first_answer(Remote::connect()?, wish)?;
    let (size, path) = rolling(&line).ok_or("this cannot be shared now")?;
    let (rests, naps) = mpsc::channel();
    let stage = Rc::new(RefCell::new(Stage {
        film: File::open(path)?,
        size,
        asked: Instant::now(),
        waiting: false,
        fresh: false,
        streaming: false,
        told: false,
        resting: false,
        rests,
        remote,
    }));

    pipewire::init();
    let main = MainLoopRc::new(None)?;
    let context = ContextRc::new(&main, None)?;
    let core = context.connect_rc(None)?;
    let stream = StreamRc::new(
        core.clone(),
        "euphony-share",
        properties! {
            *keys::MEDIA_CLASS => "Video/Source",
            *keys::MEDIA_CATEGORY => "Capture",
            *keys::MEDIA_ROLE => "Screen",
            *keys::NODE_NAME => "euphony-share",
            *keys::NODE_DESCRIPTION => "Euphony screen sharing",
        },
    )?;

    let (cues, inbox) = channel::channel();
    let step = Rc::new({
        let (stage, stream, main) = (stage.clone(), stream.downgrade(), main.clone());
        move || {
            let gone = stream
                .upgrade()
                .map(|stream| stage.borrow_mut().go_on(&stream));
            if let Some(Err(error)) = gone {
                log!("cannot go on sharing: {error}");
                main.quit();
            }
        }
    });
    let _core_listener = core
        .add_listener_local()
        .error({
            let main = main.clone();
            move |_, _, _, words| {
                log!("PipeWire refuses: {words}");
                main.quit();
            }
        })
        .register();
    let _inbox = inbox.attach(main.loop_(), {
        let (stage, main, step) = (stage.clone(), main.clone(), step.clone());
        move |cue| {
            let mut held = stage.borrow_mut();
            match cue {
                Cue::Shot => (held.waiting, held.fresh) = (false, true),
                Cue::Rested => held.resting = false,
                Cue::Cut => return main.quit(),
            }
            drop(held);
            step();
        }
    });
    listen(stage.borrow().remote.answers()?, naps, cues);

    let _listener = stream
        .add_local_listener::<()>()
        .state_changed({
            let (stage, main) = (stage.clone(), main.clone());
            move |stream, (), _, state| {
                let mut held = stage.borrow_mut();
                held.streaming = state == StreamState::Streaming;
                match state {
                    StreamState::Paused if !held.told => {
                        held.told = true;
                        println!("node {} {} {}", stream.node_id(), held.size.0, held.size.1);
                    }
                    StreamState::Streaming => {
                        held.fresh |= !held.waiting && held.asked.elapsed() > PACE;
                        drop(held);
                        step();
                    }
                    StreamState::Error(words) => {
                        log!("the shared picture broke: {words}");
                        main.quit();
                    }
                    _ => {}
                }
            }
        })
        .param_changed(move |stream, (), id, param| {
            if id != ParamType::Format.as_raw() || param.is_none() {
                return;
            }
            let bytes = room(size);
            let told = Pod::from_bytes(&bytes).map(|pod| stream.update_params(&mut [pod]));
            if let Some(Err(error)) = told {
                log!("cannot arrange buffers: {error}");
            }
        })
        .register()?;
    let bytes = looks(size);
    let look = Pod::from_bytes(&bytes).ok_or("the picture cannot be described")?;
    stream.connect(
        Direction::Output,
        None,
        StreamFlags::DRIVER | StreamFlags::MAP_BUFFERS,
        &mut [look],
    )?;
    main.run();
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let words: Vec<String> = env::args().skip(1).collect();
    match words.as_slice() {
        [kind, name] if kind == "screen" || kind == "window" => share(&format!("{kind} {name}")),
        [every] if every == "screens" => share(every),
        _ => Err("usage: euphony-share screen NAME | screens | window ID".into()),
    }
}
