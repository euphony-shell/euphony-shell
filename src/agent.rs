use std::{
    collections::HashMap,
    fs,
    future::Future,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    pin::Pin,
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    task::{Context, Poll, Waker},
    thread,
};

use zbus::{Connection, DBusError, OwnedVariant, Variant, connection::Builder, interface};

use crate::config::{HELPER, SECRET_LIMIT};

const PATH: &str = "/org/euphony/PasswordDialog";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY_INTERFACE: &str = "org.freedesktop.PolicyKit1.Authority";
const LOCALE: &str = "en_US.UTF-8";

type Identity = (String, HashMap<String, OwnedVariant>);

pub struct Ask {
    pub cookie: String,
    pub message: String,
    pub user: String,
}

pub enum Event {
    Ask(Ask),
    Withdraw(String),
    Allowed(String),
    Refused(String, Option<String>),
}

pub enum Answer {
    Password {
        cookie: String,
        user: String,
        secret: Secret,
    },
    Cancel(String),
}

pub struct Secret(Vec<u8>);

impl Default for Secret {
    fn default() -> Self {
        Self(Vec::with_capacity(SECRET_LIMIT))
    }
}

impl Secret {
    pub fn push(&mut self, text: &str) {
        let printable = !text.is_empty() && !text.chars().any(char::is_control);
        if printable && self.0.len() + text.len() <= SECRET_LIMIT {
            self.0.extend(text.as_bytes());
        }
    }

    pub fn erase(&mut self) {
        while let Some(byte) = self.0.last_mut() {
            let starts = *byte & 0b1100_0000 != 0b1000_0000;
            *byte = 0;
            self.0.pop();
            if starts {
                break;
            }
        }
    }

    pub fn letters(&self) -> usize {
        let starts = |byte: &&u8| **byte & 0b1100_0000 != 0b1000_0000;
        self.0.iter().filter(starts).count()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&self.0);
    }
}

#[derive(Debug, DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum Refusal {
    #[zbus(error)]
    ZBus(zbus::Error),
    Failed(String),
    Cancelled(String),
}

#[derive(Default)]
struct Outcome {
    allowed: Option<bool>,
    waker: Option<Waker>,
}

#[derive(Clone, Default)]
struct Wait(Arc<Mutex<Outcome>>);

impl Wait {
    fn finish(&self, allowed: bool) {
        let mut outcome = self.0.lock().unwrap();
        outcome.allowed.get_or_insert(allowed);
        if let Some(waker) = outcome.waker.take() {
            waker.wake();
        }
    }
}

impl Future for Wait {
    type Output = bool;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<bool> {
        let mut outcome = self.0.lock().unwrap();
        match outcome.allowed {
            Some(allowed) => Poll::Ready(allowed),
            None => {
                outcome.waker = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }
}

type Waits = Arc<Mutex<HashMap<String, Wait>>>;

struct Agent<Report> {
    waits: Waits,
    report: Arc<Report>,
}

pub fn serve(report: impl Fn(Event) + Send + Sync + 'static) -> mpsc::Sender<Answer> {
    let (answers, inbox) = mpsc::channel();
    thread::spawn(move || {
        let waits = Waits::default();
        let report = Arc::new(report);
        let agent = Agent {
            waits: waits.clone(),
            report: report.clone(),
        };
        let _connection = match zbus::block_on(register(agent)) {
            Ok(connection) => connection,
            Err(error) => {
                eprintln!("administrator passwords cannot be asked for here: {error}");
                return;
            }
        };
        let finish = |cookie: &str, allowed: bool| {
            if let Some(wait) = waits.lock().unwrap().remove(cookie) {
                wait.finish(allowed);
            }
        };
        for answer in inbox {
            match answer {
                Answer::Cancel(cookie) => finish(&cookie, false),
                Answer::Password {
                    cookie,
                    user,
                    secret,
                } => match converse(&helper(), &user, &cookie, &secret) {
                    Ok(Verdict::Allowed) => {
                        finish(&cookie, true);
                        report(Event::Allowed(cookie));
                    }
                    Ok(Verdict::Refused(word)) => report(Event::Refused(cookie, word)),
                    Err(error) => {
                        eprintln!("cannot check a password: {error}");
                        report(Event::Refused(cookie, None));
                    }
                },
            }
        }
    });
    answers
}

async fn register<Report>(agent: Agent<Report>) -> zbus::Result<Connection>
where
    Report: Fn(Event) + Send + Sync + 'static,
{
    let session = std::env::var("XDG_SESSION_ID")
        .map_err(|_| zbus::Error::Failure("this is not a login session".into()))?;
    let connection = Builder::system().serve_at(PATH, agent).build().await?;
    let subject = (
        "unix-session",
        HashMap::from([("session-id", Variant::from(session.as_str()))]),
    );
    connection
        .call_method(
            Some(AUTHORITY),
            AUTHORITY_PATH,
            Some(AUTHORITY_INTERFACE),
            "RegisterAuthenticationAgent",
            &(subject, LOCALE, PATH),
        )
        .await?;
    Ok(connection)
}

#[interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl<Report: Fn(Event) + Send + Sync + 'static> Agent<Report> {
    async fn begin_authentication(
        &self,
        _action: String,
        message: String,
        _icon: String,
        _details: HashMap<String, String>,
        cookie: String,
        identities: Vec<Identity>,
    ) -> Result<(), Refusal> {
        let users = identities.into_iter().filter_map(|(kind, mut details)| {
            let id = details.remove("uid").filter(|_| kind == "unix-user")?;
            u32::try_from(id).ok()
        });
        let Some(user) = choose_user(users.collect()).filter(|_| !cookie.contains('\n')) else {
            return Err(Refusal::Failed("nobody here can allow this".into()));
        };
        let wait = Wait::default();
        self.waits
            .lock()
            .unwrap()
            .insert(cookie.clone(), wait.clone());
        (self.report)(Event::Ask(Ask {
            cookie,
            message,
            user,
        }));
        if wait.await {
            Ok(())
        } else {
            Err(Refusal::Cancelled("the dialog was closed".into()))
        }
    }

    fn cancel_authentication(&self, cookie: String) {
        if let Some(wait) = self.waits.lock().unwrap().remove(&cookie) {
            wait.finish(false);
        }
        (self.report)(Event::Withdraw(cookie));
    }
}

fn choose_user(ids: Vec<u32>) -> Option<String> {
    let ours = std::os::unix::fs::MetadataExt::uid(&fs::metadata("/proc/self").ok()?);
    let id = ids.iter().find(|id| **id == ours).or_else(|| ids.first())?;
    name_of(&fs::read_to_string("/etc/passwd").ok()?, *id)
}

fn name_of(users: &str, id: u32) -> Option<String> {
    users.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        (fields.nth(1)?.parse() == Ok(id)).then(|| name.to_owned())
    })
}

