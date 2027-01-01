//! In-process media playback. Each player owns a platform session on a worker
//! thread. A slow UI can skip frames but can never build up a queue of them.
pub mod broadcast;
pub mod camera;
mod output;
pub mod speech;
mod stream;
pub use stream::AudioStream;
#[cfg(any(windows, test))]
mod readback;
use anyhow::{Context, Result, ensure};
pub use output::{Endpoint, OutputUnavailable, outputs};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    time::{Duration, Instant},
};
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(not(windows))]
#[path = "gst.rs"]
mod platform;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    Pause(bool),
    Mute(bool),
    Volume(u8),
    Repeat(bool),
    Seek(u64),
}
#[derive(Debug, Default, Copy, Clone, PartialEq)]
pub struct Status {
    pub paused: bool,
    pub muted: bool,
    pub repeat: bool,
    pub volume: u8,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub ended: bool,
}
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}
#[derive(Default)]
struct Shared {
    pending_seeks: usize,
    frame: Option<(Frame, Option<u64>)>,
    frame_end_ms: Option<u64>,
    error: Option<anyhow::Error>,
    status: Status,
}
enum Origin {
    File(url::Url),
    Stream(mpsc::Receiver<stream::Packet>),
}
pub struct Player {
    streaming: bool,
    caption_clock: Arc<AtomicBool>,
    frame_clock: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    send: SyncSender<Control>,
    shared: Arc<Mutex<Shared>>,
}
impl Drop for Player {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}
impl Player {
    pub fn open(path: &Path, video: bool) -> Result<Self> {
        Self::open_on(path, video, None)
    }
    pub fn open_on(path: &Path, video: bool, device: Option<Endpoint>) -> Result<Self> {
        Self::open_at(path, video, 100, false, device)
    }
    /// Start at the requested gain before the first sample is audible.
    pub fn open_audio(path: &Path, volume: u8) -> Result<Self> {
        Self::open_audio_on(path, volume, None)
    }
    pub fn open_audio_on(path: &Path, volume: u8, device: Option<Endpoint>) -> Result<Self> {
        ensure!(volume <= 100, "Maximum volume is 100%");
        Self::open_at(path, false, volume, true, device)
    }
    fn open_at(
        path: &Path,
        video: bool,
        volume: u8,
        precise: bool,
        device: Option<Endpoint>,
    ) -> Result<Self> {
        ensure!(path.is_file(), "Media file missing");
        let uri = url::Url::from_file_path(path.canonicalize()?)
            .map_err(|_| anyhow::anyhow!("Unsupported media path"))?;
        ensure!(uri.host_str().is_none(), "Choose a local file");
        Self::run(Origin::File(uri), video, volume, precise, device)
    }
    fn run(
        origin: Origin,
        video: bool,
        volume: u8,
        precise: bool,
        device: Option<Endpoint>,
    ) -> Result<Self> {
        let streaming = matches!(origin, Origin::Stream(_));
        let status = Status {
            paused: false,
            muted: video,
            repeat: video,
            volume,
            ..Status::default()
        };
        let shared = Arc::new(Mutex::new(Shared {
            status,
            ..Default::default()
        }));
        let out = shared.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stopped = cancelled.clone();
        let caption_clock = Arc::new(AtomicBool::new(false));
        let subtitles = caption_clock.clone();
        let frame_clock = Arc::new(AtomicBool::new(false));
        let timestamps = frame_clock.clone();
        let (send, rx) = mpsc::sync_channel::<Control>(32);
        std::thread::Builder::new()
            .name("freeshow-media".into())
            .spawn(move || {
                let run = || -> Result<()> {
                    let mut backend = match origin {
                        Origin::File(uri) => platform::Backend::open(
                            uri.as_str(),
                            video,
                            volume,
                            device.as_ref(),
                            &stopped,
                        )?,
                        // Start silently. Mute, pause and volume changes can
                        // arrive while a remote connection is buffering.
                        Origin::Stream(rx) => platform::Backend::stream(
                            stream::Input::prepare(rx, stopped.clone())?,
                            0,
                            device.as_ref(),
                        )?,
                    };
                    let mut state = status;
                    if streaming {
                        let snapshot = out.lock().unwrap();
                        if stopped.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        state = snapshot.status;
                        // Producers of streaming controls hold the same lock.
                        // The last requested value for each setting wins.
                        while rx.try_recv().is_ok() {}
                        drop(snapshot);
                        if state.paused {
                            backend.control(Control::Pause(true))?;
                        }
                        if state.muted {
                            backend.control(Control::Mute(true))?;
                        }
                        backend.control(Control::Volume(state.volume))?;
                    }
                    let start = Instant::now();
                    let mut received = false;
                    let mut last_position = None;
                    let mut wake = Duration::ZERO;
                    loop {
                        if stopped.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        let mut sought = false;
                        match rx.recv_timeout(wake) {
                            Err(RecvTimeoutError::Disconnected) => return Ok(()),
                            Err(RecvTimeoutError::Timeout) => {}
                            Ok(command) => {
                                backend.control(command)?;
                                match command {
                                    Control::Pause(v) => state.paused = v,
                                    Control::Volume(v) => state.volume = v,
                                    Control::Mute(v) => state.muted = v,
                                    Control::Repeat(v) => state.repeat = v,
                                    Control::Seek(ms) => {
                                        sought = true;
                                        state.position_ms = ms;
                                        state.ended = false;
                                    }
                                }
                                last_position = None;
                            }
                        }
                        let timed = video && timestamps.load(Ordering::Relaxed);
                        #[cfg(not(windows))]
                        {
                            backend.time_frames = timed;
                        }
                        let frame = backend.tick(&mut state)?;
                        // Keep each timestamp with its decoded pixels, even when
                        // subsequent position queries advance the shared clock.
                        let mut frame_ms = None;
                        if timed && frame.is_some() {
                            #[cfg(not(windows))]
                            {
                                frame_ms = backend.frame_ms;
                            }
                            #[cfg(windows)]
                            {
                                // WinRT frame-server copies have no PTS. Sample
                                // the current playback session at readback.
                                let mut snapshot = Status {
                                    position_ms: u64::MAX,
                                    ..state
                                };
                                backend.position(&mut snapshot);
                                if snapshot.position_ms != u64::MAX {
                                    frame_ms = Some(snapshot.position_ms);
                                    state = snapshot;
                                    last_position = Some(Instant::now());
                                }
                            }
                        }
                        if last_position.is_none_or(|i: Instant| {
                            i.elapsed()
                                >= Duration::from_millis(
                                    if timed || precise || subtitles.load(Ordering::Relaxed) {
                                        16
                                    } else {
                                        200
                                    },
                                )
                        }) {
                            backend.position(&mut state);
                            last_position = Some(Instant::now());
                        }
                        if video
                            && !received
                            && !state.paused
                            && start.elapsed() > Duration::from_secs(15)
                        {
                            anyhow::bail!("No video frames. Check the installed codecs.")
                        }
                        let mut slot = out.lock().unwrap();
                        if sought {
                            slot.pending_seeks -= 1;
                        }
                        // A control may arrive while a previous decode is in flight.
                        // Never reuse such a frame as the target of a seek.
                        if slot.pending_seeks > 0 {
                            wake = Duration::ZERO;
                            continue;
                        }
                        if streaming {
                            // Keep pending UI controls immediate during buffering.
                            slot.status.position_ms = state.position_ms;
                            slot.status.ended = state.ended;
                        } else {
                            slot.status = state;
                        }
                        if let Some(frame) = frame {
                            received = true;
                            // A slow consumer must still receive the final
                            // in-range frame, even when decoding has run on.
                            if slot
                                .frame_end_ms
                                .is_none_or(|end| frame_ms.is_some_and(|ms| ms < end))
                            {
                                slot.frame = Some((frame, frame_ms));
                            }
                        }
                        wake = Duration::from_millis(if video && !state.paused && !state.ended {
                            8
                        } else if precise && !state.paused && !state.ended {
                            20
                        } else {
                            80
                        });
                    }
                };
                if let Err(e) = run() {
                    out.lock().unwrap().error.get_or_insert(e);
                    stopped.store(true, Ordering::Release);
                }
            })
            .context("Start media worker")?;
        Ok(Self {
            streaming,
            send,
            shared,
            cancelled,
            caption_clock,
            frame_clock,
        })
    }
    pub fn control(&self, c: Control) -> Result<()> {
        ensure!(
            !self.streaming || !matches!(c, Control::Seek(_) | Control::Repeat(_)),
            "Live streams cannot seek or loop"
        );
        if let Control::Volume(n) = c {
            ensure!(n <= 100, "Maximum volume is 100%");
        }
        if self.streaming {
            let mut slot = self.shared.lock().unwrap();
            self.send
                .try_send(c)
                .context("Stream controls unavailable")?;
            match c {
                Control::Pause(v) => slot.status.paused = v,
                Control::Volume(v) => slot.status.volume = v,
                Control::Mute(v) => slot.status.muted = v,
                Control::Seek(_) | Control::Repeat(_) => unreachable!(),
            }
            return Ok(());
        }
        if matches!(c, Control::Seek(_)) {
            let mut s = self.shared.lock().unwrap();
            self.send
                .try_send(c)
                .context("Playback controls unavailable")?;
            s.pending_seeks += 1;
            s.frame = None;
            return Ok(());
        }
        self.send
            .try_send(c)
            .context("Playback controls unavailable")
    }
    pub fn poll(&self) -> Result<Option<Frame>> {
        Ok(self.poll_timed()?.map(|(frame, _)| frame))
    }
    /// Opt in to the extra timing work only when enforcing a clip boundary.
    /// The optional end is exclusive and prevents a later frame from
    /// overwriting the last eligible one before the consumer polls.
    pub fn enable_frame_clock(&self, end_ms: Option<u64>) {
        let mut slot = self.shared.lock().unwrap();
        slot.frame = None;
        slot.frame_end_ms = end_ms;
        self.frame_clock.store(true, Ordering::Relaxed);
    }
    /// Frame with stream time in milliseconds, or no timestamp when disabled
    /// or unavailable. Windows uses the session clock sampled at readback.
    pub fn poll_timed(&self) -> Result<Option<(Frame, Option<u64>)>> {
        let mut slot = self.shared.lock().unwrap();
        if let Some(e) = &slot.error {
            if let Some(route) = e.downcast_ref::<OutputUnavailable>() {
                return Err(route.clone().into());
            }
            anyhow::bail!("{e:#}");
        }
        Ok(slot.frame.take())
    }
    /// Measure actual playback position more often while following a subtitle track.
    pub fn caption_clock(&self, enabled: bool) {
        self.caption_clock.store(enabled, Ordering::Relaxed);
    }
    pub fn status(&self) -> Status {
        self.shared.lock().unwrap().status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wait(p: &Player, condition: impl Fn(Status) -> bool) {
        let start = Instant::now();
        while !condition(p.status()) {
            p.poll().unwrap();
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "Unexpected state {:?}",
                p.status()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    #[test]
    fn playback_and_transport() {
        let p = Player::open(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/motion.mp4")
                .as_path(),
            true,
        )
        .unwrap();
        let start = Instant::now();
        let frame = || loop {
            if let Some(frame) = p.poll().unwrap() {
                return frame;
            }
            assert!(start.elapsed() < Duration::from_secs(18), "No video frames");
            std::thread::sleep(Duration::from_millis(15));
        };
        let a = frame();
        assert_eq!((a.width, a.height), (160, 90));
        assert_eq!(a.bgra.len(), 160 * 90 * 4);
        while a.bgra == frame().bgra {
            assert!(start.elapsed() < Duration::from_secs(18), "Frozen frame");
        }
        wait(&p, |s| s.duration_ms > 1000);
        p.control(Control::Pause(true)).unwrap();
        p.control(Control::Volume(33)).unwrap();
        p.control(Control::Mute(false)).unwrap();
        p.control(Control::Repeat(false)).unwrap();
        wait(&p, |s| s.paused && !s.repeat && !s.muted && s.volume == 33);
        p.control(Control::Seek(0)).unwrap();
        p.control(Control::Pause(false)).unwrap();
        wait(&p, |s| s.ended);
        assert!(p.control(Control::Volume(101)).is_err());
    }
}

#[cfg(test)]
mod motion;
