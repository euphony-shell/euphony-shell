use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use crate::{
    agent,
    config::{FACE_SIDE, LONGEST_NAME, PROFILE_FOLDER},
    image::{Image, Picture},
    lists, pngs,
    wallpaper::{self, FINE},
};

const NAME: &str = "name";
const FACE: &str = "face.png";

#[derive(Clone)]
pub struct Profile(PathBuf);

impl Profile {
    pub fn ours() -> Option<Self> {
        lists::locate(PROFILE_FOLDER).map(Self)
    }

    pub fn within(folder: PathBuf) -> Self {
        Self(folder)
    }

    pub fn name(&self) -> Option<String> {
        let name = lists::read_from(&self.0.join(NAME))?.into_iter().next()?;
        Some(name.chars().take(LONGEST_NAME).collect())
    }

    pub fn rename(&self, name: &str) -> io::Result<()> {
        let name: String = name.trim().chars().take(LONGEST_NAME).collect();
        if name.is_empty() {
            return forget(&self.0.join(NAME));
        }
        lists::write_to(&self.0.join(NAME), &[name])
    }

    pub fn face(&self) -> Option<Picture> {
        let side = FACE_SIDE as f32;
        pngs::shrink(pngs::open(&self.0.join(FACE))?, (side, side)).map(Picture::new)
    }

    pub fn wear(&self, picture: &Path) -> io::Result<Picture> {
        let pixels = wallpaper::cover(picture, (FACE_SIDE, FACE_SIDE), FINE)?;
        let solid = |&[b, g, r, _]: &[u8; 4]| [b, g, r, 255];
        let image = Image {
            pixels: pixels.as_chunks::<4>().0.iter().map(solid).collect(),
            width: FACE_SIDE as usize,
            height: FACE_SIDE as usize,
        };
        fs::create_dir_all(&self.0)?;
        let draft = self.0.join("face.new");
        let file = File::create(&draft)?;
        pngs::write(&file, &image, &[]).map_err(io::Error::other)?;
        file.sync_all()?;
        fs::rename(draft, self.0.join(FACE))?;
        Ok(Picture::new(image))
    }

    pub fn bare(&self) -> io::Result<()> {
        forget(&self.0.join(FACE))
    }
}

fn forget(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub fn account() -> String {
    agent::ourselves().map_or_else(|| "You".into(), |(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_and_a_face_are_kept_and_let_go() {
        let folder = std::env::temp_dir().join(format!("euphony-profile-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let profile = Profile::within(folder.join("profile"));
        assert!(profile.name().is_none() && profile.face().is_none());
        profile.rename("  Moon  ").unwrap();
        assert_eq!(profile.name().as_deref(), Some("Moon"));
        profile.rename(&"é".repeat(500)).unwrap();
        assert_eq!(profile.name().unwrap().chars().count(), LONGEST_NAME);
        profile.rename("   ").unwrap();
        assert!(profile.name().is_none());

        let picture = folder.join("wide.png");
        let image = Image {
            pixels: vec![[10, 200, 30, 255]; 600 * 200],
            width: 600,
            height: 200,
        };
        pngs::write(File::create(&picture).unwrap(), &image, &[]).unwrap();
        profile.wear(&picture).unwrap();
        let face = profile.face().unwrap().image;
        assert_eq!((face.width, face.height), (256, 256));
        assert!(profile.wear(&folder.join("missing.png")).is_err());
        assert!(profile.face().is_some());
        profile.bare().unwrap();
        profile.bare().unwrap();
        assert!(profile.face().is_none());
        fs::remove_dir_all(folder).unwrap();
    }
}
