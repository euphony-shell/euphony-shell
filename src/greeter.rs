use std::{
    fs,
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
};

use crate::{
    agent::Secret,
    apps::{entry, split_command},
    config::{
        GREETER_PATIENCE, LOGIN_ACCOUNT, LOGIN_SESSION_FILE, LOGIN_SESSIONS, SESSIONS_FOLDER,
    },
    lists,
    pam::Verdict,
};

const SOCKET: &str = "GREETD_SOCK";
const LONGEST_ANSWER: u32 = 1 << 16;
const OWN: &str = "Euphony";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub name: String,
    command: Vec<String>,
    desktops: String,
}

impl Session {
    fn parse(content: &str) -> Option<Self> {
        let find = |wanted: &str| {
            let mut lines = entry(content).filter(|(key, _)| *key == wanted);
            lines.next().map(|(_, value)| value.to_owned())
        };
        if find("Hidden").is_some_and(|value| value == "true") {
            return None;
        }
        let command = split_command(&find("Exec")?);
        (!command.is_empty()).then_some(Self {
            name: find("Name")?,
            command,
            desktops: find("DesktopNames").unwrap_or_default(),
        })
    }

    fn surroundings(&self) -> Vec<String> {
        let names = self.desktops.trim_matches(';').replace(';', ":");
        let mut surroundings = vec!["XDG_SESSION_TYPE=wayland".to_owned()];
        if let Some(first) = names.split(':').next().filter(|name| !name.is_empty()) {
            surroundings.push(format!("XDG_CURRENT_DESKTOP={names}"));
            surroundings.push(format!("XDG_SESSION_DESKTOP={first}"));
        }
        surroundings
    }

    fn start(&self) -> String {
        let surroundings = self.surroundings();
        let command = std::iter::once("/usr/bin/env")
            .chain(surroundings.iter().map(String::as_str))
            .chain(self.command.iter().map(String::as_str));
        format!(
            r#"{{"type":"start_session","cmd":[{}],"env":[{}]}}"#,
            quoted_all(command),
            quoted_all(surroundings.iter().map(String::as_str))
        )
    }
}

pub fn sessions() -> Vec<Session> {
    sessions_in(Path::new(SESSIONS_FOLDER))
}

fn sessions_in(folder: &Path) -> Vec<Session> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut sessions: Vec<_> = files
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|it| it == "desktop"))
        .filter_map(|path| Session::parse(&fs::read_to_string(path).ok()?))
        .collect();
    sessions.sort_by_cached_key(|session| (session.name != OWN, session.name.to_lowercase()));
    sessions.dedup_by(|one, other| one.name == other.name);
    sessions.truncate(LOGIN_SESSIONS);
    sessions
}

pub fn last_session(sessions: &[Session]) -> usize {
    let last = lists::read(LOGIN_SESSION_FILE).unwrap_or_default();
    let same = |session: &Session| last.first() == Some(&session.name);
    sessions.iter().position(same).unwrap_or(0)
}

pub fn account() -> Option<String> {
    std::env::var(LOGIN_ACCOUNT)
        .ok()
        .filter(|name| !name.is_empty())
}

pub struct Greeter {
    socket: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Success,
    Asks { kind: String, words: String },
    Refused(String),
    Failed(String),
}

impl Greeter {
    pub fn open() -> Result<Self, String> {
        let socket = std::env::var_os(SOCKET).ok_or("greetd did not start this")?;
        Ok(Self {
            socket: socket.into(),
        })
    }

    pub fn check(&self, account: &str, secret: &Secret, session: &Session) -> Verdict {
        let verdict = self.converse(account, secret, session);
        if let Ok(Verdict::Right) = verdict
            && let Err(error) =
                lists::write(LOGIN_SESSION_FILE, std::slice::from_ref(&session.name))
        {
            eprintln!("the chosen session will not be remembered: {error}");
        }
        verdict.unwrap_or_else(|error| Verdict::Broken(error.to_string()))
    }

    pub fn cancel(&self) -> io::Result<()> {
        self.call().and_then(|mut line| cancel(&mut line))
    }

    fn call(&self) -> io::Result<UnixStream> {
        let line = UnixStream::connect(&self.socket)?;
        line.set_read_timeout(Some(GREETER_PATIENCE))?;
        line.set_write_timeout(Some(GREETER_PATIENCE))?;
        Ok(line)
    }

