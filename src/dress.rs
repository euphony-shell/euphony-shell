use std::{
    fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use crate::{
    config::{
        LOGIN_FONTS, LOGIN_LOOK, LOGIN_LOOK_FOLDER, PROFILE_FOLDER, SETTINGS_FILE, STYLE_FILE,
        THEME_FILE, USER_FONTS, WALLPAPER_FILE,
    },
    lists,
    mono::Family,
    style,
    text::Text,
    wallpaper,
};

const READABLE: u32 = 0o644;
const PROFILE: [&str; 2] = ["name", "face.png"];

pub fn wardrobe() -> Option<PathBuf> {
    let chosen = std::env::var_os(LOGIN_LOOK).map(PathBuf::from);
    let folder = chosen.unwrap_or_else(|| LOGIN_LOOK_FOLDER.into());
    folder.is_dir().then_some(folder)
}

pub fn run() -> io::Result<()> {
    wardrobe().map_or(Ok(()), |folder| dress(&folder))
}

fn dress(folder: &Path) -> io::Result<()> {
    let place = |file: &str| folder.join(Path::new(file).file_name().unwrap_or_default());
    for file in [THEME_FILE, SETTINGS_FILE] {
        copy(lists::locate(file).as_deref(), &place(file))?;
    }
    copy(wallpaper::lock_place().as_deref(), &place(WALLPAPER_FILE))?;
    let profile = lists::locate(PROFILE_FOLDER);
    let copied = place(PROFILE_FOLDER);
    fs::create_dir_all(&copied)?;
    for file in PROFILE {
        let from = profile.as_ref().map(|profile| profile.join(file));
        copy(from.as_deref(), &copied.join(file))?;
    }
    let mut style = style::load();
    style.font = pack(style.font.or_else(usual_font), &folder.join(LOGIN_FONTS))?;
    let draft = folder.join("style.draft");
    style.save(&draft)?;
    copy(Some(&draft), &place(STYLE_FILE))?;
    fs::remove_file(draft)
}

fn usual_font() -> Option<Family> {
    let home = std::env::home_dir()?;
    let files: Vec<_> = USER_FONTS.iter().map(|font| home.join(font)).collect();
    let files: Vec<_> = files.into_iter().filter(|file| file.exists()).collect();
    let name = (!files.is_empty()).then(Text::new)??.family().to_owned();
    Some(Family { name, files })
}

fn pack(font: Option<Family>, folder: &Path) -> io::Result<Option<Family>> {
    let Some(mut font) = font else {
        return Ok(None);
    };
    fs::create_dir_all(folder)?;
    for file in &mut font.files {
        let copied = folder.join(file.file_name().unwrap_or_default());
        copy(Some(file), &copied)?;
        *file = copied;
    }
    for old in fs::read_dir(folder)?.flatten().map(|old| old.path()) {
        if !font.files.contains(&old) {
            fs::remove_file(old)?;
        }
    }
    Ok(Some(font))
}

fn copy(from: Option<&Path>, to: &Path) -> io::Result<()> {
    let content = match from.map(fs::read) {
        Some(Ok(content)) => content,
        Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {
            return match fs::remove_file(to) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
    };
    if fs::read(to).is_ok_and(|there| there == content) {
        return Ok(());
    }
    let mut draft = to.as_os_str().to_owned();
    draft.push(".new");
    fs::write(&draft, content)?;
    fs::set_permissions(&draft, fs::Permissions::from_mode(READABLE))?;
    fs::rename(draft, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_copied_replaced_and_taken_away() {
        let folder = std::env::temp_dir().join(format!("euphony-dress-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("from"), folder.join("to"));
        fs::write(&from, "one").unwrap();
        copy(Some(&from), &to).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"one");
        assert_eq!(to.metadata().unwrap().permissions().mode() & 0o777, 0o644);
        let written = to.metadata().unwrap().modified().unwrap();
        copy(Some(&from), &to).unwrap();
        assert_eq!(to.metadata().unwrap().modified().unwrap(), written);
        fs::write(&from, "two").unwrap();
        copy(Some(&from), &to).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"two");
        copy(Some(&folder.join("missing")), &to).unwrap();
        assert!(!to.exists());
        copy(None, &to).unwrap();
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_the_fonts_in_use_are_packed() {
        let folder = std::env::temp_dir().join(format!("euphony-fonts-{}", std::process::id()));
        let packed = folder.join("packed");
        fs::create_dir_all(&folder).unwrap();
        let family = |name: &str| {
            let file = folder.join(name);
            fs::write(&file, name).unwrap();
            Some(Family {
                name: name.into(),
                files: vec![file],
            })
        };
        let first = pack(family("a.ttf"), &packed).unwrap().unwrap();
        assert_eq!(first.files, [packed.join("a.ttf")]);
        pack(family("b.ttf"), &packed).unwrap();
        assert!(!packed.join("a.ttf").exists() && packed.join("b.ttf").exists());
        assert!(pack(None, &packed).unwrap().is_none());
        fs::remove_dir_all(folder).unwrap();
    }
}
