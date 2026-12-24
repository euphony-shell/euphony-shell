use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const PROFILES: [(&str, &str); 2] = [
    ("profile", ":"),
    ("profile-own", ":minimize,maximize,close"),
];

pub struct Settings {
    pub profile: PathBuf,
}

impl Settings {
    pub fn prepare() -> io::Result<Self> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set"))?;
        let folder = Path::new(&runtime).join("euphony-settings");
        for (name, buttons) in PROFILES {
            write_profile(&folder, name, buttons)?;
        }
        Ok(Self {
            profile: folder.join(PROFILES[0].0),
        })
    }
}

fn write_profile(folder: &Path, name: &str, buttons: &str) -> io::Result<()> {
    let keys = folder.join(format!("{name}.keys"));
    fs::create_dir_all(&keys)?;
    let content = format!("[org/gnome/desktop/wm/preferences]\nbutton-layout='{buttons}'\n");
    fs::write(keys.join("00-controls"), content)?;
    let controls = folder.join(format!("{name}.controls"));
    let compiled = Command::new("dconf")
        .arg("compile")
        .args([&controls, &keys])
        .status()?;
    if !compiled.success() {
        return Err(io::Error::other("dconf could not compile the settings"));
    }
    let sources = format!(
        "user-db:euphony\nfile-db:{}\nuser-db:cosmic\nuser-db:user\n",
        controls.display()
    );
    fs::write(folder.join(name), sources)
}
