use std::{error::Error, ffi::OsStr, fs, mem::MaybeUninit, os::unix::ffi::OsStrExt};

use euphony_ui::{
    config::{
        PROFILE_FOLDER, SETTINGS_FILE, SHORTCUTS_FILE, STYLE_FILE, THEME_FILE, WALLPAPER_FILE,
    },
    dress, lists, places, settings, shortcuts,
};
use smithay::{
    output::Output,
    reexports::{
        calloop::{
            Interest, LoopHandle, Mode, PostAction,
            generic::Generic,
            timer::{TimeoutAction, Timer},
        },
        rustix::{
            fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags},
            io::Errno,
        },
    },
};

use crate::{
    config::{DRESS_DELAY, DRESS_LOGIN, SCREENS_LEFT_TO_RIGHT},
    login::Purpose,
    state::Euphony,
};

const NOTICE_BYTES: usize = 4096;
const CHANGES: WatchFlags = WatchFlags::CLOSE_WRITE
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::DELETE);

type Change = fn(&mut Euphony);
const FILES: [(&str, Change); 5] = [
    (THEME_FILE, Euphony::change_theme),
    (SETTINGS_FILE, Euphony::change_settings),
    (SHORTCUTS_FILE, Euphony::change_shortcuts),
    (STYLE_FILE, Euphony::change_style),
    (WALLPAPER_FILE, Euphony::change_wallpaper),
];

pub fn watch(
    handle: &LoopHandle<'static, Euphony>,
    purpose: Purpose,
) -> Result<(), Box<dyn Error>> {
    let mut files = Vec::new();
    for (file, change) in FILES {
        files.push((lists::locate(file).ok_or("no config directory")?, change));
    }
    let folder = files[0].0.parent().ok_or("no config directory")?;
    fs::create_dir_all(folder)?;
    let notices = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
    inotify::add_watch(&notices, folder, CHANGES)?;
    if purpose == Purpose::Desktop {
        let profile = lists::locate(PROFILE_FOLDER).ok_or("no config directory")?;
        fs::create_dir_all(&profile)?;
        inotify::add_watch(&notices, profile, CHANGES)?;
    }
    handle.insert_source(
        Generic::new(notices, Interest::READ, Mode::Level),
        move |_, notices, state| {
            let mut buffer = [MaybeUninit::uninit(); NOTICE_BYTES];
            let mut reader = inotify::Reader::new(&**notices, &mut buffer);
            let mut changed = [false; FILES.len()];
            loop {
                match reader.next() {
                    Ok(notice) => {
                        let about = notice
                            .file_name()
                            .map(|name| OsStr::from_bytes(name.to_bytes()));
                        let missed = notice.events().contains(ReadFlags::QUEUE_OVERFLOW);
                        for (changed, (file, _)) in changed.iter_mut().zip(&files) {
                            *changed |= missed || about == file.file_name();
                        }
                    }
                    Err(Errno::AGAIN) => break,
                    Err(Errno::INTR) => {}
                    Err(error) => {
                        log!("the theme and settings are no longer watched: {error}");
                        return Ok(PostAction::Remove);
                    }
                }
            }
            state.dress_login_soon();
            for (_, (_, change)) in changed.iter().zip(&files).filter(|(changed, _)| **changed) {
                change(state);
            }
            Ok(PostAction::Continue)
        },
    )?;
    Ok(())
}

fn rank(name: &str) -> (usize, String) {
    let place = SCREENS_LEFT_TO_RIGHT
        .iter()
        .position(|known| *known == name)
        .unwrap_or(SCREENS_LEFT_TO_RIGHT.len());
    (place, name.to_owned())
}

impl Euphony {
    fn dress_login_soon(&mut self) {
        if self.login.is_some() {
            return;
        }
        if let Some(timer) = self.dressing.take() {
            self.handle.remove(timer);
        }
        let timer = Timer::from_duration(DRESS_DELAY);
        let waiting = self.handle.insert_source(timer, |_, _, state| {
            state.dressing = None;
            state.dress_login();
            TimeoutAction::Drop
        });
        self.dressing = waiting.ok();
    }

    pub fn dress_login(&self) {
        if dress::wardrobe().is_some() {
            self.launch(DRESS_LOGIN);
        }
    }

    fn change_settings(&mut self) {
        let choices = settings::load();
        if choices == self.choices {
            return;
        }
        let before = std::mem::replace(&mut self.choices, choices);
        if before.screens != self.choices.screens {
            self.arrange_screens();
        }
        if before.screens_off != self.choices.screens_off {
            self.darken_when_idle(self.night_limit());
        }
        let power = |choices: &settings::Choices| {
            let waits = (choices.sleep, choices.battery_sleep);
            (choices.mode, choices.battery_mode, waits)
        };
        if power(&before) != power(&self.choices) {
            self.follow_mode();
        }
        let repeat = |choices: &settings::Choices| (choices.repeat_rate, choices.repeat_delay);
        if repeat(&before) != repeat(&self.choices)
            && let Some(keyboard) = self.seat.get_keyboard()
        {
            let (rate, delay) = repeat(&self.choices);
            keyboard.change_repeat_info(rate as i32, delay as i32);
        }
        if let Some(hardware) = &mut self.hardware {
            hardware.tune_inputs(&self.choices);
        }
        self.watchers.tell("settings\n");
        if self.wear_theme() || before.finish != self.choices.finish {
            self.watchers.tell("theme\n");
        }
    }

    fn change_shortcuts(&mut self) {
        let (shortcuts, _) = shortcuts::load();
        if shortcuts != self.shortcuts {
            self.shortcuts = shortcuts;
            self.watchers.tell("shortcuts\n");
        }
    }

    pub fn arrange_screens(&mut self) {
        let mut outputs: Vec<Output> = match &self.hardware {
            Some(hardware) => hardware.screens().collect(),
            None => self.space.outputs().cloned().collect(),
        };
        outputs.sort_by_cached_key(|output| rank(&output.name()));
        let screens: Vec<_> = outputs
            .iter()
            .map(|output| {
                let size = output
                    .current_mode()
                    .map_or((0, 0), |mode| mode.size.into());
                (output.name(), size)
            })
            .collect();
        let layout: Vec<_> = outputs
            .into_iter()
            .zip(places::arrange(&self.choices.screens, &screens))
            .map(|(output, area)| (output, (area.x, area.y).into()))
            .collect();
        self.apply_layout(&layout);
        self.settle_desks();
        self.bring_windows_home();
        self.rescue_lost_windows();
        self.fit_all_windows();
        self.redraw_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monitor_sits_left_of_the_laptop_and_unknown_screens_go_last() {
        let mut names = ["DP-1", "eDP-1", "HDMI-A-1"];
        names.sort_by_cached_key(|name| rank(name));
        assert_eq!(names, ["HDMI-A-1", "eDP-1", "DP-1"]);
    }
}
