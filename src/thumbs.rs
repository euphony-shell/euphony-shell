use std::{
    collections::HashSet,
    fs::{self, DirBuilder, OpenOptions},
    io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

use crate::{apps::data_folders, image::Image, paths::address, pngs};

const SIDE: u32 = 128;
const LARGEST: u32 = 512;
const FOLDERS: [&str; 3] = ["normal", "large", "x-large"];
const PNG: &str = "image/png";
const QUICK: u64 = 256 << 10;
const DRAFTS: &str = "/tmp/gnome-desktop-euphony";
pub const CAREFULLY: [&str; 7] = [
    "nice",
    "-n",
    "15",
    "timeout",
    "10",
    "prlimit",
    "--data=536870912",
];

struct Maker {
    command: Vec<String>,
    kinds: HashSet<String>,
}

pub struct Thumbs {
    kept: PathBuf,
    makers: OnceLock<Vec<Maker>>,
}

impl Thumbs {
    pub fn new() -> Option<Self> {
        let cache = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(std::env::home_dir()?.join(".cache")))?;
        Some(Self::within(&cache))
    }

    fn within(cache: &Path) -> Self {
        Self {
            kept: cache.join("thumbnails"),
            makers: OnceLock::new(),
        }
    }

    pub fn find(&self, path: &Path, changed: i64, kind: &str) -> Option<Image> {
        let address = address(path);
        let name = name_of(&address);
        if let Some(image) = self.recall(&FOLDERS, &name, changed, SIDE) {
            return Some(image);
        }
        let image = self.make(path, kind, SIDE)?;
        let quick = kind == PNG && fs::metadata(path).is_ok_and(|facts| facts.len() < QUICK);
        if !quick
            && !path.starts_with(&self.kept)
            && let Err(error) = self.keep(&name, &image, &address, changed)
        {
            eprintln!("cannot keep a thumbnail: {error}");
        }
        Some(image)
    }

    pub fn glance(&self, path: &Path, changed: i64) -> Option<Image> {
        let mut folders = FOLDERS;
        folders.reverse();
        self.recall(&folders, &name_of(&address(path)), changed, LARGEST)
    }

    pub fn make(&self, path: &Path, kind: &str, side: u32) -> Option<Image> {
        let limit = (side as f32, side as f32);
        if kind == PNG {
            return pngs::shrink(pngs::open(path)?, limit);
        }
        let makers = self.makers.get_or_init(makers);
        let maker = makers.iter().find(|maker| maker.kinds.contains(kind))?;
        let draft = draft().ok()?;
        let mut command = Command::new(CAREFULLY[0]);
        command
            .args(&CAREFULLY[1..])
            .env("GIO_USE_VFS", "local")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for part in &maker.command {
            match part.as_str() {
                "%s" => command.arg(side.to_string()),
                "%u" => command.arg(address(path)),
                "%i" => command.arg(path),
                "%o" => command.arg(&draft),
                part => command.arg(part),
            };
        }
        let made = command.status().is_ok_and(|status| status.success());
        let image = made
            .then(|| pngs::shrink(pngs::open(&draft)?, limit))
            .flatten();
        let _ = fs::remove_file(draft);
        image
    }

    fn recall(&self, folders: &[&str], name: &str, changed: i64, side: u32) -> Option<Image> {
        folders.iter().find_map(|folder| {
            let source = pngs::open(&self.kept.join(folder).join(name))?;
            if pngs::note(&source, "Thumb::MTime")? != changed.to_string() {
                return None;
            }
            pngs::shrink(source, (side as f32, side as f32))
        })
    }

    fn keep(
        &self,
        name: &str,
        image: &Image,
        address: &str,
        changed: i64,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let folder = self.kept.join(FOLDERS[0]);
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)?;
        let draft = folder.join(format!("{name}.{}", std::process::id()));
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&draft)?;
        let changed = changed.to_string();
        let notes = [("Thumb::URI", address), ("Thumb::MTime", &*changed)];
        let written = pngs::write(file, image, &notes).map_err(io::Error::other);
        if let Err(error) = written.and_then(|()| fs::rename(&draft, folder.join(name))) {
            let _ = fs::remove_file(draft);
            return Err(error.into());
        }
        Ok(())
    }
}

