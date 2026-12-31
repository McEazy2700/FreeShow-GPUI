use super::{Slot, abi, pixels::Format};
use anyhow::{Result, ensure};
use std::{
    ptr::null_mut,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(super) struct Connection {
    pub raw: abi::Handle,
    pub capture: abi::Capture,
    pub release: abi::Release,
    pub connected: abi::Connected,
}
struct Held<'a> {
    owner: &'a Connection,
    video: abi::Video,
}
impl Drop for Held<'_> {
    fn drop(&mut self) {
        unsafe { (self.owner.release)(self.owner.raw, &self.video) }
    }
}

enum Event<'a> {
    Empty,
    Status,
    Frame(Held<'a>),
}
impl Connection {
    fn next(&self, timeout: u32) -> Result<Event<'_>> {
        let mut video = abi::Video::default();
        let kind = unsafe { (self.capture)(self.raw, &mut video, null_mut(), null_mut(), timeout) };
        match kind {
            0 => Ok(Event::Empty),
            1 => Ok(Event::Frame(Held { owner: self, video })),
            100 => Ok(Event::Status),
            101 => anyhow::bail!("NDI source changed. Review the source again."),
            _ => anyhow::bail!("NDI video connection failed"),
        }
    }
    fn drain(&self) -> Result<()> {
        // Failed drains stop the take. Never present preview frames buffered
        // by the SDK, even when the sender is running faster than the receiver.
        for _ in 0..32 {
            if matches!(self.next(0)?, Event::Empty) {
                return Ok(());
            }
        }
        anyhow::bail!("Could not clear the NDI preview queue")
    }
    pub(super) fn pump(&self, stop: &AtomicBool, frames: &Mutex<Slot>) -> Result<()> {
        let slot = || frames.lock().unwrap_or_else(|e| e.into_inner());
        let mut epoch = 0;
        let mut expected: Option<Format> = None;
        let mut next_copy = Instant::now();
        let mut deadline = next_copy + Duration::from_secs(7);
        while !stop.load(Ordering::Acquire) {
            ensure!(
                Instant::now() < deadline,
                "NDI video timed out. Check the source and scan again."
            );
            if expected.is_some() {
                ensure!(
                    unsafe { (self.connected)(self.raw) } > 0,
                    "NDI source disconnected"
                );
            }
            let generation = slot().generation;
            if generation != epoch {
                self.drain()?;
                epoch = generation;
                next_copy = Instant::now();
            }
            let at = Instant::now();
            let Event::Frame(held) = self.next(80)? else {
                if at.elapsed() < Duration::from_millis(1) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                continue;
            };
            let format = Format::check(&held.video)?;
            if let Some(last) = expected {
                ensure!(
                    last.compatible(format),
                    "NDI format changed. Review the source again."
                );
            }
            expected = Some(format);
            let received = Instant::now();
            deadline = received + Duration::from_secs(3);
            if received + Duration::from_millis(2) < next_copy {
                let mut s = slot();
                s.dropped = s.dropped.saturating_add(1);
                continue;
            }
            // Absorb small scheduling variations from a nominal 30 fps source
            // without building up a burst allowance after a slow frame.
            next_copy = received.max(next_copy) + Duration::from_nanos(1_000_000_000 / 30);
            // Copy while Held owns the frame. Never store a DLL buffer in GPUI.
            let frame = unsafe { format.copy(held.video.pixels, Vec::new()) };
            drop(held);
            slot().submit(epoch, at, frame);
        }
        Ok(())
    }
}
