use std::{os::unix::process::CommandExt, process::Command, sync::OnceLock};

use smithay::reexports::rustix::{
    fs::{Mode, OFlags, open},
    io::write,
    process::{Resource, Rlimit, getpriority_process, getrlimit, setpriority_process, setrlimit},
};

use crate::config::{APPLICATION_RANK, APPLICATION_SACRIFICE};

static USUAL_FILES: OnceLock<Rlimit> = OnceLock::new();

pub fn make_room() {
    let usual = getrlimit(Resource::Nofile);
    if usual.current == usual.maximum || USUAL_FILES.set(usual).is_err() {
        return;
    }
    let room = Rlimit {
        current: usual.maximum,
        ..usual
    };
    if let Err(error) = setrlimit(Resource::Nofile, room) {
        log!("cannot make room for more open files: {error}");
    }
}

pub fn step_down(command: &mut Command) {
    if getpriority_process(None).is_ok_and(|own| own < APPLICATION_RANK) {
        start_at(command, APPLICATION_RANK);
    }
    if let Some(&usual) = USUAL_FILES.get() {
        open_usual_files(command, usual);
    }
}

pub fn sacrifice(command: &mut Command) {
    unsafe {
        command.pre_exec(|| {
            let flags = OFlags::WRONLY | OFlags::CLOEXEC;
            if let Ok(place) = open(c"/proc/self/oom_score_adj", flags, Mode::empty()) {
                let _ = write(place, APPLICATION_SACRIFICE);
            }
            Ok(())
        });
    }
}

fn open_usual_files(command: &mut Command, usual: Rlimit) {
    unsafe {
        command.pre_exec(move || {
            let _ = setrlimit(Resource::Nofile, usual);
            Ok(())
        });
    }
}

fn start_at(command: &mut Command, rank: i32) {
    unsafe {
        command.pre_exec(move || {
            let _ = setpriority_process(None, rank);
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank_of(command: &mut Command) -> i32 {
        let output = command.arg("/proc/self/stat").output().unwrap();
        let stat = String::from_utf8(output.stdout).unwrap();
        let (_, rest) = stat.rsplit_once(')').unwrap();
        rest.split_whitespace().nth(16).unwrap().parse().unwrap()
    }

    #[test]
    fn a_program_starts_at_the_chosen_rank() {
        let mut command = Command::new("cat");
        start_at(&mut command, 19);
        assert_eq!(rank_of(&mut command), 19);
    }

    #[test]
    fn a_program_opens_as_many_files_as_usual() {
        let maximum = getrlimit(Resource::Nofile).maximum;
        let mut command = Command::new("sh");
        command.args(["-c", "ulimit -Sn"]);
        let usual = Rlimit {
            current: Some(512),
            maximum,
        };
        open_usual_files(&mut command, usual);
        let output = command.output().unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "512");
    }

    #[test]
    fn an_application_gives_way_before_the_desktop() {
        let mut command = Command::new("cat");
        command.arg("/proc/self/oom_score_adj");
        sacrifice(&mut command);
        let output = command.output().unwrap();
        let given: i32 = String::from_utf8(output.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert_eq!(given.to_string().as_bytes(), APPLICATION_SACRIFICE);
        assert!(given > 0);
    }

    #[test]
    fn a_program_is_never_pushed_up() {
        let own = getpriority_process(None).unwrap();
        let mut command = Command::new("cat");
        step_down(&mut command);
        assert_eq!(rank_of(&mut command), own.max(APPLICATION_RANK));
    }
}
