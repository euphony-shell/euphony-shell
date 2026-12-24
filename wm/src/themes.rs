use std::{error::Error, ffi::OsStr, fs, mem::MaybeUninit, os::unix::ffi::OsStrExt};

use euphony_ui::{
    config::THEME_FILE,
    lists,
    theme::{self, Theme},
};
use smithay::reexports::{
    calloop::{Interest, LoopHandle, Mode, PostAction, generic::Generic},
    rustix::{
        fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags},
        io::Errno,
    },
};

use crate::{motion::Slide, state::Euphony};

const NOTICE_BYTES: usize = 4096;

pub struct Themes {
    from: Theme,
    to: Theme,
    share: Slide,
}

impl Themes {
    pub fn new() -> Self {
        let theme = theme::load();
        theme::set(theme);
        let mut share = Slide::default();
        share.jump(1.0);
        Self {
            from: theme,
            to: theme,
            share,
        }
    }

    pub fn moving(&self) -> bool {
        !self.share.rests_at(1.0)
    }
}

impl Default for Themes {
    fn default() -> Self {
        Self::new()
    }
}

pub fn watch(handle: &LoopHandle<'static, Euphony>) -> Result<(), Box<dyn Error>> {
    let file = lists::locate(THEME_FILE).ok_or("no config directory")?;
    let folder = file.parent().ok_or("no config directory")?;
    fs::create_dir_all(folder)?;
    let notices = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
    inotify::add_watch(
        &notices,
        folder,
        WatchFlags::CLOSE_WRITE | WatchFlags::MOVED_TO | WatchFlags::DELETE,
    )?;
    let name = file.file_name().map(OsStr::to_owned);
    handle.insert_source(
        Generic::new(notices, Interest::READ, Mode::Level),
        move |_, notices, state| {
            let mut buffer = [MaybeUninit::uninit(); NOTICE_BYTES];
            let mut reader = inotify::Reader::new(&**notices, &mut buffer);
            let mut changed = false;
            loop {
                match reader.next() {
                    Ok(notice) => {
                        let about = notice
                            .file_name()
                            .map(|name| OsStr::from_bytes(name.to_bytes()));
                        changed |= about == name.as_deref()
                            || notice.events().contains(ReadFlags::QUEUE_OVERFLOW);
                    }
                    Err(Errno::AGAIN) => break,
                    Err(Errno::INTR) => {}
                    Err(error) => {
                        eprintln!("the theme file is no longer watched: {error}");
                        return Ok(PostAction::Remove);
                    }
                }
            }
            if changed {
                state.change_theme();
            }
            Ok(PostAction::Continue)
        },
    )?;
    Ok(())
}

impl Euphony {
    fn change_theme(&mut self) {
        let to = theme::load();
        if to == self.themes.to {
            return;
        }
        self.themes.from = theme::theme();
        self.themes.to = to;
        self.themes.share = Slide::starting(self.clock.now().into());
        self.watchers.tell("theme\n");
        self.redraw_all();
    }

    pub fn advance_theme(&mut self) {
        if !self.themes.moving() {
            return;
        }
        self.themes.share.advance(1.0, self.clock.now().into());
        let share = self.themes.share.value().clamp(0.0, 1.0) as f32;
        theme::set(theme::blend(self.themes.from, self.themes.to, share));
        self.gallery.repaint(!self.themes.moving());
        self.titles.repaint();
        self.refresh_titles();
    }
}
