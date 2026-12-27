use std::{os::unix::process::CommandExt, process::Command};

use smithay::reexports::rustix::process::{getpriority_process, setpriority_process};

use crate::config::APPLICATION_RANK;

pub fn step_down(command: &mut Command) {
    if getpriority_process(None).is_ok_and(|own| own < APPLICATION_RANK) {
        start_at(command, APPLICATION_RANK);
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
    fn a_program_is_never_pushed_up() {
        let own = getpriority_process(None).unwrap();
        let mut command = Command::new("cat");
        step_down(&mut command);
        assert_eq!(rank_of(&mut command), own.max(APPLICATION_RANK));
    }
}
