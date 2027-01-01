use std::{
    io,
    os::{
        fd::{AsRawFd, BorrowedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    process::{Child, Command},
    sync::Arc,
    time::{Duration, Instant},
};

use smithay::{
    desktop::Window,
    reexports::{
        calloop::{
            Interest, Mode, PostAction,
            generic::Generic,
            timer::{TimeoutAction, Timer},
        },
        rustix::{
            io::{FdFlags, fcntl_setfd},
            process::{Pid, PidfdFlags, Signal, kill_process, pidfd_open},
        },
        wayland_server::{Client, DisplayHandle, Resource},
    },
    utils::SERIAL_COUNTER,
    wayland::shell::xdg::ShellClient,
    xwayland::X11Surface,
};

use crate::{
    clients::{close, x11_of},
    config::{
        CLOSE_PATIENCE, COMPONENTS, CRASH_MEMORY, CRASHES_ALLOWED, LOCKER, LOCKER_RETRY,
        LOGIN_CRASHES, OWN_LOCK_CRASHES, PANEL_PATIENCE, RETURN_DELAY,
    },
    lock::locker_look,
    state::{Euphony, Visitor, is_trusted},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ward {
    Components,
    Locker,
}

impl Ward {
    fn name(self) -> &'static str {
        match self {
            Self::Components => COMPONENTS,
            Self::Locker => "the lock screen",
        }
    }
}

#[derive(Default)]
struct Watched {
    child: Option<Child>,
    crashes: Vec<Instant>,
    returning: bool,
    gave_up: bool,
}

#[derive(Default)]
pub struct Guard {
    components: Watched,
    locker: Watched,
    unanswered: Vec<(Window, Instant)>,
}

impl Guard {
    fn watched(&self, ward: Ward) -> &Watched {
        match ward {
            Ward::Components => &self.components,
            Ward::Locker => &self.locker,
        }
    }

    fn watched_mut(&mut self, ward: Ward) -> &mut Watched {
        match ward {
            Ward::Components => &mut self.components,
            Ward::Locker => &mut self.locker,
        }
    }

    pub fn process(&self, ward: Ward) -> Option<u32> {
        self.watched(ward).child.as_ref().map(Child::id)
    }

    pub fn gave_up(&self, ward: Ward) -> bool {
        self.watched(ward).gave_up
    }

    pub fn is_idle(&self, ward: Ward) -> bool {
        let watched = self.watched(ward);
        watched.child.is_none() && !watched.returning && !watched.gave_up
    }

    pub fn calm(&mut self, ward: Ward) {
        let watched = self.watched_mut(ward);
        watched.crashes.clear();
        watched.gave_up = false;
    }

    pub fn forget(&mut self, window: &Window) {
        self.unanswered.retain(|(other, _)| other != window);
    }

    pub fn client_answered(&mut self, client: &ShellClient) {
        self.unanswered.retain(|(window, _)| {
            window
                .toplevel()
                .is_none_or(|toplevel| toplevel.client() != *client)
        });
    }

    pub fn x11_answered(&mut self, surface: &X11Surface) {
        self.unanswered
            .retain(|(window, _)| !x11_of(window, surface));
    }
}

fn return_delay(ward: Ward, crashes: usize) -> Option<Duration> {
    let earlier = u32::try_from(crashes).ok()?.checked_sub(1)?;
    match ward {
        _ if crashes <= CRASHES_ALLOWED => Some(RETURN_DELAY * 2_u32.pow(earlier)),
        Ward::Locker => Some(LOCKER_RETRY),
        Ward::Components => None,
    }
}

fn end(pid: i32) -> io::Result<()> {
    let ours = i32::try_from(std::process::id()).ok();
    let target = Some(pid)
        .filter(|pid| *pid > 1 && Some(*pid) != ours)
        .and_then(Pid::from_raw)
        .ok_or_else(|| io::Error::other("its process is unknown"))?;
    kill_process(target, Signal::KILL).map_err(Into::into)
}

fn process_of(display: &DisplayHandle, client: Option<Client>) -> Option<i32> {
    Some(client?.get_credentials(display).ok()?.pid)
}

impl Euphony {
    pub fn start(&mut self, ward: Ward) {
        let watched = self.guard.watched_mut(ward);
        if watched.child.is_some() {
            return;
        }
        watched.gave_up = false;
        if let Err(error) = self.watch(ward) {
            eprintln!("cannot start {}: {error}", ward.name());
            match ward {
                Ward::Components => self.guard.components.gave_up = true,
                Ward::Locker => {
                    self.stay_covered();
                    self.bring_back(ward);
                }
            }
        }
    }

    fn watch(&mut self, ward: Ward) -> io::Result<()> {
        let child = match ward {
            Ward::Components => self.command(COMPONENTS).spawn()?,
            Ward::Locker => self.start_locker()?,
        };
        let pid = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
        self.guard.watched_mut(ward).child = Some(child);
        let pid = pid.ok_or_else(|| io::Error::other("its process is unknown"))?;
        let ended = pidfd_open(pid, PidfdFlags::empty())?;
        self.handle
            .insert_source(
                Generic::new(ended, Interest::READ, Mode::Level),
                move |_, _, state| {
                    state.ward_ended(ward);
                    Ok(PostAction::Remove)
                },
            )
            .map_err(|error| io::Error::other(error.to_string()))?;
        Ok(())
    }

    fn start_locker(&mut self) -> io::Result<Child> {
        let (ours, theirs) = UnixStream::pair()?;
        self.display
            .insert_client(ours, Arc::new(Visitor::locker()))?;
        if self.login.is_some() {
            return self
                .locker_command(COMPONENTS, &theirs)
                .arg("login")
                .spawn();
        }
        let own = (self.guard.locker.crashes.len() < OWN_LOCK_CRASHES)
            .then(|| {
                let mut command = self.locker_command(COMPONENTS, &theirs);
                command.arg("lock").spawn().ok()
            })
            .flatten();
        match own {
            Some(child) => Ok(child),
            None => self
                .locker_command(LOCKER, &theirs)
                .args(locker_look())
                .spawn(),
        }
    }

    fn locker_command(&self, program: &str, socket: &UnixStream) -> Command {
        let mut command = self.command(program);
        let socket = socket.as_raw_fd();
        command.env("WAYLAND_SOCKET", socket.to_string());
        unsafe {
            command.pre_exec(move || {
                fcntl_setfd(BorrowedFd::borrow_raw(socket), FdFlags::empty())?;
                Ok(())
            });
        }
        command
    }

    fn is_needed(&self, ward: Ward) -> bool {
        ward == Ward::Components || self.lock.is_on() || self.lock.is_awaited()
    }

    fn ward_ended(&mut self, ward: Ward) {
        let program = ward.name();
        let needed = self.is_needed(ward);
        let watched = self.guard.watched_mut(ward);
        let Some(mut child) = watched.child.take() else {
            return;
        };
        let ended = child.wait();
        if ward == Ward::Locker && self.login_ended(ended.as_ref().ok().copied()) {
            return;
        }
        match ended {
            Ok(status) if status.success() && !needed => return,
            Ok(status) => eprintln!("{program} ended: {status}"),
            Err(error) => eprintln!("{program} ended: {error}"),
        }
        if !needed {
            return;
        }
        if ward == Ward::Locker {
            self.stay_covered();
        }
        self.bring_back(ward);
    }

    fn bring_back(&mut self, ward: Ward) {
        let program = ward.name();
        let login = self.login.is_some();
        let watched = self.guard.watched_mut(ward);
        watched
            .crashes
            .retain(|crash| crash.elapsed() < CRASH_MEMORY);
        watched.crashes.push(Instant::now());
        if login && watched.crashes.len() >= LOGIN_CRASHES {
            self.failed = true;
            self.quit();
            return;
        }
        let Some(delay) = return_delay(ward, watched.crashes.len()) else {
            eprintln!("{program} keeps ending, it is left alone until asked for");
            watched.gave_up = true;
            return;
        };
        watched.returning = true;
        let timer = Timer::from_duration(delay);
        let waiting = self.handle.insert_source(timer, move |_, _, state| {
            state.guard.watched_mut(ward).returning = false;
            if state.is_needed(ward) {
                state.start(ward);
            }
            TimeoutAction::Drop
        });
        if let Err(error) = waiting {
            eprintln!("cannot bring {program} back: {error}");
            let watched = self.guard.watched_mut(ward);
            (watched.returning, watched.gave_up) = (false, true);
        }
    }

    pub fn end_locker(&mut self) {
        if let Some(pid) = self.guard.process(Ward::Locker)
            && let Err(error) = end(i32::try_from(pid).unwrap_or_default())
        {
            eprintln!("cannot end the lock screen: {error}");
        }
    }

    pub fn retry_components(&mut self) {
        if self.guard.gave_up(Ward::Components) {
            self.guard.calm(Ward::Components);
            self.start(Ward::Components);
        }
    }

    pub fn ask_to_close(&mut self, window: &Window) {
        let waiting = self
            .guard
            .unanswered
            .iter()
            .find(|(other, _)| other == window)
            .map(|(_, since)| since.elapsed());
        match waiting {
            Some(waited) if waited >= CLOSE_PATIENCE => self.force_close(window),
            Some(_) => {}
            None => {
                use smithay::desktop::PingError::PingAlreadyPending;
                let asked = window.send_ping(SERIAL_COUNTER.next_serial());
                if matches!(asked, Ok(()) | Err(PingAlreadyPending(_))) {
                    self.guard.unanswered.push((window.clone(), Instant::now()));
                }
                close(window);
            }
        }
    }

    fn force_close(&mut self, window: &Window) {
        let name = self.app_id_of(window);
        let pid = match window.x11_surface() {
            Some(surface) => surface
                .get_client_pid()
                .ok()
                .and_then(|pid| i32::try_from(pid).ok()),
            None => process_of(
                &self.display,
                window
                    .toplevel()
                    .and_then(|toplevel| toplevel.wl_surface().client()),
            ),
        };
        match end(pid.unwrap_or_default()) {
            Ok(()) => eprintln!("ended \"{name}\", it did not answer"),
            Err(error) => eprintln!("cannot end \"{name}\": {error}"),
        }
    }

    pub fn expect_panel_to_leave(&mut self) {
        let Some(panel) = self.commanding_panel() else {
            return;
        };
        let timer = Timer::from_duration(PANEL_PATIENCE);
        let waiting = self.handle.insert_source(timer, move |_, _, state| {
            let client = panel.client().filter(is_trusted);
            if client.is_some() && state.commanding_panel().as_ref() == Some(&panel) {
                let pid = process_of(&state.display, client);
                match end(pid.unwrap_or_default()) {
                    Ok(()) => eprintln!("ended a launcher that did not close"),
                    Err(error) => eprintln!("cannot end the launcher: {error}"),
                }
            }
            TimeoutAction::Drop
        });
        if let Err(error) = waiting {
            eprintln!("cannot watch the launcher: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_return_more_slowly_until_they_stop() {
        let delay = |crashes| return_delay(Ward::Components, crashes);
        assert_eq!(delay(0), None);
        assert_eq!(delay(1), Some(RETURN_DELAY));
        assert_eq!(delay(2), Some(RETURN_DELAY * 2));
        assert!(delay(CRASHES_ALLOWED).is_some());
        assert_eq!(delay(CRASHES_ALLOWED + 1), None);
    }

    #[test]
    fn the_lock_screen_is_never_given_up() {
        let delay = |crashes| return_delay(Ward::Locker, crashes);
        assert_eq!(delay(1), Some(RETURN_DELAY));
        assert!(delay(CRASHES_ALLOWED).is_some_and(|delay| delay <= LOCKER_RETRY));
        for crashes in [CRASHES_ALLOWED + 1, 1000] {
            assert_eq!(delay(crashes), Some(LOCKER_RETRY));
        }
    }

    #[test]
    fn important_processes_are_never_ended() {
        let ours = i32::try_from(std::process::id()).unwrap();
        for pid in [-1, 0, 1, ours] {
            assert!(end(pid).is_err());
        }
    }
}
