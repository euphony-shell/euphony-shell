use std::{
    error::Error,
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};

pub const PASSWORD: &str = "moon";
pub const DROPS: &str = "boom";

#[derive(Clone, Default)]
pub struct Greetd(Arc<Mutex<(Vec<String>, bool)>>);

impl Greetd {
    pub fn serve(socket: &Path) -> Result<Self, Box<dyn Error>> {
        let door = UnixListener::bind(socket)?;
        let greetd = Self::default();
        let served = greetd.clone();
        thread::spawn(move || {
            for line in door.incoming().flatten() {
                let served = served.clone();
                thread::spawn(move || served.answer(line));
            }
        });
        Ok(greetd)
    }

    fn state(&self) -> MutexGuard<'_, (Vec<String>, bool)> {
        self.0.lock().unwrap()
    }

    pub fn heard(&self, word: &str) -> usize {
        let state = self.state();
        state.0.iter().filter(|heard| heard.contains(word)).count()
    }

    pub fn last(&self) -> String {
        self.state().0.last().cloned().unwrap_or_default()
    }

    fn answer(&self, mut line: UnixStream) {
        let mut length = [0; 4];
        while line.read_exact(&mut length).is_ok() {
            let mut words = vec![0; u32::from_ne_bytes(length) as usize];
            if line.read_exact(&mut words).is_err() {
                return;
            }
            let words = String::from_utf8(words).unwrap();
            self.state().0.push(words.clone());
            let Some(answer) = self.think(&words) else {
                return;
            };
            let length = (answer.len() as u32).to_ne_bytes();
            let _ = line.write_all(&length);
            let _ = line.write_all(answer.as_bytes());
        }
    }

    fn think(&self, words: &str) -> Option<&'static str> {
        const SUCCESS: &str = r#"{"type":"success"}"#;
        if words.contains(r#""type":"create_session""#) {
            let busy = std::mem::replace(&mut self.state().1, true);
            return Some(if busy {
                r#"{"type":"error","error_type":"error","description":"a session is already being configured"}"#
            } else {
                r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password: "}"#
            });
        }
        if words.contains(r#""type":"post_auth_message_response""#) {
            thread::sleep(Duration::from_millis(500));
            let is = |password: &str| words.contains(&format!(r#""response":"{password}""#));
            if is(DROPS) {
                return None;
            }
            return Some(if is(PASSWORD) {
                SUCCESS
            } else {
                r#"{"type":"error","error_type":"auth_error","description":"pam_authenticate: AUTH_ERR"}"#
            });
        }
        if words.contains(r#""type":"cancel_session""#) {
            self.state().1 = false;
        }
        Some(SUCCESS)
    }
}
