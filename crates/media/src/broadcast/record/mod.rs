//! Local, opt-in audience recording. The worker owns its capture buffers and
//! encoder. Only status and stop requests cross the UI thread boundary.
use super::Status;
#[cfg(windows)]
use super::capture;
use anyhow::{Result, ensure};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};
#[cfg(windows)]
mod aac;
pub mod audio;
#[cfg(any(windows, test))]
pub mod avc;
#[cfg(any(windows, test))]
mod color;
#[cfg(windows)]
mod encoder;
pub mod live;
pub mod opus;

pub struct Recording {
    stopped: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
    worker: Option<JoinHandle<Result<Saved>>>,
    #[cfg(windows)]
    binding: Option<capture::Binding>,
}
#[derive(Debug)]
pub struct Saved {
    pub path: PathBuf,
    pub frames: u64,
    pub interrupted: Option<String>,
}
impl Recording {
    #[cfg(windows)]
    pub fn start(hwnd: isize, path: PathBuf, fps: u32) -> Result<Self> {
        Self::start_with_audio(hwnd, path, fps, None)
    }
    #[cfg(windows)]
    pub fn start_with_audio(
        hwnd: isize,
        path: PathBuf,
        fps: u32,
        audio: Option<audio::Audio>,
    ) -> Result<Self> {
        check(&path, fps)?;
        let binding = capture::Binding::new(hwnd)?;
        let target = binding.target();
        let status = Arc::new(Mutex::new(Status::default()));
        let stopped = Arc::new(AtomicBool::new(false));
        let (stop, stats) = (stopped.clone(), status.clone());
        let worker = std::thread::Builder::new()
            .name("freeshow-record".into())
            .spawn(move || run(target, path, fps, &stop, &stats, audio))?;
        Ok(Self {
            binding: Some(binding),
            status,
            stopped,
            worker: Some(worker),
        })
    }
    pub fn status(&self) -> Status {
        *self.status.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn stop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        #[cfg(windows)]
        {
            self.binding = None;
        }
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
    }
    pub fn stopping(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
    pub fn finished(&mut self) -> Option<Result<Saved>> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        self.stop();
        Some(join(self.worker.take()?))
    }
    pub fn close(mut self) -> Result<Saved> {
        self.stop();
        join(
            self.worker
                .take()
                .ok_or_else(|| anyhow::anyhow!("Recording has already ended"))?,
        )
    }
}
fn join(worker: JoinHandle<Result<Saved>>) -> Result<Saved> {
    worker
        .join()
        .unwrap_or_else(|_| Err(anyhow::anyhow!("Recording worker exited unexpectedly")))
}
impl Drop for Recording {
    fn drop(&mut self) {
        self.stop()
    }
}
pub fn check(path: &std::path::Path, fps: u32) -> Result<()> {
    let name = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("Use a local MP4 filename"))?;
    ensure!(matches!(fps, 15 | 25 | 30), "Select 15, 25 or 30 fps");
    ensure!(
        path.is_absolute()
            && !name.starts_with(r"\\")
            && !name.starts_with("//")
            && path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| !s.contains(':') && !s.chars().any(char::is_control))
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("mp4")),
        "Use a new local MP4 filename"
    );
    ensure!(
        !path.try_exists()?,
        "Choose a new filename. A file already exists."
    );
    Ok(())
}

#[cfg(any(windows, test))]
fn timing(tick: u64, fps: u32) -> (i64, i64) {
    let t = |n: u64| (n * 10_000_000 / fps as u64) as i64;
    (t(tick), t(tick + 1) - t(tick))
}

