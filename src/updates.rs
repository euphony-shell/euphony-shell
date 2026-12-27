use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt, fs,
    process::Command,
    time::SystemTime,
};

const LISTS: &str = "/var/lib/apt/lists/partial";
const PROCESSES: [&str; 2] = ["euphony-shell", "euphony-ui"];
const NAMES_SHOWN: usize = 6;
const OLD_LIST_HOURS: u64 = 48;
pub const INSTALL: &str = "sudo apt full-upgrade";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    #[default]
    Low,
    Medium,
    High,
}

struct Area {
    name: &'static str,
    risk: Risk,
    packages: &'static [&'static str],
}

const AREAS: [Area; 8] = [
    Area {
        name: "the kernel",
        risk: Risk::High,
        packages: &[
            "linux-image*",
            "linux-modules*",
            "linux-system76",
            "linux-generic*",
            "linux-firmware",
        ],
    },
    Area {
        name: "the NVIDIA driver",
        risk: Risk::High,
        packages: &[
            "nvidia-*",
            "libnvidia-*",
            "xserver-xorg-video-nvidia*",
            "system76-driver-nvidia",
        ],
    },
    Area {
        name: "the graphics library Mesa",
        risk: Risk::High,
        packages: &[
            "mesa-libgallium",
            "mesa-vulkan-drivers",
            "libegl-mesa0",
            "libgl1-mesa-dri",
            "libglx-mesa0",
            "libgbm1",
        ],
    },
    Area {
        name: "logging in",
        risk: Risk::High,
        packages: &["greetd", "libpam*", "login", "passwd"],
    },
    Area {
        name: "starting the laptop",
        risk: Risk::High,
        packages: &[
            "systemd",
            "systemd-sysv",
            "systemd-boot*",
            "libsystemd0",
            "udev",
            "libudev1",
            "initramfs-tools*",
            "dracut*",
            "cryptsetup*",
            "libcryptsetup*",
            "lvm2",
            "kernelstub",
        ],
    },
    Area {
        name: "COSMIC, the way back",
        risk: Risk::Medium,
        packages: &[
            "cosmic-session",
            "cosmic-comp",
            "cosmic-greeter*",
            "cosmic-settings-daemon",
            "pop-desktop*",
        ],
    },
    Area {
        name: "X11 applications",
        risk: Risk::Medium,
        packages: &["xwayland"],
    },
    Area {
        name: "input devices",
        risk: Risk::Medium,
        packages: &["libinput*", "libseat*", "seatd"],
    },
];
const OWN_LIBRARIES: &str = "libraries that Euphony uses";

impl fmt::Display for Risk {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        to.pad(match self {
            Risk::Low => "LOW",
            Risk::Medium => "MEDIUM",
            Risk::High => "HIGH",
        })
    }
}

impl Risk {
    fn lower(self) -> Self {
        match self {
            Risk::High => Risk::Medium,
            _ => Risk::Low,
        }
    }

