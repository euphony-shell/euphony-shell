use std::{
    fs::File,
    io,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    thread,
};

use smithay::wayland::selection::{SelectionTarget, data_device::set_data_device_selection};

use crate::{config::PICTURE_KIND, state::Euphony};

#[derive(Debug, Clone)]
pub enum Clip {
    X11,
    Picture(PathBuf),
}

impl Clip {
    pub fn picture(&self) -> Option<PathBuf> {
        match self {
            Self::X11 => None,
            Self::Picture(path) => Some(path.clone()),
        }
    }
}

pub fn send(path: PathBuf, output: OwnedFd) {
    thread::spawn(move || {
        let sent =
            File::open(&path).and_then(|mut file| io::copy(&mut file, &mut File::from(output)));
        if let Err(error) = sent {
            eprintln!("cannot paste {}: {error}", path.display());
        }
    });
}

impl Euphony {
    pub fn offer_picture(&mut self, path: &Path) {
        let Some(name) = path.file_name().filter(|_| path.is_absolute()) else {
            return;
        };
        let kinds = vec![PICTURE_KIND.to_owned()];
        let clip = Clip::Picture(path.to_owned());
        set_data_device_selection::<Self>(&self.display, &self.seat, kinds.clone(), clip);
        if let Some(wm) = self.x11.wm()
            && let Err(error) = wm.new_selection(SelectionTarget::Clipboard, Some(kinds))
        {
            eprintln!("X11 windows cannot see the clipboard: {error}");
        }
        let news = format!("saved\t{}\n", name.to_string_lossy());
        self.watchers.tell(&news);
    }
}
