//! Operator-initiated discovery and video reception. A source descriptor
//! can only be obtained from a bounded scan. Never deserialize a connection.
#[cfg(any(windows, test))]
use super::abi;
use crate::Frame;
use anyhow::{Result, ensure};
use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
#[cfg(any(windows, test))]
mod pixels;
#[cfg(any(windows, test))]
mod stream;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

const FRESH: Duration = Duration::from_millis(850);

#[derive(Clone, Debug)]
pub struct Source {
    name: String,
    address: SocketAddr,
    seen: Instant,
}
impl Source {
    #[cfg(any(windows, test))]
    fn discovered(name: &str, address: &str, seen: Instant) -> Result<Self> {
        ensure!(
            !name.trim().is_empty()
                && name.len() <= 253
                && !name.chars().any(|c| c.is_control()
                    || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
            "Invalid NDI source name"
        );
        let endpoint = address.parse::<SocketAddr>()?;
        let local = match endpoint {
            SocketAddr::V4(v) => v.ip().is_private() || v.ip().is_link_local(),
            SocketAddr::V6(v) => v.ip().is_unique_local() || v.ip().is_unicast_link_local(),
        };
        ensure!(
            local && endpoint.port() != 0,
            "Expected a private network endpoint"
        );
        Ok(Self {
            name: name.into(),
            address: endpoint,
            seen,
        })
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn address(&self) -> SocketAddr {
        self.address
    }
    pub fn expired(&self) -> bool {
        self.seen.elapsed() > Duration::from_secs(60)
    }
}

// A rapid stop/start must not accumulate blocked DLL calls or worker threads.
#[cfg(windows)]
struct Permit;
#[cfg(windows)]
static OPEN: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
impl Permit {
    fn take() -> Result<Self> {
        ensure!(
            !OPEN.swap(true, Ordering::AcqRel),
            "Previous network source is still closing. Try again shortly."
        );
        Ok(Self)
    }
}
#[cfg(windows)]
impl Drop for Permit {
    fn drop(&mut self) {
        OPEN.store(false, Ordering::Release);
    }
}

struct Job<T> {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<T>>>,
}
impl<T: Send + 'static> Job<T> {
    #[cfg(windows)]
    fn start(job: impl FnOnce(&AtomicBool) -> Result<T> + Send + 'static) -> Result<Self> {
        let permit = Permit::take()?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("freeshow-ndi-input".into())
            .spawn(move || {
                let _permit = permit;
                ensure!(!flag.load(Ordering::Acquire), "Input cancelled");
                job(&flag)
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
    fn finished(&mut self) -> Option<Result<T>> {
        if !self.thread.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.thread
                .take()?
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("NDI worker stopped unexpectedly"))),
        )
    }
}
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

pub struct Scan(Job<Vec<Source>>);
impl Scan {
    pub fn start() -> Result<Self> {
        #[cfg(windows)]
        {
            Ok(Self(Job::start(windows::discover)?))
        }
        #[cfg(not(windows))]
        {
            anyhow::bail!("NDI reception requires Windows x64")
        }
    }
    pub fn poll(&mut self) -> Option<Result<Vec<Source>>> {
        self.0.finished()
    }
}

#[derive(Default)]
struct Slot {
    latest: Option<(Instant, Frame)>,
    dropped: u64,
    displayed: Option<Instant>,
    last_valid: Option<Instant>,
    generation: u64,
}
impl Slot {
    #[cfg(any(windows, test))]
    fn submit(&mut self, epoch: u64, at: Instant, frame: Frame) {
        if epoch != self.generation {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        self.last_valid = Some(at);
        if self.latest.replace((at, frame)).is_some() {
            self.dropped = self.dropped.saturating_add(1);
        }
    }
    // Clear the audience even if an installed runtime blocks inside capture
    // or shutdown instead of returning a timely disconnect indication.
    fn watch(&self, started: Instant, now: Instant) -> Result<()> {
        let (base, limit) = match self.last_valid {
            Some(t) => (t, Duration::from_secs(3)),
            None => (started, Duration::from_secs(10)),
        };
        ensure!(
            now.saturating_duration_since(base) < limit,
            "NDI input stopped responding"
        );
        Ok(())
    }
    fn read(&mut self, now: Instant) -> (Option<Frame>, u64) {
        let mut frame = None;
        if let Some((at, content)) = self.latest.take() {
            if now.saturating_duration_since(at) <= FRESH {
                self.displayed = Some(at);
                frame = Some(content);
            } else {
                self.dropped = self.dropped.saturating_add(1);
            }
        }
        (frame, self.dropped)
    }
    fn advance(&mut self, now: Instant) -> Result<()> {
        ensure!(
            self.displayed
                .is_some_and(|t| now.saturating_duration_since(t) <= FRESH),
            "Wait for a fresh NDI preview"
        );
        self.latest = None;
        self.displayed = None;
        self.generation = self.generation.wrapping_add(1);
        Ok(())
    }
}
pub struct Receiver {
    worker: Job<()>,
    started: Instant,
    slot: Arc<Mutex<Slot>>,
}
impl Receiver {
    pub fn open(source: &Source) -> Result<Self> {
        ensure!(
            !source.expired(),
            "Source list expired. Scan and review again."
        );
        #[cfg(windows)]
        {
            let source = source.clone();
            let slot = Arc::new(Mutex::new(Slot::default()));
            let frames = slot.clone();
            let worker = Job::start(move |stop| windows::receive(&source, stop, &frames))?;
            Ok(Self {
                worker,
                slot,
                started: Instant::now(),
            })
        }
        #[cfg(not(windows))]
        {
            anyhow::bail!("NDI reception requires Windows x64")
        }
    }
    pub fn discard_preview(&self) -> Result<()> {
        self.slot
            .lock()
            .map_err(|_| anyhow::anyhow!("NDI receiver unavailable"))?
            .advance(Instant::now())
    }
    pub fn poll(&mut self) -> Result<(Option<Frame>, u64)> {
        if let Some(status) = self.worker.finished() {
            status?;
            anyhow::bail!("NDI session ended");
        }
        let mut slot = self
            .slot
            .lock()
            .map_err(|_| anyhow::anyhow!("NDI receiver unavailable"))?;
        let now = Instant::now();
        slot.watch(self.started, now)?;
        Ok(slot.read(now))
    }
}
