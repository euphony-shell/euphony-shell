#[macro_use]
extern crate euphony_ui;

mod backdrop;
mod capture;
mod lock_window;
mod momento_window;
mod notch_window;
mod orbit_window;

use std::{env, error::Error, path};

use euphony_ui::{
    app_window::{self, Shape},
    dress, finder,
    greeter::Greeter,
    index::Index,
    momento::Purpose,
    palette::{self, Palette},
    photo::{self, Photo},
    pictures, portal,
    reader::Reader,
    sharing::Sharing,
    symmetry::{self, Symmetry},
};
use smithay_client_toolkit::reexports::client::Connection;

const SYMMETRY: Shape = Shape {
    title: "Symmetry",
    id: "euphony-symmetry",
    alone: true,
    size: (860, 560),
    least: (480, 360),
    page: None,
};

const CANVAS: Shape = Shape {
    title: "Canvas",
    id: "euphony-canvas",
    ..SYMMETRY
};

const INDEX: Shape = Shape {
    title: "Index",
    id: "euphony-index",
    alone: true,
    size: (1080, 660),
    least: (480, 420),
    page: None,
};

const PICKER: Shape = Shape {
    title: "Choose a picture",
    id: "euphony-picker",
    size: (960, 600),
    ..INDEX
};

const SHARING: Shape = Shape {
    title: "Share",
    id: "euphony-sharing",
    alone: false,
    size: (480, 460),
    least: (380, 320),
    page: None,
};

const POETICS: Shape = Shape {
    title: "Poetics",
    id: "euphony-poetics",
    alone: false,
    size: (980, 680),
    least: (420, 320),
    page: None,
};

fn main() -> Result<(), Box<dyn Error>> {
    match env::args().nth(1).as_deref() {
        None => notch_window::run(),
        Some("orbit") => orbit_window::run(),
        Some("lock") => lock_window::lock(),
        Some("login") => match env::args().nth(2).as_deref() {
            None => lock_window::login(),
            Some("cancel") => Ok(Greeter::open()?.cancel()?),
            Some("dress") => Ok(dress::run()?),
            Some(_) => Err("usage: euphony-ui login [cancel | dress]".into()),
        },
        Some("unlock") => Ok(euphony_ui::remote::Remote::unlock()?),
        Some("momento") => {
            let words: Vec<String> = env::args().skip(2).collect();
            let (screen, purpose) = match words.as_slice() {
                [film, screen] if film == "film" => (screen, Purpose::Film { sound: true }),
                [screen] => (screen, Purpose::Picture),
                _ => return Err("usage: euphony-ui momento [film] SCREEN".into()),
            };
            momento_window::run(screen.clone(), purpose)
        }
        Some("film") => euphony_ui::film::run(&env::args().skip(2).collect::<Vec<_>>()),
        Some("share") => {
            let words: Vec<String> = env::args().skip(2).collect();
            let [kinds, app] = words.as_slice() else {
                return Err("usage: euphony-ui share KINDS APPLICATION".into());
            };
            let kinds: u32 = kinds.parse()?;
            let windows = if kinds & portal::WINDOWS == 0 {
                Vec::new()
            } else {
                finder::windows(&Connection::connect_to_env()?)?
            };
            let screens = kinds & portal::SCREENS != 0;
            app_window::run(&SHARING, |_| Sharing::new(app, screens, windows))
        }
        Some("canvas") => {
            let page = env::args().nth(2);
            let shape = Shape {
                page: page.as_deref().and_then(palette::door),
                ..CANVAS
            };
            app_window::run(&shape, |wake| Palette::new(wake, shape.page))
        }
        Some("index") => {
            let start = env::args_os().nth(2).map(path::absolute).transpose()?;
            let alone = start.is_none();
            let shape = Shape { alone, ..INDEX };
            app_window::run(&shape, |wake| Index::new(wake, start))
        }
        Some("pick") => {
            let start = env::args_os().nth(2).map(path::absolute).transpose()?;
            let start = start.or_else(pictures::folder);
            app_window::run(&PICKER, |wake| Index::picker(wake, start))
        }
        Some("poetics") => {
            let start = env::args_os().nth(2).map(path::absolute).transpose()?;
            let start = start
                .or_else(pictures::folder)
                .ok_or("usage: euphony-ui poetics FILE")?;
            if photo::shows(&start) {
                return app_window::run(&POETICS, |wake| Photo::new(wake, &start));
            }
            let shape = Shape {
                size: (860, 700),
                ..POETICS
            };
            app_window::run(&shape, |wake| Reader::new(wake, start))
        }
        Some("symmetry") => {
            let page = env::args().nth(2);
            let shape = Shape {
                page: page.as_deref().and_then(symmetry::door),
                ..SYMMETRY
            };
            app_window::run(&shape, |wake| Symmetry::new(wake, shape.page))
        }
        Some("start") => euphony_ui::apps::start(&env::args().nth(2).unwrap_or_default()),
        Some("updates") => euphony_ui::updates::run(),
        Some("mode") => Ok(euphony_ui::modes::follow(env::args().nth(2))?),
        Some("sleep") => Ok(euphony_ui::modes::sleep()?),
        Some(other) => Err(format!("unknown command: {other}").into()),
    }
}