fn name_of(address: &str) -> String {
    format!("{}.png", hex(md5(address.as_bytes())))
}

fn draft() -> io::Result<PathBuf> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let number = COUNT.fetch_add(1, Ordering::Relaxed);
    let draft = format!("{DRAFTS}-{}-{number}.png", std::process::id());
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&draft)?;
    Ok(draft.into())
}

fn makers() -> Vec<Maker> {
    let folders = data_folders().into_iter();
    let entries = folders.flat_map(|folder| fs::read_dir(folder.join("thumbnailers")));
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    let texts = paths
        .iter()
        .filter_map(|path| fs::read_to_string(path).ok());
    texts.filter_map(|text| maker(&text)).collect()
}

fn maker(text: &str) -> Option<Maker> {
    let value = |name: &str| {
        let mut lines = text.lines().filter_map(|line| line.split_once('='));
        lines.find_map(|(key, value)| (key.trim() == name).then_some(value.trim()))
    };
    Some(Maker {
        command: value("Exec")?
            .split_whitespace()
            .map(String::from)
            .collect(),
        kinds: value("MimeType")?.split(';').map(String::from).collect(),
    })
}

fn hex(bytes: [u8; 16]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn md5(message: &[u8]) -> [u8; 16] {
    const TURNS: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    let mut state = [0x6745_2301_u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut data = message.to_vec();
    data.push(0x80);
    data.resize(data.len().next_multiple_of(64), 0);
    if data.len() - message.len() < 9 {
        data.resize(data.len() + 64, 0);
    }
    let length = data.len();
    data[length - 8..].copy_from_slice(&(message.len() as u64 * 8).to_le_bytes());
    for block in data.as_chunks::<64>().0 {
        let words = block.as_chunks::<4>().0;
        let [mut a, mut b, mut c, mut d] = state;
        for step in 0..64 {
            let (mixed, word) = match step / 16 {
                0 => ((b & c) | (!b & d), step),
                1 => ((d & b) | (!d & c), (5 * step + 1) % 16),
                2 => (b ^ c ^ d, (3 * step + 5) % 16),
                _ => (c ^ (b | !d), 7 * step % 16),
            };
            let sine = (((step + 1) as f64).sin().abs() * 4_294_967_296.0) as u32;
            let sum = a
                .wrapping_add(mixed)
                .wrapping_add(sine)
                .wrapping_add(u32::from_le_bytes(words[word]));
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(TURNS[step / 16][step % 4]));
        }
        for (total, part) in state.iter_mut().zip([a, b, c, d]) {
            *total = total.wrapping_add(part);
        }
    }
    let mut digest = [0; 16];
    for (place, word) in digest.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *place = word.to_le_bytes();
    }
    digest
}

#[cfg(test)]
mod tests {
    use std::{fmt::Write, fs::File, os::unix::fs::PermissionsExt};

    use super::*;

    fn picture(side: usize, color: [u8; 4]) -> Image {
        Image {
            pixels: vec![color; side * side],
            width: side,
            height: side,
        }
    }

