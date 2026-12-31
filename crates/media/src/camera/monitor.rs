//! Monitor capture geometry and the CPU-side frame boundary. Enumeration,
//! device context ownership and GDI operations live in the Windows backend.
use super::Frame;
use anyhow::{Result, ensure};

#[cfg(windows)]
#[path = "gdi.rs"]
mod gdi;
#[cfg(windows)]
pub(crate) use gdi::{Backend, devices};

/// Never use the coordinates of a previously attached display as a fallback.
/// A user must explicitly select and preview a replacement after a mode change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    handle: usize,
    device: [u16; 32],
    interface: [u16; 128],
    rect: [i32; 4],
}
impl Target {
    fn check(&self, current: &Self) -> Result<()> {
        ensure!(
            self == current,
            "The selected monitor changed. Scan and preview it again."
        );
        Ok(())
    }
    fn format(&self) -> Result<Format> {
        let [left, top, right, bottom] = self.rect;
        let width = right.checked_sub(left).unwrap_or(0);
        let height = bottom.checked_sub(top).unwrap_or(0);
        // Fit a single physical monitor, never an unbounded virtual desktop.
        ensure!(
            (1..=16384).contains(&width)
                && (1..=16384).contains(&height)
                && i64::from(width) * i64::from(height) <= 134_217_728,
            "Unsupported monitor dimensions"
        );
        let (w, h) = if width <= 1920 && height <= 1080 {
            (width, height)
        } else if width * 1080 > height * 1920 {
            (1920, ((height * 1920 + width / 2) / width).max(1))
        } else {
            (((width * 1080 + height / 2) / height).max(1), 1080)
        };
        Ok(Format {
            source: [width, height],
            size: [w, h],
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Format {
    source: [i32; 2],
    size: [i32; 2],
}
impl Format {
    fn bytes(self) -> usize {
        (self.size[0] * self.size[1] * 4) as usize
    }
    fn frame(self, pixels: &[u8]) -> Result<Frame> {
        ensure!(pixels.len() == self.bytes(), "Incomplete monitor frame");
        // BI_RGB's fourth byte is reserved. Copy only valid color channels,
        // setting alpha in the same pass so GPUI renders the screen opaque.
        let bgra = pixels
            .chunks_exact(4)
            .map(|p| [p[0], p[1], p[2], 255])
            .collect::<Vec<_>>()
            .into_flattened();
        Ok(Frame {
            width: self.size[0] as u32,
            height: self.size[1] as u32,
            bgra,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn target(rect: [i32; 4]) -> Target {
        Target {
            handle: 5,
            device: [1; 32],
            interface: [2; 128],
            rect,
        }
    }
    #[test]
    fn scales_a_single_monitor_without_stretching_or_upscaling() {
        for (bounds, output) in [
            ([-3840, 0, 0, 2160], [1920, 1080]),
            ([0, -1920, 1080, 0], [608, 1080]),
            ([-800, -600, 0, 0], [800, 600]),
            ([400, 200, 5520, 1640], [1920, 540]),
            ([0, 0, 1, 16384], [1, 1080]),
            ([0, 0, 16384, 1], [1920, 1]),
            ([0, 0, 1920, 1080], [1920, 1080]),
        ] {
            let format = target(bounds).format().unwrap();
            assert_eq!(format.size, output);
            assert!(format.bytes() <= 1920 * 1080 * 4);
        }
    }
    #[test]
    fn zero_inverted_overflow_and_impossible_dimensions_are_rejected() {
        for bounds in [
            [0, 0, 0, 1],
            [0, 10, 20, 2],
            [i32::MIN, 0, i32::MAX, 3],
            [0, 0, 1, i32::MAX],
            [0, 0, 16384, 16384],
        ] {
            assert!(target(bounds).format().is_err());
        }
    }
    #[test]
    fn monitor_identity_mode_and_origin_must_match_the_preview() {
        let selected = target([0, 0, 1920, 1080]);
        let mut replacement = selected.clone();
        assert!(selected.check(&replacement).is_ok());
        replacement.handle += 1;
        assert!(selected.check(&replacement).is_err());
        replacement = selected.clone();
        replacement.device[1] += 1;
        assert!(selected.check(&replacement).is_err());
        replacement = selected.clone();
        replacement.interface[2] += 1;
        assert!(selected.check(&replacement).is_err());
        for rect in [[0, 0, 1280, 720], [1920, 0, 3840, 1080]] {
            assert!(selected.check(&target(rect)).is_err());
        }
    }
    #[test]
    fn synthetic_rows_stay_top_down_with_opaque_alpha() {
        let format = target([-1, -2, 1, 0]).format().unwrap();
        let pixels = [1, 2, 3, 0, 4, 5, 6, 127, 7, 8, 9, 64, 10, 11, 12, 255];
        assert!(format.frame(&pixels[..15]).is_err());
        let frame = format.frame(&pixels).unwrap();
        assert_eq!((frame.width, frame.height), (2, 2));
        assert_eq!(
            frame.bgra,
            [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
        );
    }
}