fn helper() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(pretended) = std::env::var_os("EUPHONY_TEST_HELPER") {
        return pretended.into();
    }
    HELPER.into()
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Allowed,
    Refused(Option<String>),
}

fn converse(helper: &Path, user: &str, cookie: &str, secret: &Secret) -> io::Result<Verdict> {
    let mut child = Command::new(helper)
        .arg(user)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let pipes = child.stdin.take().zip(child.stdout.take());
    let verdict = pipes
        .ok_or_else(|| io::Error::other("the helper cannot be reached"))
        .and_then(|(input, output)| talk(input, BufReader::new(output), cookie, secret));
    child.wait()?;
    verdict
}

fn talk(
    mut input: impl Write,
    output: impl BufRead,
    cookie: &str,
    secret: &Secret,
) -> io::Result<Verdict> {
    writeln!(input, "{cookie}")?;
    let mut asked = false;
    let mut word = None;
    for line in output.lines() {
        let line = line?;
        let (kind, text) = line.split_once(' ').unwrap_or((&line, ""));
        match kind {
            "PAM_PROMPT_ECHO_OFF" if !asked => {
                asked = true;
                input.write_all(&secret.0)?;
                input.write_all(b"\n")?;
            }
            "PAM_ERROR_MSG" | "PAM_TEXT_INFO" => word = Some(text.trim().to_owned()),
            "SUCCESS" => return Ok(Verdict::Allowed),
            _ => break,
        }
    }
    Ok(Verdict::Refused(word.filter(|word| !word.is_empty())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(text: &str) -> Secret {
        let mut secret = Secret::default();
        secret.push(text);
        secret
    }

    fn told(output: &str) -> (Verdict, String) {
        let mut input = Vec::new();
        let verdict = talk(&mut input, output.as_bytes(), "cookie", &secret("pass")).unwrap();
        (verdict, String::from_utf8(input).unwrap())
    }

    #[test]
    fn the_password_is_only_given_when_it_is_asked_for() {
        let (verdict, input) = told("PAM_PROMPT_ECHO_OFF Password: \nSUCCESS\n");
        assert_eq!(verdict, Verdict::Allowed);
        assert_eq!(input, "cookie\npass\n");
        let (verdict, input) = told("PAM_PROMPT_ECHO_ON Code: \nSUCCESS\n");
        assert_eq!(verdict, Verdict::Refused(None));
        assert_eq!(input, "cookie\n");
        let (_, input) = told("PAM_PROMPT_ECHO_OFF One: \nPAM_PROMPT_ECHO_OFF Two: \n");
        assert_eq!(input, "cookie\npass\n");
    }

    #[test]
    fn only_success_allows() {
        assert_eq!(told("").0, Verdict::Refused(None));
        assert_eq!(told("FAILURE\nSUCCESS\n").0, Verdict::Refused(None));
        assert_eq!(told("NOT SUCCESS\n").0, Verdict::Refused(None));
        assert_eq!(
            told("PAM_ERROR_MSG Account locked\nFAILURE\n").0,
            Verdict::Refused(Some("Account locked".into()))
        );
    }

    #[test]
    fn secrets_count_letters_and_never_grow() {
        let mut typed = secret("aé€");
        assert_eq!(typed.letters(), 3);
        typed.erase();
        assert_eq!(typed.0, "aé".as_bytes());
        typed.erase();
        typed.erase();
        typed.erase();
        assert!(typed.is_empty());
        typed.push("\n");
        assert!(typed.is_empty());
        let room = typed.0.capacity();
        for _ in 0..SECRET_LIMIT * 2 {
            typed.push("x");
        }
        assert_eq!(typed.letters(), SECRET_LIMIT);
        assert_eq!(typed.0.capacity(), room);
    }

    #[test]
    fn users_are_found_by_number() {
        let users = "root:x:0:0:root:/root:/bin/sh\nmoon:x:1000:1000::/home/moon:/bin/sh\n";
        assert_eq!(name_of(users, 1000), Some("moon".into()));
        assert_eq!(name_of(users, 7), None);
    }
}
