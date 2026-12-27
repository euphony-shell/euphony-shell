use std::{
    env,
    error::Error,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use euphony_core::{
    brush::Brush,
    config::{LEAST_WINDOW, WINDOW},
    settings,
    view::{ID, NAME, Start, View},
};
use euphony_ui::app_window::{self, Shape};

const SHAPE: Shape = Shape {
    title: NAME,
    id: ID,
    alone: false,
    size: WINDOW,
    least: LEAST_WINDOW,
    page: None,
};

fn read() -> Result<Start, Box<dyn Error>> {
    let mut start = Start::default();
    let mut words = env::args_os().skip(1);
    while let Some(word) = words.next() {
        match word.to_str() {
            Some("--folder") => {
                let folder = words.next().ok_or("--folder needs a folder")?;
                start.folder = Some(PathBuf::from(folder));
            }
            Some("--") => start.words = words.by_ref().collect(),
            _ => return Err("usage: euphony-core [--folder FOLDER] [-- PROGRAM ...]".into()),
        }
    }
    Ok(start)
}

fn main() -> Result<(), Box<dyn Error>> {
    let start = read()?;
    let choices = settings::load();
    let brush = Brush::open(choices.font.as_ref(), choices.size).ok_or("no usable font found")?;
    let failed = Arc::new(AtomicBool::new(false));
    let told = failed.clone();
    let shape = Shape {
        size: choices.window,
        ..SHAPE
    };
    app_window::run(&shape, |wake| {
        View::new(start, brush, wake, told).remembering(choices)
    })?;
    if failed.load(Ordering::Relaxed) {
        return Err("the shell did not start".into());
    }
    Ok(())
}
