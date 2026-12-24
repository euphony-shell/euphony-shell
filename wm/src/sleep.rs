use std::{
    cell::Cell,
    ffi::{CStr, c_char, c_int, c_void},
    io,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    ptr::null_mut,
};

use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction, generic::Generic};

use crate::state::Euphony;

#[repr(C)]
struct Bus(c_void);
#[repr(C)]
struct Message(c_void);

type Handler = extern "C" fn(*mut Message, *mut c_void, *mut c_void) -> c_int;

#[link(name = "systemd")]
unsafe extern "C" {
    fn sd_bus_open_system(bus: *mut *mut Bus) -> c_int;
    fn sd_bus_flush_close_unref(bus: *mut Bus) -> *mut Bus;
    fn sd_bus_get_fd(bus: *mut Bus) -> c_int;
    fn sd_bus_process(bus: *mut Bus, message: *mut *mut Message) -> c_int;
    fn sd_bus_match_signal(
        bus: *mut Bus,
        slot: *mut *mut c_void,
        sender: *const c_char,
        path: *const c_char,
        interface: *const c_char,
        member: *const c_char,
        handler: Handler,
        data: *mut c_void,
    ) -> c_int;
    fn sd_bus_call_method(
        bus: *mut Bus,
        destination: *const c_char,
        path: *const c_char,
        interface: *const c_char,
        member: *const c_char,
        error: *mut c_void,
        reply: *mut *mut Message,
        types: *const c_char,
        ...
    ) -> c_int;
    fn sd_bus_message_read(message: *mut Message, types: *const c_char, ...) -> c_int;
    fn sd_bus_message_unref(message: *mut Message) -> *mut Message;
}

const LOGIND: &CStr = c"org.freedesktop.login1";
const PATH: &CStr = c"/org/freedesktop/login1";
const MANAGER: &CStr = c"org.freedesktop.login1.Manager";

pub struct SleepWatch {
    bus: *mut Bus,
    news: Box<Cell<Option<bool>>>,
    brake: Option<OwnedFd>,
}

extern "C" fn on_prepare(message: *mut Message, data: *mut c_void, _error: *mut c_void) -> c_int {
    let mut sleeping: c_int = 0;
    let news = unsafe { &*data.cast::<Cell<Option<bool>>>() };
    if unsafe { sd_bus_message_read(message, c"b".as_ptr(), &raw mut sleeping) } >= 0 {
        news.set(Some(sleeping != 0));
    }
    0
}

fn check(result: c_int) -> io::Result<c_int> {
    if result < 0 {
        Err(io::Error::from_raw_os_error(-result))
    } else {
        Ok(result)
    }
}

impl SleepWatch {
    pub fn start(handle: &LoopHandle<'static, Euphony>) -> io::Result<Self> {
        let mut bus = null_mut();
        check(unsafe { sd_bus_open_system(&mut bus) })?;
        let mut watch = Self {
            bus,
            news: Box::new(Cell::new(None)),
            brake: None,
        };
        check(unsafe {
            sd_bus_match_signal(
                bus,
                null_mut(),
                LOGIND.as_ptr(),
                PATH.as_ptr(),
                MANAGER.as_ptr(),
                c"PrepareForSleep".as_ptr(),
                on_prepare,
                (&raw const *watch.news).cast_mut().cast(),
            )
        })?;
        watch.hold()?;
        let fd =
            unsafe { BorrowedFd::borrow_raw(check(sd_bus_get_fd(bus))?) }.try_clone_to_owned()?;
        handle
            .insert_source(
                Generic::new(fd, Interest::READ, Mode::Level),
                |_, _, state| {
                    state.hear_about_sleep();
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|error| io::Error::other(error.to_string()))?;
        Ok(watch)
    }

    pub fn hold(&mut self) -> io::Result<()> {
        let mut reply = null_mut();
        check(unsafe {
            sd_bus_call_method(
                self.bus,
                LOGIND.as_ptr(),
                PATH.as_ptr(),
                MANAGER.as_ptr(),
                c"Inhibit".as_ptr(),
                null_mut(),
                &mut reply,
                c"ssss".as_ptr(),
                c"sleep".as_ptr(),
                c"Euphony Shell".as_ptr(),
                c"Screens must stop first".as_ptr(),
                c"delay".as_ptr(),
            )
        })?;
        let mut fd: c_int = -1;
        let read = check(unsafe { sd_bus_message_read(reply, c"h".as_ptr(), &raw mut fd) });
        let brake = read.and_then(|_| {
            unsafe { BorrowedFd::borrow_raw(fd) }
                .as_fd()
                .try_clone_to_owned()
        });
        unsafe { sd_bus_message_unref(reply) };
        self.brake = Some(brake?);
        Ok(())
    }

    pub fn release(&mut self) {
        self.brake = None;
    }

    pub fn news(&mut self) -> io::Result<Option<bool>> {
        while check(unsafe { sd_bus_process(self.bus, null_mut()) })? > 0 {
            if let Some(news) = self.news.take() {
                return Ok(Some(news));
            }
        }
        Ok(self.news.take())
    }
}

impl Drop for SleepWatch {
    fn drop(&mut self) {
        unsafe { sd_bus_flush_close_unref(self.bus) };
    }
}
