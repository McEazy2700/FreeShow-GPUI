use super::{Frame, abi};
use anyhow::{Result, ensure};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Format {
    width: usize,
    height: usize,
    stride: usize,
    alpha: bool,
    out_w: usize,
    out_h: usize,
}
impl Format {
    pub(super) fn check(v: &abi::Video) -> Result<Self> {
        ensure!(!v.pixels.is_null(), "NDI frame has no pixels");
        ensure!(
            (2..=4096).contains(&v.width) && (2..=2160).contains(&v.height),
            "NDI input must be at most 4096 × 2160"
        );
        ensure!(
            (v.width * 4..=65536).contains(&v.stride)
                && i64::from(v.stride) * i64::from(v.height) <= 64 * 1024 * 1024,
            "Invalid NDI line size"
        );
        ensure!(
            v.scan == 1
                && (1..=1_000_000).contains(&v.rate)
                && (1..=1_000_000).contains(&v.divisor)
                && v.rate <= 240 * v.divisor
                && (0.0..=32.).contains(&v.aspect),
            "Unsupported NDI video timing"
        );
        let alpha = match &v.format.to_le_bytes() {
            b"BGRX" => false,
            b"BGRA" => true,
            _ => anyhow::bail!("Expected BGRX or BGRA video"),
        };
        let scale = (1920. / v.width as f64)
            .min(1080. / v.height as f64)
            .min(1.);
        Ok(Self {
            width: v.width as usize,
            height: v.height as usize,
            stride: v.stride as usize,
            alpha,
            out_w: (scale * v.width as f64).round().clamp(1., 1920.) as usize,
            out_h: (scale * v.height as f64).round().clamp(1., 1080.) as usize,
        })
    }
    pub(super) fn compatible(self, next: Self) -> bool {
        (self.width, self.height, self.alpha) == (next.width, next.height, next.alpha)
    }
    // Safety: the installed runtime must own a live, validated video buffer
    // of height rows with at least width * 4 initialized bytes per row. Do
    // not materialize or copy uninitialized row padding or runtime metadata.
    pub(super) unsafe fn copy(self, src: *const u8, mut dest: Vec<u8>) -> Frame {
        dest.resize(self.out_w * self.out_h * 4, 0);
        for (y, out) in dest.chunks_exact_mut(self.out_w * 4).enumerate() {
            let pos = (y * self.height / self.out_h) * self.stride;
            let row = unsafe { std::slice::from_raw_parts(src.add(pos), self.width * 4) };
            if self.out_w == self.width {
                out.copy_from_slice(row);
            } else {
                for (x, pixel) in out.chunks_exact_mut(4).enumerate() {
                    let off = (x * self.width / self.out_w) * 4;
                    pixel.copy_from_slice(&row[off..off + 4]);
                }
            }
            if !self.alpha {
                for a in out[3..].iter_mut().step_by(4) {
                    *a = 255;
                }
            }
        }
        Frame {
            width: self.out_w as u32,
            height: self.out_h as u32,
            bgra: dest,
        }
    }
}
