use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::config::{FILM_KEY_SECONDS, FILM_QUALITY, FILM_RATE, FILM_SOUND_RATE};

const PROGRAM: &str = "ffmpeg";
const CARDS: &str = "/dev/dri";
const SPEAKERS: [&str; 4] = ["-f", "pulse", "-i", "@DEFAULT_MONITOR@"];
const COLORS: [&str; 8] = [
    "-color_range",
    "tv",
    "-colorspace",
    "bt709",
    "-color_primaries",
    "bt709",
    "-color_trc",
    "bt709",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Encoder {
    Vaapi(PathBuf),
    Nvenc,
    Processor,
}

fn program() -> Command {
    let mut command = Command::new(PROGRAM);
    command.args(["-hide_banner", "-loglevel", "error", "-y"]);
    command
}

fn tried(command: &mut Command) -> bool {
    let done = command
        .args(["-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    done.is_ok_and(|status| status.success())
}

fn cards() -> Vec<PathBuf> {
    let entries = fs::read_dir(CARDS).into_iter().flatten().flatten();
    let mut cards: Vec<PathBuf> = entries
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("renderD"))
        .map(|entry| entry.path())
        .collect();
    cards.sort();
    cards
}

impl Encoder {
    pub fn choose() -> Option<Self> {
        cards()
            .into_iter()
            .map(Self::Vaapi)
            .chain([Self::Nvenc, Self::Processor])
            .find(Self::works)
    }

    fn works(&self) -> bool {
        let mut command = program();
        self.prepare(&mut command);
        command.args(["-f", "lavfi", "-i", "color=size=640x360:rate=60"]);
        self.encode(&mut command);
        tried(command.args(["-frames:v", "2"]))
    }

    fn prepare(&self, command: &mut Command) {
        if let Self::Vaapi(card) = self {
            command.arg("-vaapi_device").arg(card);
        }
    }

    fn encode(&self, command: &mut Command) {
        let filter = match self {
            Self::Vaapi(_) => "format=nv12,hwupload",
            Self::Nvenc | Self::Processor => "format=nv12",
        };
        let (name, quality) = match self {
            Self::Vaapi(_) => ("h264_vaapi", "-qp"),
            Self::Nvenc => ("h264_nvenc", "-cq"),
            Self::Processor => ("libx264", "-crf"),
        };
        command.args(["-vf", filter, "-c:v", name, quality, FILM_QUALITY]);
        if *self == Self::Processor {
            command.args(["-preset", "ultrafast"]);
        }
    }

    pub fn start(
        &self,
        (width, height): (u32, u32),
        sound: bool,
        film: &Path,
    ) -> io::Result<Child> {
        let mut command = program();
        self.prepare(&mut command);
        command
            .args(["-copyts", "-use_wallclock_as_timestamps", "1"])
            .args(["-thread_queue_size", "4", "-f", "rawvideo"])
            .args(["-pixel_format", "nv12", "-video_size"])
            .arg(format!("{width}x{height}"))
            .args(["-framerate", &FILM_RATE.to_string()])
            .args(COLORS)
            .args(["-i", "pipe:0"]);
        if sound {
            command.args(["-thread_queue_size", "64"]).args(SPEAKERS);
        }
        command.args(["-map", "0:v"]);
        self.encode(&mut command);
        let keys =
            format!("expr:if(isnan(prev_forced_t),1,gte(t,prev_forced_t+{FILM_KEY_SECONDS}))");
        command.args(["-force_key_frames", &keys, "-fps_mode", "vfr"]);
        if sound {
            command
                .args(["-map", "1:a", "-c:a", "aac", "-b:a", FILM_SOUND_RATE])
                .arg("-shortest");
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        command
            .arg("-output_ts_offset")
            .arg(format!("-{:.3}", now.as_secs_f64()))
            .args(["-f", "matroska"])
            .arg(film)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
    }
}

pub fn hears() -> bool {
    tried(program().args(SPEAKERS).args(["-t", "0.02"]))
}

pub fn repack(from: &Path, to: &Path) -> io::Result<ExitStatus> {
    program()
        .arg("-i")
        .arg(from)
        .args(["-c", "copy"])
        .arg(to)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
}
