//! Individual application window input. Window names are transient display
//! labels, never capture selectors. The worker pins exactly one capture item.
use super::Frame;
use anyhow::{Result, ensure};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod win32;
#[cfg(windows)]
pub(super) use win32::{Backend, devices};
#[cfg(test)]
mod fixture_check;
#[cfg(test)]
mod tests;

/// A changing desktop state is checked independently of a matching title or
/// handle. The OS is the final authority on capture-protected content.
struct Visibility {
    top_level: bool,
    visible: bool,
    minimized: bool,
    cloaked: bool,
    blocked: bool,
}
impl Visibility {
    fn check(&self) -> Result<()> {
        ensure!(
            self.top_level && self.visible && !self.minimized && !self.cloaked && !self.blocked,
            "The selected window is hidden, minimized, protected or unavailable."
        );
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Identity {
    hwnd: usize,
    process: u32,
    thread: u32,
    class: String,
    title: String,
    client: [i32; 2],
}
impl Identity {
    fn validate(&self, own_process: u32) -> Result<()> {
        ensure!(
            self.hwnd != 0 && self.process != 0 && self.thread != 0 && self.process != own_process,
            "Select a window from another application"
        );
        ensure!(
            !self.title.trim().is_empty()
                && self.title.len() <= 1024
                && !self.class.is_empty()
                && !matches!(
                    self.class.as_str(),
                    "Progman"
                        | "WorkerW"
                        | "Shell_TrayWnd"
                        | "Shell_SecondaryTrayWnd"
                        | "#32768"
                        | "#32770"
                        | "Windows.UI.Core.CoreWindow"
                )
                && !self.title.chars().any(|c| c.is_control()
                    || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
            "Select a named application window"
        );
        ensure!(
            self.client.iter().all(|v| (1..=8192).contains(v)),
            "Invalid window size"
        );
        Ok(())
    }
}
// A scan is valid for a short time and is not persisted. Every readback is
// checked against the selected identity, including title and client size.
#[derive(Clone)]
pub(super) struct Target {
    identity: Identity,
    seen: Instant,
}
impl Target {
    fn check(&self, current: &Identity) -> Result<()> {
        ensure!(
            current == &self.identity,
            "Application window changed. Scan and review it again."
        );
        Ok(())
    }
    fn review(&self, now: Instant, current: &Identity) -> Result<()> {
        ensure!(
            now.saturating_duration_since(self.seen) < Duration::from_secs(90),
            "Window list expired. Scan and review the source again."
        );
        self.check(current)
    }
}

struct Format {
    source: [usize; 2],
    size: [usize; 2],
    columns: Vec<usize>,
    rows: Vec<Option<usize>>,
}
impl Format {
    fn new([w, h]: [u32; 2]) -> Result<Self> {
        ensure!(
            (2..=4096).contains(&w) && (2..=2160).contains(&h),
            "Use a window up to 4096 × 2160 pixels"
        );
        let (width, height) = if w <= 1920 && h <= 1080 {
            (w, h)
        } else if w * 1080 > h * 1920 {
            (1920, ((h * 1920 + w / 2) / w).max(1))
        } else {
            (((w * 1080 + h / 2) / h).max(1), 1080)
        };
        let columns = (0..width).map(|x| (x * w / width * 4) as usize).collect();
        let mut rows = vec![None; h as usize];
        for y in 0..height {
            rows[(y * h / height) as usize] = Some(y as usize);
        }
        Ok(Self {
            rows,
            source: [w as usize, h as usize],
            size: [width as usize, height as usize],
            columns,
        })
    }

    // Read only initialized texels from rows of the mapped D3D11 staging
    // texture. A 4K input never needs a second full-size CPU allocation.
    fn append(&self, bgra: &mut Vec<u8>, y: usize, row: &[u8]) -> Result<()> {
        ensure!(
            y < self.source[1] && row.len() == self.source[0] * 4,
            "Invalid application window row"
        );
        let Some(out) = self.rows[y] else {
            return Ok(());
        };
        let stride = self.size[0] * 4;
        ensure!(
            bgra.len() == out * stride,
            "Application window rows out of order"
        );
        let start = bgra.len();
        if out == 0 {
            bgra.reserve_exact(stride * self.size[1]);
        }
        if self.source[0] == self.size[0] {
            bgra.extend_from_slice(row);
        } else {
            for &offset in &self.columns {
                bgra.extend_from_slice(&row[offset..offset + 4]);
            }
        }
        // WGC returns premultiplied BGRA. Flatten against black, scrubbing
        // even unused RGB bytes of fully transparent border pixels.
        for pixel in bgra[start..].chunks_exact_mut(4) {
            if pixel[3] == 0 {
                pixel[..3].fill(0);
            }
            pixel[3] = 255;
        }
        Ok(())
    }
    fn finish(&self, bgra: Vec<u8>) -> Result<Frame> {
        let [w, h] = self.size;
        ensure!(
            bgra.len() == w * h * 4,
            "Incomplete application window frame"
        );
        Ok(Frame {
            width: w as u32,
            height: h as u32,
            bgra,
        })
    }
}