    fn converse(&self, account: &str, secret: &Secret, session: &Session) -> io::Result<Verdict> {
        let mut line = self.call()?;
        cancel(&mut line)?;
        let create = format!(
            r#"{{"type":"create_session","username":{}}}"#,
            quoted(account)
        );
        send(&mut line, create.as_bytes())?;
        let mut told = None;
        let mut answered = false;
        loop {
            match hear(&mut line)? {
                Answer::Success => break,
                Answer::Asks { kind, .. } if kind == "secret" && !answered => {
                    answered = true;
                    let mut words = Hidden::default();
                    words.answer(secret.words());
                    send(&mut line, &words.0)?;
                }
                Answer::Asks { kind, words } if kind == "info" || kind == "error" => {
                    told = Some(words).filter(|words| !words.trim().is_empty());
                    send(&mut line, br#"{"type":"post_auth_message_response"}"#)?;
                }
                Answer::Asks { kind, .. } => {
                    cancel(&mut line)?;
                    let reason = format!("greetd asks for something else: {kind}");
                    return Err(io::Error::other(reason));
                }
                Answer::Refused(reason) => {
                    eprintln!("the login was refused: {reason}");
                    cancel(&mut line)?;
                    return Ok(Verdict::Wrong(told));
                }
                Answer::Failed(reason) => return Err(io::Error::other(reason)),
            }
        }
        send(&mut line, session.start().as_bytes())?;
        match hear(&mut line)? {
            Answer::Success => Ok(Verdict::Right),
            other => Err(io::Error::other(format!("no session started: {other:?}"))),
        }
    }
}

fn cancel(line: &mut UnixStream) -> io::Result<()> {
    send(line, br#"{"type":"cancel_session"}"#)?;
    hear(line).map(drop)
}

fn send(line: &mut UnixStream, words: &[u8]) -> io::Result<()> {
    let length = u32::try_from(words.len()).map_err(io::Error::other)?;
    line.write_all(&length.to_ne_bytes())?;
    line.write_all(words)
}

fn hear(line: &mut UnixStream) -> io::Result<Answer> {
    let mut length = [0; 4];
    line.read_exact(&mut length)?;
    let length = u32::from_ne_bytes(length);
    if length > LONGEST_ANSWER {
        return Err(io::Error::other("greetd answers too much"));
    }
    let mut words = vec![0; length as usize];
    line.read_exact(&mut words)?;
    let words = String::from_utf8(words).map_err(io::Error::other)?;
    Answer::parse(&words).ok_or_else(|| io::Error::other("greetd answers in another language"))
}

impl Answer {
    fn parse(words: &str) -> Option<Self> {
        let mut kept = fields(words)?;
        let mut take = |wanted: &str| {
            let place = kept.iter().position(|(name, _)| name == wanted)?;
            Some(kept.swap_remove(place).1)
        };
        match take("type")?.as_str() {
            "success" => Some(Self::Success),
            "auth_message" => Some(Self::Asks {
                kind: take("auth_message_type")?,
                words: take("auth_message")?,
            }),
            "error" => {
                let reason = take("description").unwrap_or_default();
                Some(match take("error_type")?.as_str() {
                    "auth_error" => Self::Refused(reason),
                    _ => Self::Failed(reason),
                })
            }
            _ => None,
        }
    }
}

fn fields(words: &str) -> Option<Vec<(String, String)>> {
    let mut rest = words.trim().strip_prefix('{')?.trim_start();
    let mut fields = Vec::new();
    while !rest.starts_with('}') {
        let (name, after) = string(rest)?;
        let after = after.trim_start().strip_prefix(':')?.trim_start();
        let (value, after) = string(after)?;
        fields.push((name, value));
        rest = after.trim_start();
        match rest.strip_prefix(',') {
            Some(after) => rest = after.trim_start(),
            None if rest.starts_with('}') => {}
            None => return None,
        }
    }
    (rest == "}").then_some(fields)
}

fn string(words: &str) -> Option<(String, &str)> {
    let mut letters = words.strip_prefix('"')?.chars();
    let mut found = String::new();
    loop {
        match letters.next()? {
            '"' => return Some((found, letters.as_str())),
            '\\' => match letters.next()? {
                'n' => found.push('\n'),
                't' => found.push('\t'),
                'r' => found.push('\r'),
                'b' | 'f' => {}
                'u' => {
                    let mut unit = unit(&mut letters)?;
                    if (0xd800..0xdc00).contains(&unit) {
                        let low = letters.as_str().strip_prefix("\\u")?;
                        letters = low.chars();
                        let low = self::unit(&mut letters)?.checked_sub(0xdc00)?;
                        unit = 0x10000 + ((unit - 0xd800) << 10) + low;
                    }
                    found.push(char::from_u32(unit)?);
                }
                plain @ ('"' | '\\' | '/') => found.push(plain),
                _ => return None,
            },
            letter => found.push(letter),
        }
    }
}

fn unit(letters: &mut std::str::Chars) -> Option<u32> {
    (0..4).try_fold(0, |unit, _| Some(unit * 16 + letters.next()?.to_digit(16)?))
}

#[derive(Default)]
struct Hidden(Vec<u8>);

impl Hidden {
    fn answer(&mut self, words: &str) {
        let (before, after) = (
            &br#"{"type":"post_auth_message_response","response":"#[..],
            b"}",
        );
        self.0
            .reserve_exact(before.len() + words.len() * 6 + 2 + after.len());
        self.0.extend(before);
        quote(words, &mut self.0);
        self.0.extend(after);
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&self.0);
    }
}

fn quote(words: &str, onto: &mut Vec<u8>) {
    onto.push(b'"');
    for byte in words.bytes() {
        match byte {
            b'"' | b'\\' => onto.extend([b'\\', byte]),
            0..0x20 => {
                let digit = |half: u8| b"0123456789abcdef"[usize::from(half)];
                onto.extend(b"\\u00");
                onto.extend([digit(byte >> 4), digit(byte & 15)]);
            }
            _ => onto.push(byte),
        }
    }
    onto.push(b'"');
}

fn quoted(words: &str) -> String {
    let mut found = Vec::new();
    quote(words, &mut found);
    String::from_utf8(found).unwrap_or_default()
}

fn quoted_all<'a>(words: impl Iterator<Item = &'a str>) -> String {
    words.map(quoted).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_greetd_are_understood() {
        let parse = Answer::parse;
        assert_eq!(parse(r#"{"type":"success"}"#), Some(Answer::Success));
        assert_eq!(
            parse(
                r#"{ "type" : "auth_message", "auth_message_type":"secret","auth_message":"Pass\u0077ord: \"\ud83c\udf19\"" }"#
            ),
            Some(Answer::Asks {
                kind: "secret".into(),
                words: "Password: \"🌙\"".into()
            })
        );
        assert_eq!(
            parse(r#"{"type":"error","error_type":"auth_error","description":"AUTH_ERR"}"#),
            Some(Answer::Refused("AUTH_ERR".into()))
        );
        assert_eq!(
            parse(r#"{"type":"error","error_type":"error","description":"busy"}"#),
            Some(Answer::Failed("busy".into()))
        );
        for broken in [
            "",
            "{",
            "{}",
            r#"{"type":"success""#,
            r#"{"type":"success"} more"#,
            r#"{"type":"other"}"#,
            r#"{"type":success}"#,
            r#"{"type":"\ud83c"}"#,
            r#"{"type":"error"}"#,
        ] {
            assert_eq!(parse(broken), None, "{broken}");
        }
    }

    #[test]
    fn every_password_survives_the_way_there() {
        for words in ["plain", r#"a"b\c"#, "tab\there", "é🌙", "{}:,"] {
            let mut hidden = Hidden::default();
            hidden.answer(words);
            let room = hidden.0.capacity();
            assert!(hidden.0.len() <= room);
            let fields = fields(str::from_utf8(&hidden.0).unwrap()).unwrap();
            assert_eq!(fields[1], ("response".into(), words.into()));
        }
    }

    #[test]
    fn sessions_start_the_way_cosmic_starts_them() {
        let content = "[Desktop Entry]\nName=COSMIC\nExec=start-cosmic\nDesktopNames=COSMIC\n\
                       [Other]\nExec=wrong\n";
        let session = Session::parse(content).unwrap();
        let around = r#""XDG_SESSION_TYPE=wayland","XDG_CURRENT_DESKTOP=COSMIC","XDG_SESSION_DESKTOP=COSMIC""#;
        assert_eq!(
            session.start(),
            format!(
                r#"{{"type":"start_session","cmd":["/usr/bin/env",{around},"start-cosmic"],"env":[{around}]}}"#
            )
        );
        assert!(Session::parse("[Desktop Entry]\nName=Empty\nExec=\n").is_none());
        assert!(Session::parse("[Desktop Entry]\nName=A\nExec=a\nHidden=true\n").is_none());
        let several = "[Desktop Entry]\nName=A\nExec=a\nDesktopNames=One;Two;\n";
        let around = Session::parse(several).unwrap().surroundings();
        assert_eq!(
            around[1..],
            ["XDG_CURRENT_DESKTOP=One:Two", "XDG_SESSION_DESKTOP=One"]
        );
    }

    #[test]
    fn euphony_comes_first() {
        let folder = std::env::temp_dir().join(format!("euphony-sessions-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for name in ["Another", "COSMIC", "Euphony"] {
            let content = format!("[Desktop Entry]\nName={name}\nExec={name}\n");
            fs::write(folder.join(format!("{name}.desktop")), content).unwrap();
        }
        fs::write(folder.join("notes.txt"), "").unwrap();
        let names: Vec<_> = sessions_in(&folder).into_iter().map(|it| it.name).collect();
        assert_eq!(names, ["Euphony", "Another", "COSMIC"]);
        assert!(sessions_in(&folder.join("missing")).is_empty());
        fs::remove_dir_all(folder).unwrap();
    }
}