    pub fn advice(self) -> &'static str {
        match self {
            Risk::Low => "Install it whenever you like.",
            Risk::Medium => {
                "Save your work first. Log out afterwards, and check that Euphony and COSMIC \
                 both open."
            }
            Risk::High => {
                "Install it when you have time to repair things, not before something important. \
                 Save your work first, restart the laptop afterwards, and check that Euphony and \
                 COSMIC both open."
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Change {
    New,
    Upgrade { small: bool },
    Removal,
}

#[derive(Debug, PartialEq)]
struct Package {
    name: String,
    change: Change,
}

impl Package {
    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let action = words.next()?;
        let name = words.next()?.split(':').next()?.to_owned();
        let change = match action {
            "Remv" => Change::Removal,
            "Inst" => {
                let word = words.next()?;
                match word.strip_prefix('[') {
                    Some(old) => {
                        let old = old.trim_end_matches(']');
                        let new = words.next()?.trim_start_matches('(');
                        Change::Upgrade {
                            small: is_small(old, new),
                        }
                    }
                    None => Change::New,
                }
            }
            _ => return None,
        };
        Some(Self { name, change })
    }

    fn judge(&self, used: &BTreeSet<String>) -> (Risk, &'static str) {
        let area = AREAS
            .iter()
            .find(|area| area.packages.iter().any(|rule| fits(rule, &self.name)));
        let (risk, reason) = match area {
            Some(area) => (area.risk, area.name),
            None if used.contains(&self.name) => (Risk::Medium, OWN_LIBRARIES),
            None => return (Risk::Low, ""),
        };
        match self.change {
            Change::Removal => (Risk::High, reason),
            Change::Upgrade { small: true } => (risk.lower(), reason),
            _ => (risk, reason),
        }
    }
}

fn is_small(old: &str, new: &str) -> bool {
    match (old.split_once("ubuntu"), new.split_once("ubuntu")) {
        (Some((old, _)), Some((new, _))) => old == new,
        _ => false,
    }
}

fn fits(rule: &str, name: &str) -> bool {
    match rule.strip_suffix('*') {
        Some(start) => name.starts_with(start),
        None => rule == name,
    }
}

#[derive(Default)]
struct Names {
    changed: BTreeSet<String>,
    removed: BTreeSet<String>,
}

pub struct Reason {
    pub risk: Risk,
    pub area: &'static str,
    pub removed: String,
    pub changed: String,
}

#[derive(Default)]
pub struct Report {
    pub count: usize,
    pub risk: Risk,
    pub reasons: Vec<Reason>,
    pub notes: Vec<String>,
}

fn report(packages: &[Package], used: &BTreeSet<String>) -> Report {
    let mut reasons = BTreeMap::<_, Names>::new();
    for package in packages {
        let (risk, reason) = package.judge(used);
        if risk > Risk::Low {
            let names = reasons.entry((risk, reason)).or_default();
            let list = match package.change {
                Change::Removal => &mut names.removed,
                _ => &mut names.changed,
            };
            list.insert(package.name.clone());
        }
    }
    let risk = reasons.keys().map(|(risk, _)| *risk).max();
    let reasons = reasons.iter().rev().map(|((risk, area), names)| Reason {
        risk: *risk,
        area,
        removed: listed(&names.removed),
        changed: listed(&names.changed),
    });
    let names = packages.iter().map(|package| &package.name);
    Report {
        count: names.collect::<BTreeSet<_>>().len(),
        risk: risk.unwrap_or_default(),
        reasons: reasons.collect(),
        notes: Vec::new(),
    }
}

impl fmt::Display for Report {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        for note in &self.notes {
            writeln!(to, "{note}\n")?;
        }
        if self.count == 0 {
            return writeln!(to, "No updates are waiting.");
        }
        writeln!(to, "Waiting updates: {} packages", self.count)?;
        writeln!(to, "Risk: {}", self.risk)?;
        for reason in &self.reasons {
            writeln!(to, "\n  {:<8}{}", reason.risk, reason.area)?;
            if !reason.removed.is_empty() {
                writeln!(to, "          WILL BE REMOVED: {}", reason.removed)?;
            }
            if !reason.changed.is_empty() {
                writeln!(to, "          {}", reason.changed)?;
            }
        }
        writeln!(
            to,
            "\n{}\n\n\
             This is an estimate from the kind of packages. Nothing was installed.\n\
             euphony back does not undo system updates.\n\
             To install, run this and read the list before you answer: {INSTALL}",
            self.risk.advice()
        )
    }
}

fn listed(names: &BTreeSet<String>) -> String {
    let shown = names.iter().take(NAMES_SHOWN).cloned().collect::<Vec<_>>();
    let text = shown.join(", ");
    match names.len() - shown.len() {
        0 => text,
        more => format!("{text} and {more} more"),
    }
}

fn libraries(maps: &str) -> impl Iterator<Item = &str> {
    maps.lines()
        .filter_map(|line| line.split_whitespace().nth(5))
        .filter(|path| path.starts_with("/usr/lib"))
}

fn packages_in_use() -> Result<BTreeSet<String>, Box<dyn Error>> {
    let mut paths = BTreeSet::new();
    let own = std::process::id().to_string();
    for process in fs::read_dir("/proc")?.flatten() {
        let folder = process.path();
        let name = fs::read_to_string(folder.join("comm")).unwrap_or_default();
        if !PROCESSES.contains(&name.trim()) || process.file_name() == own.as_str() {
            continue;
        }
        let maps = fs::read_to_string(folder.join("maps")).unwrap_or_default();
        paths.extend(libraries(&maps).map(str::to_owned));
    }
    if paths.is_empty() {
        return Ok(BTreeSet::new());
    }
    let owners = Command::new("dpkg-query").arg("-S").args(paths).output()?;
    Ok(String::from_utf8_lossy(&owners.stdout)
        .lines()
        .filter_map(|line| line.split([':', ',']).next())
        .map(str::to_owned)
        .collect())
}

fn list_age() -> Option<u64> {
    let changed = fs::metadata(LISTS).ok()?.modified().ok()?;
    let age = SystemTime::now().duration_since(changed).ok()?;
    Some(age.as_secs() / 3600)
}

pub fn run() -> Result<(), Box<dyn Error>> {
    print!("{}", check()?);
    Ok(())
}

pub fn check() -> Result<Report, Box<dyn Error>> {
    let simulation = Command::new("apt-get")
        .args(["-s", "-o", "Debug::NoLocking=1", "full-upgrade"])
        .env("LC_ALL", "C")
        .output()?;
    if !simulation.status.success() {
        let problem = String::from_utf8_lossy(&simulation.stderr);
        return Err(format!("apt cannot plan the updates: {}", problem.trim()).into());
    }
    let plan = String::from_utf8_lossy(&simulation.stdout);
    let packages = plan.lines().filter_map(Package::parse).collect::<Vec<_>>();
    let mut notes = Vec::new();
    match list_age() {
        Some(age) if age >= OLD_LIST_HOURS => notes.push(format!(
            "The list of updates is {} days old. Refresh it with: sudo apt update",
            age / 24
        )),
        Some(_) => {}
        None => notes.push("The age of the list of updates is unknown.".into()),
    }
    let mut used = BTreeSet::new();
    if !packages.is_empty() {
        used = packages_in_use()?;
        if used.is_empty() {
            notes.push("Euphony is not running, so the libraries it uses are not checked.".into());
        }
    }
    Ok(Report {
        notes,
        ..report(&packages, &used)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn judge(line: &str) -> Risk {
        let used = BTreeSet::from(["libdrm2".to_owned(), "libc6".to_owned()]);
        Package::parse(line).unwrap().judge(&used).0
    }

    #[test]
    fn the_plan_of_apt_is_understood() {
        let plan = "Reading package lists...\n\
            Inst libc6:i386 [2.39-0ubuntu8.13] (2.39-0ubuntu8.14 Ubuntu:24.04/noble [i386])\n\
            Inst linux-image-7.4.1 (7.4.1-1 Pop!_OS:24.04/noble [amd64])\n\
            Remv cosmic-session [1.12.0]\n\
            Conf libc6 (2.39-0ubuntu8.14 Ubuntu:24.04/noble [amd64])\n";
        let packages = plan.lines().filter_map(Package::parse).collect::<Vec<_>>();
        let expected = [
            ("libc6", Change::Upgrade { small: true }),
            ("linux-image-7.4.1", Change::New),
            ("cosmic-session", Change::Removal),
        ];
        assert_eq!(
            packages,
            expected.map(|(name, change)| Package {
                name: name.to_owned(),
                change
            })
        );
    }

    #[test]
    fn a_new_kernel_is_a_high_risk() {
        assert_eq!(
            judge("Inst linux-image-7.4.1 (7.4.1-1 Pop [amd64])"),
            Risk::High
        );
        assert_eq!(
            judge("Inst libnvidia-gl-620 [620.1] (620.2 Pop [amd64])"),
            Risk::High
        );
    }

    #[test]
    fn small_fixes_count_for_less() {
        assert_eq!(
            judge("Inst libpam0g [1.5-5ubuntu5.5] (1.5-5ubuntu5.6 U [a])"),
            Risk::Medium
        );
        assert_eq!(
            judge("Inst libpam0g [1.5-5ubuntu5.5] (1.6-1ubuntu1 U [a])"),
            Risk::High
        );
        assert_eq!(
            judge("Inst libc6 [2.39-0ubuntu8.13] (2.39-0ubuntu8.14 U [a])"),
            Risk::Low
        );
    }

    #[test]
    fn libraries_of_euphony_and_the_way_back_are_a_medium_risk() {
        assert_eq!(
            judge("Inst libdrm2 [2.4.1] (2.4.2 Pop [amd64])"),
            Risk::Medium
        );
        assert_eq!(
            judge("Inst cosmic-comp [0.1~1] (0.1~2 Pop [amd64])"),
            Risk::Medium
        );
        assert_eq!(
            judge("Inst cosmic-store [1.1] (1.2 Pop [amd64])"),
            Risk::Low
        );
    }

    #[test]
    fn losing_the_way_back_is_a_high_risk() {
        let packages = [Package::parse("Remv cosmic-session [1.12.0]").unwrap()];
        let text = report(&packages, &BTreeSet::new()).to_string();
        assert!(text.starts_with("Waiting updates: 1 packages\nRisk: HIGH\n"));
        assert!(text.contains("WILL BE REMOVED: cosmic-session"));
        assert_eq!(judge("Remv libdrm2 [2.4.1]"), Risk::High);
        assert_eq!(judge("Remv cmatrix [2.0]"), Risk::Low);
    }

    #[test]
    fn long_lists_are_cut() {
        let names = (0..9).map(|number| format!("p{number}")).collect();
        assert_eq!(listed(&names), "p0, p1, p2, p3, p4, p5 and 3 more");
    }

    #[test]
    fn libraries_are_read_from_the_memory_map() {
        let maps = "7f00-7f01 r--p 00000000 fd:01 123 /usr/lib/x86_64-linux-gnu/libdrm.so.2\n\
            7f02-7f03 rw-p 00000000 00:00 0\n\
            7f04-7f05 r--s 00000000 fd:01 9 /usr/share/icons/cache\n";
        assert_eq!(
            libraries(maps).collect::<Vec<_>>(),
            ["/usr/lib/x86_64-linux-gnu/libdrm.so.2"]
        );
    }
}