#[cfg(windows)]
fn run(
    target: capture::Target,
    path: PathBuf,
    fps: u32,
    stop: &AtomicBool,
    stats: &Mutex<Status>,
    mut mic: Option<audio::Audio>,
) -> Result<Saved> {
    use anyhow::Context;
    use std::time::{Duration, Instant};
    let _com = capture::Apartment::new()?;
    let mut source = capture::Capture::new(target).context("Opening Windows audience capture")?;
    let crop = source.crop();
    let height = crop.height & !1;
    ensure!(
        crop.width >= 64 && height >= 64,
        "Open a larger output to record video"
    );
    let mut data = vec![0u8; crop.len()];
    let mut state = Status {
        size: [crop.width, height],
        ..Status::default()
    };
    let folder = tempfile::Builder::new()
        .prefix(".freeshow-")
        .tempdir_in(path.parent().context("Recording folder unavailable")?)?;
    let temp = folder.path().join("audience.mp4");
    let mut encoder = encoder::Encoder::with_audio(
        &temp,
        crop.width,
        height,
        fps,
        mic.as_ref().map(audio::Audio::rate),
    )?;
    let mut audio_end = 0;
    let start = Instant::now();
    let mut clock = None;
    let mut next = 0;
    let result = (|| -> Result<()> {
        while !stop.load(Ordering::Acquire) {
            let tick = if let Some(origin) = clock {
                let elapsed = Instant::now().duration_since(origin);
                ensure!(
                    elapsed < Duration::from_secs(12 * 3600),
                    "12 hour recording limit"
                );
                let due = Duration::from_nanos((next * 1_000_000_000u64).div_ceil(fps as u64));
                if elapsed < due {
                    std::thread::park_timeout(due - elapsed);
                    continue;
                }
                (elapsed.as_nanos() * fps as u128 / 1_000_000_000) as u64
            } else {
                0
            };
            source.check()?;
            let fresh = source.read(&mut data)?;
            if clock.is_none() {
                if !fresh {
                    ensure!(
                        start.elapsed() < Duration::from_secs(5),
                        "Windows delivered no audience frames"
                    );
                    std::thread::park_timeout(Duration::from_millis(15));
                    continue;
                }
                if let Some(audio) = &mut mic {
                    audio.discard_preroll();
                }
                clock = Some(Instant::now());
            }
            if stop.load(Ordering::Acquire) {
                break;
            }
            source.check()?;
            let (t, d) = timing(tick, fps);
            if let (Some(audio), Some(origin)) = (&mut mic, clock) {
                // Keep a short interleave delay for callback arrival jitter.
                audio.write_until(origin, (t - 1_000_000).max(0), |pcm, start, duration| {
                    encoder.audio(pcm, start, duration)
                })?;
            }
            encoder.write(&data[..crop.width as usize * height as usize * 4], t, d)?;
            audio_end = t + d;
            state.skipped += tick.saturating_sub(next);
            next = tick + 1;
            state.sent += 1;
            *stats.lock().unwrap_or_else(|e| e.into_inner()) = state;
        }
        Ok(())
    })();
    drop(source);
    let tail = if let (Some(audio), Some(origin)) = (&mut mic, clock) {
        audio.write_until(origin, audio_end, |pcm, start, duration| {
            encoder.audio(pcm, start, duration)
        })
    } else {
        Ok(())
    };
    drop(mic);
    encoder.finish().context("Finalizing MP4")?;
    let result = result.and(tail);
    if state.sent == 0 {
        result?;
        anyhow::bail!("Recording ended before the first frame")
    }
    let interrupted = result
        .err()
        .filter(|_| !stop.load(Ordering::Acquire))
        .map(|e| format!("{e:#}"));
    let file = tempfile::TempPath::try_from_path(temp)?;
    ensure!(
        std::fs::metadata(&file)?.len() > 0,
        "Encoder returned empty output"
    );
    if let Err(error) = file.persist_noclobber(&path) {
        // An unrelated file can appear during a long show. Preserve both
        // files, including our finalized video, even in that case.
        let recovered = error
            .path
            .keep()
            .context("Cannot preserve the completed MP4")?;
        let _ = folder.keep();
        return Ok(Saved {
            path: recovered,
            frames: state.sent,
            interrupted: Some(format!(
                "New destination unavailable. Saved in the recovery folder ({})",
                error.error
            )),
        });
    }
    Ok(Saved {
        path,
        frames: state.sent,
        interrupted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_times_cover_one_hour_without_rounding_drift() {
        for fps in [15, 25, 30] {
            let mut elapsed = 0;
            for i in 0..3600 * fps {
                let (pts, d) = timing(i as u64, fps);
                assert_eq!(pts, elapsed);
                elapsed += d;
            }
            assert_eq!(elapsed, 36_000_000_000);
        }
    }
    #[test]
    fn destinations_are_local_new_mp4_files() {
        let root = std::env::temp_dir();
        let valid = root.join(format!("freeshow-test-video-{}.MP4", std::process::id()));
        check(&valid, 25).unwrap();
        assert!(check(&valid, 99).is_err());
        for file in [
            PathBuf::from("x.mp4"),
            root.join("x.mp3"),
            root.join("bad:movie.mp4"),
            PathBuf::from("//server/shared/movie.mp4"),
        ] {
            assert!(check(&file, 30).is_err());
        }
    }
}
