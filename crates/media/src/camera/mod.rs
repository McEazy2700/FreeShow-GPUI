//! Opt-in, video-only capture. A worker owns the native device. No file,
//! URL, command line or imported show can create a device descriptor.
use super::Frame;
use anyhow::{Context, Result, ensure};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

#[cfg(any(windows, test))]
mod monitor;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(not(windows))]
#[path = "gst.rs"]
mod platform;
#[cfg(any(windows, test))]
mod window;

#[derive(Clone)]
pub struct Device {
    name: String,
    id: String,
    #[cfg(windows)]
    monitor: Option<monitor::Target>,
    #[cfg(windows)]
    window: Option<window::Target>,
}
impl Device {
    #[cfg(windows)]
    pub fn is_monitor(&self) -> bool {
        self.monitor.is_some()
    }
    #[cfg(windows)]
    pub fn is_window(&self) -> bool {
        self.window.is_some()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Call on an operator request, off the UI thread. Enumeration never starts
/// a stream. Only descriptors returned by the OS can be passed to open.
pub fn devices() -> Result<Vec<Device>> {
    platform::devices()
}

/// Explicitly separate from the camera scan. No device context or bitmap
/// is created until the user confirms the selected display for preview.
#[cfg(windows)]
pub fn monitors() -> Result<Vec<Device>> {
    monitor::devices()
}

/// Enumerate only on request. These descriptors contain temporary window
/// identities and labels. They are never accepted from saved shows.
#[cfg(windows)]
pub fn application_windows() -> Result<Vec<Device>> {
    window::devices()
}

const FRAME_INTERVAL: Duration = Duration::from_millis(33);
const LOST: Duration = Duration::from_secs(6);

#[derive(Default)]
struct Mailbox {
    latest: Option<Frame>,
    dropped: u64,
    generation: u64,
    heartbeat: Option<Instant>,
    fault: Option<String>,
}
impl Mailbox {
    fn receive(&mut self, frame: Frame, generation: u64) -> Result<()> {
        if self.generation != generation {
            return Ok(());
        }
        ensure!(
            (1..=1920).contains(&frame.width) && (1..=1080).contains(&frame.height),
            "Invalid capture dimensions"
        );
        ensure!(
            frame.bgra.len() == (frame.width * frame.height * 4) as usize,
            "Invalid capture pixels"
        );
        if self.latest.replace(frame).is_some() {
            self.dropped = self.dropped.saturating_add(1);
        }
        Ok(())
    }
    fn take(&mut self) -> Result<()> {
        self.poll()?;
        self.generation = self.generation.wrapping_add(1);
        Ok(())
    }
    fn poll(&mut self) -> Result<Option<Frame>> {
        if let Some(err) = &self.fault {
            anyhow::bail!("{err}");
        }
        ensure!(
            !self.heartbeat.is_some_and(|at| at.elapsed() > LOST),
            "Application window capture stopped responding"
        );
        Ok(self.latest.take())
    }
}
// Do not queue more device initializations while the OS is processing a
// privacy prompt or releasing a previous capture session.
static BUSY: AtomicBool = AtomicBool::new(false);
struct Lease;
impl Lease {
    fn acquire() -> Result<Self> {
        ensure!(
            BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok(),
            "A capture session is still active. Wait briefly and try again."
        );
        Ok(Self)
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}
enum Backend {
    Camera(platform::Backend),
    #[cfg(windows)]
    Monitor(monitor::Backend),
    #[cfg(windows)]
    Window(window::Backend),
}
struct Session {
    backend: Backend,
    _lease: Lease,
}
enum Sample {
    Frame(Frame),
    Waiting,
    #[cfg(any(windows, test))]
    Still,
}
impl Session {
    fn poll(&mut self, _take: bool) -> Result<Sample> {
        let frame = match &mut self.backend {
            Backend::Camera(camera) => camera.poll()?,
            #[cfg(windows)]
            Backend::Monitor(monitor) => monitor.poll()?,
            #[cfg(windows)]
            Backend::Window(window) => return window.poll(_take),
        };
        Ok(frame.map_or(Sample::Waiting, Sample::Frame))
    }
}
pub struct Camera {
    mailbox: Arc<Mutex<Mailbox>>,
    // Closing the sole sender wakes a sleeping worker without blocking GPUI.
    _lifetime: mpsc::Sender<()>,
    worker: std::thread::JoinHandle<()>,
}
impl Camera {
    pub fn open(device: &Device) -> Result<Self> {
        let lease = Lease::acquire()?;
        let device = device.clone();
        #[cfg(windows)]
        let window = device.is_window();
        #[cfg(not(windows))]
        let window = false;
        Self::spawn(window, move || {
            #[cfg(windows)]
            let backend = if let Some(target) = device.window.as_ref() {
                Backend::Window(window::Backend::open(target)?)
            } else if let Some(target) = device.monitor.as_ref() {
                Backend::Monitor(monitor::Backend::open(target)?)
            } else {
                Backend::Camera(platform::Backend::open(&device)?)
            };
            #[cfg(not(windows))]
            let backend = Backend::Camera(platform::Backend::open(&device)?);
            let mut session = Session {
                backend,
                _lease: lease,
            };
            Ok(move |take| session.poll(take))
        })
    }
    fn spawn<F>(window: bool, open: impl FnOnce() -> Result<F> + Send + 'static) -> Result<Self>
    where
        F: FnMut(bool) -> Result<Sample>,
    {
        let mailbox = Arc::new(Mutex::new(Mailbox {
            heartbeat: window.then(Instant::now),
            ..Default::default()
        }));
        let out = mailbox.clone();
        let (tx, rx) = mpsc::channel::<()>();
        let worker = std::thread::Builder::new()
            .name("freeshow-camera".into())
            .spawn(move || {
                let run = || -> Result<()> {
                    if let Err(mpsc::TryRecvError::Disconnected) = rx.try_recv() {
                        return Ok(());
                    }
                    let mut poll = open()?;
                    let mut last = Instant::now();
                    let mut wake = Duration::ZERO;
                    let mut generation = 0;
                    loop {
                        match rx.recv_timeout(wake) {
                            Err(RecvTimeoutError::Disconnected) | Ok(()) => return Ok(()),
                            Err(RecvTimeoutError::Timeout) => {}
                        }
                        let started = Instant::now();
                        let current = out
                            .lock()
                            .map_err(|_| anyhow::anyhow!("Capture state unavailable"))?
                            .generation;
                        let take = current != generation;
                        generation = current;
                        if take {
                            last = started;
                        }
                        let sample = poll(take)?;
                        let mut box_ = out
                            .lock()
                            .map_err(|_| anyhow::anyhow!("Capture state unavailable"))?;
                        if window {
                            box_.heartbeat = Some(Instant::now());
                        }
                        match sample {
                            Sample::Frame(frame) => {
                                box_.receive(frame, generation)?;
                                last = Instant::now();
                            }
                            Sample::Waiting => ensure!(
                                last.elapsed() < LOST,
                                "No video frames. Check permissions and reconnect the source."
                            ),
                            #[cfg(any(windows, test))]
                            Sample::Still => last = Instant::now(),
                        }
                        wake = FRAME_INTERVAL.saturating_sub(started.elapsed());
                    }
                };
                if let Err(e) = run()
                    && let Ok(mut shared) = out.lock()
                {
                    shared.latest = None;
                    shared.fault = Some(format!("{e:#}"));
                }
            })
            .context("Cannot start video capture worker")?;
        Ok(Self {
            mailbox,
            _lifetime: tx,
            worker,
        })
    }
    /// Called before a manual Take. Discard any frame queued while the
    /// operator was still reviewing the private preview.
    pub fn discard_preview(&self) -> Result<()> {
        let mut mailbox = self
            .mailbox
            .lock()
            .map_err(|_| anyhow::anyhow!("Capture state unavailable"))?;
        mailbox.take()
    }
    pub fn poll(&self) -> Result<Option<Frame>> {
        self.poll_with_drops().map(|(frame, _)| frame)
    }
    pub fn poll_with_drops(&self) -> Result<(Option<Frame>, u64)> {
        let mut mailbox = self
            .mailbox
            .lock()
            .map_err(|_| anyhow::anyhow!("Capture state unavailable"))?;
        let frame = mailbox.poll()?;
        // Keep the mailbox locked across the exit check, so a real device
        // error cannot race this fallback for a crashed platform worker.
        ensure!(!self.worker.is_finished(), "Video capture worker stopped");
        Ok((frame, mailbox.dropped))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pixels(n: u8) -> Frame {
        Frame {
            width: 2,
            height: 1,
            bgra: vec![n; 8],
        }
    }
    #[test]
    fn camera_lease_excludes_overlapping_starts() {
        let one = Lease::acquire().unwrap();
        assert!(Lease::acquire().is_err());
        drop(one);
        assert!(Lease::acquire().is_ok());
    }
    #[test]
    fn latest_only_and_rejects_bad_frames() {
        let mut box_ = Mailbox::default();
        for v in 0..100 {
            box_.receive(pixels(v), 0).unwrap();
        }
        assert_eq!(box_.dropped, 99);
        assert_eq!(box_.poll().unwrap().unwrap().bgra, vec![99; 8]);
        assert!(box_.poll().unwrap().is_none());
        let mut oversized = pixels(0);
        oversized.width = u32::MAX;
        assert!(box_.receive(oversized, 0).is_err());
        let mut short = pixels(0);
        short.bgra.pop();
        assert!(box_.receive(short, 0).is_err());
    }
    #[test]
    fn take_rejects_frames_already_being_captured() {
        let mut mailbox = Mailbox::default();
        mailbox.take().unwrap();
        mailbox.receive(pixels(7), 0).unwrap();
        assert!(mailbox.poll().unwrap().is_none());
        mailbox.receive(pixels(8), 1).unwrap();
        assert_eq!(mailbox.poll().unwrap().unwrap().bgra, vec![8; 8]);
    }
    #[test]
    fn dropping_camera_stops_the_device_worker() {
        struct Closed(mpsc::SyncSender<()>);
        impl Drop for Closed {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let camera = Camera::spawn(false, move || {
            let closed = Closed(tx);
            Ok(move |_| {
                let _keep = &closed;
                Ok(Sample::Frame(pixels(18)))
            })
        })
        .unwrap();
        let start = Instant::now();
        while camera.poll().unwrap().is_none() {
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(camera);
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
    }
    #[test]
    fn failed_capture_discards_stale_preview() {
        let camera = Camera::spawn(false, || {
            let mut first = true;
            Ok(move |_| {
                if std::mem::take(&mut first) {
                    Ok(Sample::Frame(pixels(1)))
                } else {
                    anyhow::bail!("Unplugged")
                }
            })
        })
        .unwrap();
        let start = Instant::now();
        loop {
            if let Err(e) = camera.poll() {
                assert!(e.to_string().contains("Unplugged"));
                assert!(camera.mailbox.lock().unwrap().latest.is_none());
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
