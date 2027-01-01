use std::{
    env,
    ffi::OsStr,
    fs,
    path::Path,
    process::{Command, Stdio},
};

use crate::config::{BOX_PLUGINS, BOX_READS, BOX_ROOM, BOX_ROOTS};

pub fn confined(limits: &[&str], picture: &Path, draft: Option<&Path>) -> Command {
    let mut command = Command::new(limits[0]);
    command
        .args(&limits[1..])
        .args(["bwrap", "--unshare-all", "--die-with-parent"])
        .args(["--new-session", "--clearenv"])
        .args(["--setenv", "PATH", "/usr/bin:/bin"])
        .args(["--setenv", "HOME", "/tmp"])
        .args(["--setenv", "GIO_USE_VFS", "local"])
        .args(["--ro-bind", "/usr", "/usr"]);
    if let Some(language) = env::var_os("LANG") {
        command.args(["--setenv", "LANG"]).arg(language);
    }
    for root in BOX_ROOTS {
        match fs::read_link(root) {
            Ok(target) => command.arg("--symlink").arg(target).arg(root),
            Err(_) => command.args(["--ro-bind-try", root, root]),
        };
    }
    for path in BOX_READS {
        command.args(["--ro-bind-try", path, path]);
    }
    command
        .args(["--proc", "/proc", "--dev", "/dev"])
        .args(["--size", BOX_ROOM, "--tmpfs", "/tmp"]);
    if let Some(home) = env::home_dir() {
        command
            .arg("--ro-bind-try")
            .arg(home.join(BOX_PLUGINS))
            .arg(Path::new("/tmp").join(BOX_PLUGINS));
    }
    let mut lend = |way: &str, path: &OsStr| {
        command.arg(way).arg(path).arg(path);
    };
    lend("--ro-bind", picture.as_os_str());
    if let Some(draft) = draft {
        lend("--bind", draft.as_os_str());
    }
    command.arg("--").stdin(Stdio::null()).stderr(Stdio::null());
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbs::CAREFULLY;

    #[test]
    fn a_boxed_program_sees_one_file_and_nothing_else() {
        let folder = env::temp_dir().join(format!("euphony-box-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (lent, other) = (folder.join("lent"), folder.join("other"));
        let draft = folder.join("draft");
        for path in [&lent, &other, &draft] {
            fs::write(path, "words").unwrap();
        }
        let run = |words: &[&str], path: &Path| {
            let mut command = confined(&CAREFULLY, &lent, Some(&draft));
            command.args(words).arg(path).output().unwrap()
        };
        assert_eq!(run(&["cat"], &lent).stdout, b"words");
        assert!(!run(&["cat"], &other).status.success());
        assert!(!run(&["touch"], &lent).status.success());
        assert!(run(&["cp", "/etc/ld.so.cache"], &draft).status.success());
        assert_ne!(fs::read(&draft).unwrap(), b"words");
        let home = run(&["ls", "-A"], &env::home_dir().unwrap());
        assert!(home.stdout.is_empty());
        let ways = run(&["cat"], Path::new("/proc/net/dev"));
        let ways = String::from_utf8(ways.stdout).unwrap();
        let ways: Vec<&str> = ways.lines().skip(2).collect();
        assert!(ways.iter().all(|way| way.trim_start().starts_with("lo:")));
        fs::remove_dir_all(folder).unwrap();
    }
}
