use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, LazyLock, Mutex};

use crate::files::{FilePart, Shelf};

pub const MAX_FRAMES: usize = 8;
const INPUT: &str = "{input}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    Missing,
    Unreadable,
}

pub type Run = dyn Fn(&[String], &Path) -> io::Result<Output>;

type Frames = HashMap<(String, u64), Arc<Vec<FilePart>>>;

static KEPT: LazyLock<Mutex<Frames>> = LazyLock::new(Default::default);

pub const INSTALL: &str = if cfg!(windows) {
    "winget install ffmpeg"
} else if cfg!(target_os = "macos") {
    "brew install ffmpeg"
} else {
    "apt install ffmpeg"
};

pub fn frames(part: &FilePart) -> Result<Arc<Vec<FilePart>>, Fault> {
    let key = (part.path.to_string_lossy().into_owned(), part.size);
    let kept = || KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(frames) = kept().get(&key) {
        return Ok(frames.clone());
    }
    let inside = part.path.parent().and_then(Path::parent);
    let shelf = match inside.filter(|_| !part.hash.is_empty()) {
        Some(dir) => Shelf::new(dir),
        None => Shelf::new(std::env::temp_dir().join("malakt-mahoz-frames")),
    };
    let frames = Arc::new(cut(part, &shelf, &system)?);
    kept().insert(key, frames.clone());
    Ok(frames)
}

fn cut(part: &FilePart, shelf: &Shelf, run: &Run) -> Result<Vec<FilePart>, Fault> {
    let ran = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        run(&args, &part.path).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => Fault::Missing,
            _ => Fault::Unreadable,
        })
    };
    let probe = ran(&["-hide_banner", "-nostdin", "-i", INPUT])?;
    let length = duration(&String::from_utf8_lossy(&probe.stderr));
    let stem = part.name.rsplit_once('.').map_or(&*part.name, |(s, _)| s);
    let mut frames = Vec::new();
    for at in moments(length) {
        let seek = format!("{at:.2}");
        let out = ran(&[
            "-v",
            "error",
            "-nostdin",
            "-ss",
            &seek,
            "-i",
            INPUT,
            "-frames:v",
            "1",
            "-vf",
            "scale=w='min(768,iw)':h=-2",
            "-f",
            "image2pipe",
            "-vcodec",
            "mjpeg",
            "-",
        ])?;
        if !out.stdout.is_empty() {
            let name = format!("{stem}-{}s.jpg", at as u64);
            frames.extend(shelf.put(&name, out.stdout).ok());
        }
    }
    if frames.is_empty() {
        return Err(Fault::Unreadable);
    }
    Ok(frames)
}

fn duration(said: &str) -> Option<f64> {
    let after = said.split_once("Duration: ")?.1;
    let clock = after.split(',').next()?;
    let mut seconds = 0.;
    for field in clock.split(':') {
        seconds = seconds * 60. + field.trim().parse::<f64>().ok()?;
    }
    Some(seconds)
}

fn moments(length: Option<f64>) -> Vec<f64> {
    let Some(length) = length.filter(|l| *l > 0.) else {
        return vec![0.];
    };
    let count = (length.ceil() as usize).clamp(1, MAX_FRAMES);
    (0..count)
        .map(|at| (at as f64 + 0.5) * length / count as f64)
        .collect()
}

fn system(args: &[String], input: &Path) -> io::Result<Output> {
    let places: &[&str] = if cfg!(target_os = "macos") {
        &[
            "ffmpeg",
            "/opt/homebrew/bin/ffmpeg",
            "/usr/local/bin/ffmpeg",
        ]
    } else {
        &["ffmpeg"]
    };
    let text = input.to_string_lossy().into_owned();
    for program in places {
        match start(program, &[], args, &text) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            ran => return ran,
        }
    }
    if let Some(inside) = in_wsl(&text).filter(|_| cfg!(windows)) {
        let out = start("wsl.exe", &["--exec", "ffmpeg"], args, &inside)?;
        let said = String::from_utf8_lossy(&out.stderr);
        if out.status.success() || said.contains("Duration: ") {
            return Ok(out);
        }
    }
    Err(io::ErrorKind::NotFound.into())
}

pub fn in_wsl(path: &str) -> Option<String> {
    let (drive, rest) = path.split_once(":\\")?;
    (drive.len() == 1).then(|| {
        format!(
            "/mnt/{}/{}",
            drive.to_ascii_lowercase(),
            rest.replace('\\', "/")
        )
    })
}

fn start(program: &str, before: &[&str], args: &[String], input: &str) -> io::Result<Output> {
    let mut command = Command::new(program);
    command.args(before).stdin(Stdio::null());
    for arg in args {
        command.arg(if arg == INPUT { input } else { arg });
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.output()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(dir: &Path) -> FilePart {
        Shelf::new(dir).put("h4nd.mp4", vec![0; 64]).unwrap()
    }

    fn answer(stdout: Vec<u8>, stderr: &str) -> Output {
        Output {
            status: Default::default(),
            stdout,
            stderr: stderr.into(),
        }
    }

    #[test]
    fn frames_are_taken_evenly_over_the_video() {
        let dir = tempfile::tempdir().unwrap();
        let mut jpeg = Vec::new();
        image::RgbImage::new(2, 2)
            .write_to(&mut io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .unwrap();
        let run = move |args: &[String], _: &Path| {
            Ok(match args.iter().any(|a| a == "-ss") {
                true => answer(jpeg.clone(), ""),
                false => answer(Vec::new(), "  Duration: 00:01:20.00, start: 0"),
            })
        };
        let frames = cut(&video(dir.path()), &Shelf::new(dir.path()), &run).unwrap();
        let names: Vec<&str> = frames.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names.len(), MAX_FRAMES);
        assert_eq!(names[..2], ["h4nd-5s.jpg", "h4nd-15s.jpg"]);
    }

    #[test]
    fn a_missing_ffmpeg_is_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let run = |_: &[String], _: &Path| Err(io::ErrorKind::NotFound.into());
        let cut = cut(&video(dir.path()), &Shelf::new(dir.path()), &run);
        assert_eq!(cut.unwrap_err(), Fault::Missing);
    }

    #[test]
    fn a_short_video_has_a_frame_a_second() {
        assert_eq!(moments(Some(2.)), [0.5, 1.5]);
        assert_eq!(moments(None), [0.]);
    }

    #[test]
    fn a_windows_path_is_read_from_wsl_under_mnt() {
        assert_eq!(in_wsl(r"C:\h4nd\z3pw.mp4").unwrap(), "/mnt/c/h4nd/z3pw.mp4");
        assert_eq!(in_wsl("/h4nd/z3pw.mp4"), None);
    }
}
