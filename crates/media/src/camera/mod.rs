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

#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(not(windows))]
#[path = "gst.rs"]
mod platform;

#[derive(Clone)]
pub struct Device {
    name: String,
    id: String,
}
impl Device {
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Call on an operator request, off the UI thread. Enumeration never starts
/// a stream. Only descriptors returned by the OS can be passed to open.
pub fn devices() -> Result<Vec<Device>> {
    platform::devices()
}

const FRAME_INTERVAL: Duration = Duration::from_millis(33);
const LOST: Duration = Duration::from_secs(6);

#[derive(Default)]
struct Mailbox {
    latest: Option<Frame>,
    fault: Option<String>,
}
impl Mailbox {
    fn receive(&mut self, frame: Frame) -> Result<()> {
        ensure!(
            (1..=1920).contains(&frame.width) && (1..=1080).contains(&frame.height),
            "Invalid camera dimensions"
        );
        ensure!(
            frame.bgra.len() == (frame.width * frame.height * 4) as usize,
            "Invalid camera pixels"
        );
        self.latest = Some(frame);
        Ok(())
    }
    fn poll(&mut self) -> Result<Option<Frame>> {
        if let Some(err) = &self.fault {
            anyhow::bail!("{err}");
        }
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
            "A camera session is still active. Wait briefly and try again."
        );
        Ok(Self)
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}
struct Session {
    backend: platform::Backend,
    _lease: Lease,
}
impl Session {
    fn poll(&mut self) -> Result<Option<Frame>> {
        self.backend.poll()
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
        Self::spawn(move || {
            let mut session = Session {
                backend: platform::Backend::open(&device)?,
                _lease: lease,
            };
            Ok(move || session.poll())
        })
    }
    fn spawn<F>(open: impl FnOnce() -> Result<F> + Send + 'static) -> Result<Self>
    where
        F: FnMut() -> Result<Option<Frame>>,
    {
        let mailbox = Arc::new(Mutex::new(Mailbox::default()));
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
                    loop {
                        match rx.recv_timeout(wake) {
                            Err(RecvTimeoutError::Disconnected) | Ok(()) => return Ok(()),
                            Err(RecvTimeoutError::Timeout) => {}
                        }
                        let started = Instant::now();
                        if let Some(frame) = poll()? {
                            out.lock()
                                .map_err(|_| anyhow::anyhow!("Capture state unavailable"))?
                                .receive(frame)?;
                            last = Instant::now();
                        } else {
                            ensure!(
                                last.elapsed() < LOST,
                                "No camera frames. Check permissions and reconnect the device."
                            );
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
            .context("Cannot start camera worker")?;
        Ok(Self {
            mailbox,
            _lifetime: tx,
            worker,
        })
    }
    pub fn poll(&self) -> Result<Option<Frame>> {
        let mut mailbox = self
            .mailbox
            .lock()
            .map_err(|_| anyhow::anyhow!("Capture state unavailable"))?;
        let frame = mailbox.poll()?;
        // Keep the mailbox locked across the exit check, so a real device
        // error cannot race this fallback for a crashed platform worker.
        ensure!(!self.worker.is_finished(), "Camera worker stopped");
        Ok(frame)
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
            box_.receive(pixels(v)).unwrap();
        }
        assert_eq!(box_.poll().unwrap().unwrap().bgra, vec![99; 8]);
        assert!(box_.poll().unwrap().is_none());
        let mut oversized = pixels(0);
        oversized.width = u32::MAX;
        assert!(box_.receive(oversized).is_err());
        let mut short = pixels(0);
        short.bgra.pop();
        assert!(box_.receive(short).is_err());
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
        let camera = Camera::spawn(move || {
            let closed = Closed(tx);
            Ok(move || {
                let _keep = &closed;
                Ok(Some(pixels(18)))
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
        let camera = Camera::spawn(|| {
            let mut first = true;
            Ok(move || {
                if std::mem::take(&mut first) {
                    Ok(Some(pixels(1)))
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
