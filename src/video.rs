//! Optional motion backgrounds. The decoder is launched only by an explicit user action.
//! No video decoder or its codecs are bundled in the standalone executable.
use crate::show::ext;
use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use std::{
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;

pub fn video(path: &Path) -> bool {
    matches!(
        ext(path).as_str(),
        "mp4" | "webm" | "mkv" | "m4v" | "mov" | "avi"
    )
}
pub struct Decoder {
    process: Child,
    frames: Receiver<Arc<RenderImage>>,
}
impl Decoder {
    pub fn start(path: &Path) -> Result<Self> {
        ensure!(video(path) && path.is_file(), "Select a local video file");
        let mut cmd = Command::new("ffmpeg");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut process = cmd
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-protocol_whitelist",
                "file,pipe",
                "-stream_loop",
                "-1",
                "-re",
                "-i",
            ])
            .arg(path)
            .args([
                "-an",
                "-sn",
                "-vf",
                "fps=24,scale=1280:720:force_original_aspect_ratio=increase,crop=1280:720",
                "-pix_fmt",
                "bgra",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Install FFmpeg on PATH for video backgrounds")?;
        let mut pipe = process.stdout.take().context("Video output unavailable")?;
        let (sender, frames) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            loop {
                let mut pixels = vec![0u8; (WIDTH * HEIGHT * 4) as usize];
                if pipe.read_exact(&mut pixels).is_err() {
                    break;
                }
                let frame = Frame::new(RgbaImage::from_raw(WIDTH, HEIGHT, pixels).unwrap());
                if sender.send(Arc::new(RenderImage::new([frame]))).is_err() {
                    break;
                }
            }
        });
        Ok(Self { process, frames })
    }
    pub fn poll(&self) -> Result<Option<Arc<RenderImage>>> {
        match self.frames.try_recv() {
            Ok(frame) => Ok(Some(frame)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => anyhow::bail!("Could not decode motion background"),
        }
    }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::Decoder;
    use std::{
        process::Command,
        time::{Duration, Instant},
    };
    #[test]
    #[ignore = "requires FFmpeg"]
    fn decodes_motion_background() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("test.mp4");
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=s=480x270:r=24:d=1",
                    "-c:v",
                    "mpeg4"
                ])
                .arg(&file)
                .status()
                .unwrap()
                .success()
        );
        let decoder = Decoder::start(&file).unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        let next = || loop {
            assert!(Instant::now() < deadline);
            if let Some(frame) = decoder.poll().unwrap() {
                break frame;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let a = next();
        let b = next();
        assert_eq!(a.as_bytes(0).unwrap().len(), 1280 * 720 * 4);
        assert!(a.as_bytes(0) != b.as_bytes(0));
    }
}
