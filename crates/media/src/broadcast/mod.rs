//! Opt-in audience sender and private network video input. No startup
//! discovery, saved connections, SDK redistribution or automatic sharing.
use anyhow::{Result, ensure};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

/// Keep the Windows multithreaded apartment available between short-lived
/// media sessions. Otherwise closing the recorder can unload WinRT services
/// immediately before the next playback worker starts using them.
#[cfg(windows)]
pub struct MediaRuntime(windows::Win32::System::Com::CO_MTA_USAGE_COOKIE);

#[cfg(windows)]
impl MediaRuntime {
    pub fn new() -> Result<Self> {
        // Does not change the apartment chosen by the GPUI window thread.
        Ok(Self(unsafe {
            windows::Win32::System::Com::CoIncrementMTAUsage()?
        }))
    }
}

#[cfg(windows)]
impl Drop for MediaRuntime {
    fn drop(&mut self) {
        // Each guard owns exactly one successful increment.
        let _ = unsafe { windows::Win32::System::Com::CoDecrementMTAUsage(self.0) };
    }
}

#[cfg(any(windows, test))]
mod abi;
#[cfg(windows)]
pub(crate) mod capture;
#[cfg(windows)]
mod loader;
pub mod receive;
pub mod record;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    name: String,
    groups: String,
    fps: u32,
}
impl Request {
    pub fn new(name: &str, groups: &str, fps: u32) -> Result<Self> {
        ensure!(
            matches!(fps, 15 | 25 | 30),
            "Choose 15, 25 or 30 frames per second"
        );
        let valid = |s: &str| {
            !s.trim().is_empty()
                && s.len() <= 96
                && !s
                    .chars()
                    .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        };
        ensure!(
            valid(name),
            "Use a short source name without reserved characters"
        );
        ensure!(groups.len() <= 192, "Group names are too long");
        let groups = if groups.trim().is_empty() {
            String::new()
        } else {
            let list: Vec<_> = groups.split(',').collect();
            ensure!(
                list.len() <= 8 && list.iter().all(|s| valid(s)),
                "Enter up to eight comma-separated groups"
            );
            list.iter().map(|s| s.trim()).collect::<Vec<_>>().join(",")
        };
        Ok(Self {
            name: name.trim().to_owned(),
            groups,
            fps,
        })
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn groups(&self) -> &str {
        &self.groups
    }
    pub fn fps(&self) -> u32 {
        self.fps
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub size: [u32; 2],
    pub sent: u64,
    pub skipped: u64,
    pub receivers: u32,
}

pub struct Session {
    status: Arc<Mutex<Status>>,
    stopped: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<()>>>,
    #[cfg(windows)]
    binding: Option<capture::Binding>,
}
impl Session {
    #[cfg(windows)]
    pub fn start(hwnd: isize, request: Request) -> Result<Self> {
        // Mark the actual HWND while GPUI still owns it on this thread. A
        // recycled HWND cannot silently retarget an existing stream.
        let binding = capture::Binding::new(hwnd)?;
        let target = binding.target();
        let status = Arc::new(Mutex::new(Status::default()));
        let stopped = Arc::new(AtomicBool::new(false));
        let (stop, stats) = (stopped.clone(), status.clone());
        let worker = std::thread::Builder::new()
            .name("freeshow-ndi".into())
            .spawn(move || {
                let result = run(target, request, &stop, &stats);
                if stop.load(Ordering::Acquire) {
                    Ok(())
                } else {
                    result
                }
            })?;
        Ok(Self {
            binding: Some(binding),
            worker: Some(worker),
            status,
            stopped,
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
    /// Never wait for a driver or network operation on the GPUI thread.
    pub fn finished(&mut self) -> Option<Result<()>> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        let result =
            self.worker.take()?.join().unwrap_or_else(|_| {
                Err(anyhow::anyhow!("Video sharing worker stopped unexpectedly"))
            });
        self.stop();
        Some(result)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop()
    }
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Crop {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}
#[cfg(any(windows, test))]
impl Crop {
    fn new(source: [i32; 2], origin: [i32; 2], size: [i32; 2]) -> Result<Self> {
        let [w, h] = source;
        let [x, y] = origin;
        let [width, height] = size;
        ensure!(
            (2..=4320).contains(&w) && (2..=2400).contains(&h),
            "Audience window exceeds capture bounds"
        );
        ensure!(
            (2..=4096).contains(&width) && (2..=2160).contains(&height),
            "Use an audience window up to 4096 × 2160"
        );
        ensure!(
            x >= 0 && y >= 0 && x <= w - width && y <= h - height,
            "Window content changed. Review before sharing again."
        );
        // NDI encodes 4:2:2. Drop only the unmatched rightmost pixel.
        Ok(Self {
            x: x as u32,
            y: y as u32,
            width: (width & !1) as u32,
            height: height as u32,
        })
    }
    fn len(self) -> usize {
        self.width as usize * self.height as usize * 4
    }
    #[cfg(test)]
    fn copy(self, src: &[u8], pitch: usize, dest: &mut [u8]) -> Result<()> {
        ensure!(
            pitch > 0 && src.len() / pitch >= self.height as usize,
            "Short mapped image"
        );
        unsafe { self.mapped_rows(src.as_ptr(), pitch, self.copy_into(dest)?) }
    }
    fn copy_into(self, dest: &mut [u8]) -> Result<impl FnMut(usize, &[u8]) -> Result<()>> {
        ensure!(dest.len() == self.len(), "Incomplete capture buffer");
        let stride = self.width as usize * 4;
        Ok(move |y: usize, row: &[u8]| {
            dest[y * stride..(y + 1) * stride].copy_from_slice(row);
            Ok(())
        })
    }
    // Safety: src must describe a mapped staging texture with height rows
    // and at least width * 4 initialized bytes at every row start.
    unsafe fn mapped_rows(
        self,
        src: *const u8,
        pitch: usize,
        mut consume: impl FnMut(usize, &[u8]) -> Result<()>,
    ) -> Result<()> {
        let stride = self.width as usize * 4;
        ensure!(
            !src.is_null() && (stride..=65536).contains(&pitch),
            "Invalid video capture stride"
        );
        for y in 0..self.height as usize {
            let row = unsafe { std::slice::from_raw_parts(src.add(y * pitch), stride) };
            consume(y, row)?;
        }
        Ok(())
    }
}

#[cfg(windows)]
fn run(
    target: capture::Target,
    request: Request,
    stop: &AtomicBool,
    stats: &Mutex<Status>,
) -> Result<()> {
    use anyhow::Context;
    use std::time::{Duration, Instant};
    let _com = capture::Apartment::new()?;
    let mut capture = capture::Capture::new(target)
        .context("Capture the audience output using Windows 10 2004 or later")?;
    let crop = capture.crop();
    let mut pixels = vec![0u8; crop.len()];
    let mut state = Status {
        size: [crop.width, crop.height],
        ..Status::default()
    };
    let mut sender = None;
    let start = Instant::now();
    let period = Duration::from_nanos(1_000_000_000 / request.fps as u64);
    let mut next = start;
    let mut refresh = start;
    // Two GPU buffers and one reusable CPU image. Synchronous SDK sends
    // bound in-flight traffic to one frame, even for a slow receiver.
    while !stop.load(Ordering::Acquire) {
        let now = Instant::now();
        if now < next {
            std::thread::park_timeout(next - now);
            continue;
        }
        capture.check()?;
        let fresh = capture.read(&mut pixels)?;
        if sender.is_none() {
            if !fresh {
                ensure!(
                    start.elapsed() < Duration::from_secs(5),
                    "Windows did not deliver an audience frame"
                );
                next = now + Duration::from_millis(15);
                continue;
            }
            if stop.load(Ordering::Acquire) {
                break;
            }
            sender = Some(loader::Sender::new(&request)?);
        }
        let Some(sender) = &sender else {
            break;
        };
        if refresh <= now {
            state.receivers = sender.receivers();
            refresh = now + Duration::from_millis(250);
        }
        let interval = if state.receivers == 0 {
            Duration::from_millis(200)
        } else {
            period
        };
        state.skipped = state
            .skipped
            .saturating_add((now.duration_since(next).as_nanos() / interval.as_nanos()) as u64);
        if stop.load(Ordering::Acquire) {
            break;
        }
        capture.check()?;
        sender.send(crop, &mut pixels, request.fps)?;
        state.sent = state.sent.saturating_add(1);
        *stats.lock().unwrap_or_else(|e| e.into_inner()) = state;
        next = now + interval;
    }
    Ok(())
}