    #[test]
    fn digests_match_the_published_ones() {
        let digest = |words: &str| hex(md5(words.as_bytes()));
        assert_eq!(digest(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(digest("message digest"), "f96b697d7cb7938d525a2f31aaf161d0");
        let long = "1234567890".repeat(8);
        assert_eq!(digest(&long), "57edf4a22be3c955ac49da2e2107b67a");
        assert_eq!(digest(&"a".repeat(55)), "ef1772b6dff9a122358552954ad0df65");
        assert_eq!(digest(&"a".repeat(56)), "3b0c8ac703f828b04c6c197006d17218");
        assert_eq!(digest(&"a".repeat(64)), "014842d480b571495a4a0363793f7367");
    }

    #[test]
    fn thumbnails_are_kept_until_the_file_changes() {
        let folder = std::env::temp_dir().join(format!("euphony-thumbs-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let thumbs = Thumbs::within(&folder.join("cache"));
        let path = folder.join("red one.png");
        let mut noise = picture(400, [0, 0, 255, 255]);
        let mut seed = 7_u32;
        for pixel in noise.pixels.iter_mut().skip(200 * 400) {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [_, a, b, c] = seed.to_be_bytes();
            *pixel = [a, b, c, 255];
        }
        pngs::write(File::create(&path).unwrap(), &noise, &[]).unwrap();
        assert!(fs::metadata(&path).unwrap().len() > QUICK);
        let first = thumbs.find(&path, 5, PNG).unwrap();
        assert_eq!(
            (first.width, first.height, first.pixels[0]),
            (128, 128, [0, 0, 255, 255])
        );
        let kept = folder.join("cache/thumbnails/normal");
        let files: Vec<_> = fs::read_dir(&kept).unwrap().flatten().collect();
        assert_eq!(files.len(), 1);
        assert_eq!(
            files[0].metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&kept).unwrap().permissions().mode() & 0o777,
            0o700
        );

        let blue = picture(400, [255, 0, 0, 255]);
        pngs::write(File::create(&path).unwrap(), &blue, &[]).unwrap();
        let color = |changed| thumbs.find(&path, changed, PNG).unwrap().pixels[0];
        assert_eq!(color(5), [0, 0, 255, 255]);
        assert_eq!(color(6), [255, 0, 0, 255]);
        assert_eq!(fs::read_dir(&kept).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn other_kinds_are_made_by_the_programs_of_the_system() {
        let folder = std::env::temp_dir().join(format!("euphony-makers-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let thumbs = Thumbs::within(&folder);
        let ready = folder.join("ready.png");
        pngs::write(
            File::create(&ready).unwrap(),
            &picture(20, [9, 8, 7, 255]),
            &[],
        )
        .unwrap();
        let text = format!(
            "[Thumbnailer]\nExec=cp {} %o\nMimeType=a/b;a/c;\n",
            ready.display()
        );
        let broken = maker("Exec=false %o\nMimeType=a/d;").unwrap();
        let _ = thumbs.makers.set(vec![maker(&text).unwrap(), broken]);
        assert!(maker("Exec=cp").is_none());
        let file = folder.join("file");
        fs::write(&file, "words").unwrap();
        let image = thumbs.find(&file, 1, "a/c").unwrap();
        assert_eq!((image.width, image.pixels[0]), (20, [9, 8, 7, 255]));
        for kind in ["a/d", "a/e"] {
            assert!(thumbs.find(&folder.join("other"), 1, kind).is_none());
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_draft_belongs_to_nobody_else() {
        let (one, other) = (draft().unwrap(), draft().unwrap());
        assert_ne!(one, other);
        for draft in [one, other] {
            let facts = fs::metadata(&draft).unwrap();
            assert_eq!(
                (facts.len(), facts.permissions().mode() & 0o777),
                (0, 0o600)
            );
            fs::remove_file(draft).unwrap();
        }
    }

    #[test]
    fn documents_have_a_picture_when_the_system_can_draw_them() {
        if !Path::new("/usr/share/thumbnailers/evince.thumbnailer").exists() {
            return;
        }
        let folder = std::env::temp_dir().join(format!("euphony-papers-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("one page.pdf");
        let parts = [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R>>",
            "<</Length 26>>stream\n1 0 0 rg 0 0 200 100 re f\nendstream",
        ];
        let mut paper = String::from("%PDF-1.4\n");
        for (number, part) in (1..).zip(parts) {
            let _ = writeln!(paper, "{number} 0 obj{part}endobj");
        }
        paper.push_str("trailer<</Root 1 0 R>>\n%%EOF\n");
        fs::write(&path, paper).unwrap();
        let image = Thumbs::within(&folder).find(&path, 1, "application/pdf");
        let image = image.expect("no picture of a document");
        assert_eq!((image.width, image.height), (128, 64));
        let [blue, green, red, _] = image.pixels[image.pixels.len() / 2];
        assert!(red > 240 && blue < 15 && green < 15);
        fs::remove_dir_all(folder).unwrap();
    }
}
