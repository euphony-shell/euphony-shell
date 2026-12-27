use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    path::Path,
    ptr,
};

use crate::agent::Secret;

const LIBRARY: &CStr = c"libpam.so.0";
const NOW: c_int = 2;
const SUCCESS: c_int = 0;
const BROKEN: [c_int; 5] = [1, 2, 3, 5, 28];
const FAILED: c_int = 19;
const HIDDEN: c_int = 1;
const COMPLAINT: c_int = 3;
const REFRESH: c_int = 0x10;
const LONGEST: c_int = 32;
const RULES: &str = "/etc/pam.d";
const SERVICES: [&str; 2] = ["swaylock", "login"];

unsafe extern "C" {
    fn dlopen(name: *const c_char, how: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn strdup(words: *const c_char) -> *mut c_char;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Right,
    Wrong(Option<String>),
    Broken(String),
}

#[repr(C)]
struct Message {
    kind: c_int,
    words: *const c_char,
}

#[repr(C)]
struct Response {
    words: *mut c_char,
    code: c_int,
}

type Converse =
    extern "C" fn(c_int, *const *const Message, *mut *mut Response, *mut c_void) -> c_int;

#[repr(C)]
struct Conversation {
    converse: Converse,
    talk: *mut c_void,
}

struct Talk {
    secret: CString,
    asked: bool,
    word: Option<String>,
}

type Start = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const Conversation,
    *mut *mut c_void,
) -> c_int;
type Step = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

pub struct Pam {
    service: CString,
    start: Start,
    authenticate: Step,
    renew: Step,
    end: Step,
}

impl Drop for Talk {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.secret).into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
}

extern "C" fn converse(
    count: c_int,
    messages: *const *const Message,
    answers: *mut *mut Response,
    talk: *mut c_void,
) -> c_int {
    if !(1..=LONGEST).contains(&count) || messages.is_null() || answers.is_null() || talk.is_null()
    {
        return FAILED;
    }
    let count = count as usize;
    unsafe {
        let talk = &mut *talk.cast::<Talk>();
        let made = calloc(count, size_of::<Response>()).cast::<Response>();
        if made.is_null() {
            return FAILED;
        }
        for index in 0..count {
            let message = &**messages.add(index);
            if message.kind == HIDDEN {
                if !talk.asked {
                    talk.asked = true;
                    (*made.add(index)).words = strdup(talk.secret.as_ptr());
                }
            } else if message.kind >= COMPLAINT && !message.words.is_null() {
                let words = CStr::from_ptr(message.words).to_string_lossy();
                talk.word = Some(words.trim().to_owned()).filter(|word| !word.is_empty());
            }
        }
        *answers = made;
    }
    SUCCESS
}

fn service() -> Option<&'static str> {
    let known = |name: &&str| Path::new(RULES).join(name).is_file();
    SERVICES.into_iter().find(known)
}

impl Pam {
    pub fn open() -> Result<Self, String> {
        let service = service().ok_or("there are no rules for a lock screen")?;
        let library = unsafe { dlopen(LIBRARY.as_ptr(), NOW) };
        if library.is_null() {
            return Err("libpam is missing".into());
        }
        let find = |name: &CStr| {
            let found = unsafe { dlsym(library, name.as_ptr()) };
            if found.is_null() {
                Err(format!("libpam has no {}", name.to_string_lossy()))
            } else {
                Ok(found)
            }
        };
        let step = |name: &CStr| {
            find(name).map(|found| unsafe { std::mem::transmute::<*mut c_void, Step>(found) })
        };
        Ok(Self {
            service: CString::new(service).map_err(|error| error.to_string())?,
            start: unsafe { std::mem::transmute::<*mut c_void, Start>(find(c"pam_start")?) },
            authenticate: step(c"pam_authenticate")?,
            renew: step(c"pam_setcred")?,
            end: step(c"pam_end")?,
        })
    }

    pub fn check(&self, user: &str, secret: &Secret) -> Verdict {
        let (Ok(user), Ok(secret)) = (CString::new(user), CString::new(secret.words())) else {
            return Verdict::Wrong(None);
        };
        let mut talk = Talk {
            secret,
            asked: false,
            word: None,
        };
        let conversation = Conversation {
            converse,
            talk: (&raw mut talk).cast(),
        };
        let mut handle = ptr::null_mut();
        let answer = unsafe {
            let begun = (self.start)(
                self.service.as_ptr(),
                user.as_ptr(),
                &raw const conversation,
                &raw mut handle,
            );
            if begun != SUCCESS || handle.is_null() {
                return Verdict::Broken(format!("PAM did not start: {begun}"));
            }
            let answer = (self.authenticate)(handle, 0);
            if answer == SUCCESS {
                (self.renew)(handle, REFRESH);
            }
            (self.end)(handle, answer);
            answer
        };
        read(answer, talk.asked, talk.word.take())
    }
}

fn read(answer: c_int, asked: bool, word: Option<String>) -> Verdict {
    match answer {
        SUCCESS => Verdict::Right,
        code if BROKEN.contains(&code) || !asked => {
            Verdict::Broken(format!("PAM is broken: {code}"))
        }
        _ => Verdict::Wrong(word),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(words: &str) -> Secret {
        let mut secret = Secret::default();
        secret.push(words);
        secret
    }

    unsafe extern "C" fn start(
        _: *const c_char,
        _: *const c_char,
        conversation: *const Conversation,
        handle: *mut *mut c_void,
    ) -> c_int {
        unsafe { *handle = conversation.cast_mut().cast() };
        SUCCESS
    }

    unsafe extern "C" fn authenticate(handle: *mut c_void, _: c_int) -> c_int {
        let conversation = unsafe { &*handle.cast::<Conversation>() };
        let asks = [
            Message {
                kind: 4,
                words: c"Hello".as_ptr(),
            },
            Message {
                kind: HIDDEN,
                words: c"Password: ".as_ptr(),
            },
        ];
        let asks = asks.each_ref().map(ptr::from_ref);
        let mut answers = ptr::null_mut();
        let told = (conversation.converse)(2, asks.as_ptr(), &raw mut answers, conversation.talk);
        assert_eq!(told, SUCCESS);
        let words = unsafe {
            assert!((*answers).words.is_null());
            CStr::from_ptr((*answers.add(1)).words)
        };
        if words == c"right" { SUCCESS } else { 7 }
    }

    unsafe extern "C" fn nothing(_: *mut c_void, _: c_int) -> c_int {
        SUCCESS
    }

    #[test]
    fn only_the_right_words_open() {
        let pam = Pam {
            service: c"pretended".into(),
            start,
            authenticate,
            renew: nothing,
            end: nothing,
        };
        assert_eq!(pam.check("moon", &secret("right")), Verdict::Right);
        for words in ["", "Right", "right ", "wrong"] {
            let wrong = Verdict::Wrong(Some("Hello".into()));
            assert_eq!(pam.check("moon", &secret(words)), wrong);
        }
    }

    #[test]
    fn an_error_never_opens() {
        assert_eq!(read(0, true, None), Verdict::Right);
        for code in (1..32).chain([-1]) {
            assert_ne!(read(code, true, None), Verdict::Right);
            assert_ne!(read(code, false, None), Verdict::Right);
        }
        assert!(matches!(read(7, false, None), Verdict::Broken(_)));
    }

    #[test]
    fn the_real_library_can_be_opened() {
        if service().is_some() {
            assert!(Pam::open().is_ok());
        }
    }
}
