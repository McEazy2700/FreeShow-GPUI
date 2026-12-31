//! Gaussian approximation with three separable box passes. The running
//! sum costs two samples per pixel per axis regardless of blur radius.
//! Accumulate premultiplied BGRA so invisible colors cannot tint edges.

pub(super) const MAX_BYTES: usize = 128 * 1024 * 1024;
const VIDEO_PIXELS: usize = 640 * 360;
const PHOTO_PIXELS: usize = 1280 * 720;
const MAX_AXIS: usize = 4096;
type Pixel = [f32; 4];

#[derive(Default)]
pub(super) struct Scratch {
    pixels: Vec<Pixel>,
    horizontal: Vec<Pixel>,
    sums: Vec<Pixel>,
}

#[derive(Debug)]
struct Grid {
    width: usize,
    height: usize,
    step: usize,
    radii: [usize; 3],
}

impl Grid {
    fn new(w: usize, h: usize, sigma: f32, video: bool) -> Self {
        let limit = if video { VIDEO_PIXELS } else { PHOTO_PIXELS };
        // Broad blurs contain little high-frequency information. A smaller
        // box-averaged image saves CPU, scratch space and texture bandwidth.
        let mut step = ((sigma / 2.) as usize)
            .min(w.min(h) / 8)
            .max(w.max(h).div_ceil(MAX_AXIS))
            .max(((w * h) as f32 / limit as f32).sqrt().ceil() as usize)
            .max(1);
        while w.div_ceil(step) * h.div_ceil(step) > limit {
            step += 1;
        }
        let width = w.div_ceil(step);
        let height = h.div_ceil(step);
        let sigma = sigma / step as f32;
        // Variance of an odd box of radius r is r(r+1)/3. Pick two
        // neighboring radii and mix them to approximate the requested σ².
        let variance = sigma * sigma;
        let low = ((1. + 4. * variance).sqrt() * 0.5 - 0.5).floor().max(0.);
        let more = (3. * (variance - low * (low + 1.)) / (2. * (low + 1.)))
            .round()
            .clamp(0., 3.) as usize;
        let radii = std::array::from_fn(|i| low as usize + usize::from(i < more));
        Self {
            width,
            height,
            step,
            radii,
        }
    }
}

#[inline]
fn scale(v: Pixel, k: f32) -> Pixel {
    [v[0] * k, v[1] * k, v[2] * k, v[3] * k]
}
#[inline]
fn add(v: Pixel, p: Pixel) -> Pixel {
    [v[0] + p[0], v[1] + p[1], v[2] + p[2], v[3] + p[3]]
}
#[inline]
fn sub(v: Pixel, p: Pixel) -> Pixel {
    [v[0] - p[0], v[1] - p[1], v[2] - p[2], v[3] - p[3]]
}

impl Scratch {
    fn sample(&mut self, bytes: &[u8], source_width: usize, grid: &Grid) {
        let Grid {
            width,
            height,
            step,
            ..
        } = *grid;
        self.pixels.resize(width * height, [0.; 4]);
        let stride = source_width * 4;
        if step == 1 {
            for (out, p) in self.pixels.iter_mut().zip(bytes.chunks_exact(4)) {
                let a = p[3] as f32;
                *out = [p[0] as f32 * a, p[1] as f32 * a, p[2] as f32 * a, a];
            }
            return;
        }
        for (out, band) in self
            .pixels
            .chunks_exact_mut(width)
            .zip(bytes.chunks(stride * step))
        {
            out.fill([0.; 4]);
            for line in band.chunks_exact(stride) {
                for (sum, block) in out.iter_mut().zip(line.chunks(4 * step)) {
                    let mut v = [0u32; 4];
                    for p in block.chunks_exact(4) {
                        let a = p[3] as u32;
                        v[0] += p[0] as u32 * a;
                        v[1] += p[1] as u32 * a;
                        v[2] += p[2] as u32 * a;
                        v[3] += a;
                    }
                    *sum = add(*sum, v.map(|c| c as f32));
                }
            }
            let rows = band.len() / stride;
            for (x, pixel) in out.iter_mut().enumerate() {
                let columns = (source_width - x * step).min(step);
                *pixel = scale(*pixel, 1. / (rows * columns) as f32);
            }
        }
    }

    fn pass(&mut self, w: usize, h: usize, r: usize) {
        let k = 1. / (2 * r + 1) as f32;
        self.horizontal.resize(w * h, [0.; 4]);
        for (src, row) in self
            .pixels
            .chunks_exact(w)
            .zip(self.horizontal.chunks_exact_mut(w))
        {
            let mut acc = scale(src[0], (r + 1) as f32);
            for i in 1..=r {
                acc = add(acc, src[i.min(w - 1)]);
            }
            for (x, out) in row.iter_mut().enumerate() {
                *out = scale(acc, k);
                acc = add(
                    acc,
                    sub(src[(x + r + 1).min(w - 1)], src[x.saturating_sub(r)]),
                );
            }
        }
        // Update all columns together, keeping reads contiguous.
        self.sums.resize(w, [0.; 4]);
        for (v, p) in self.sums.iter_mut().zip(&self.horizontal[..w]) {
            *v = scale(*p, (r + 1) as f32);
        }
        for i in 1..=r {
            let base = i.min(h - 1) * w;
            for (v, p) in self.sums.iter_mut().zip(&self.horizontal[base..base + w]) {
                *v = add(*v, *p);
            }
        }
        for (y, row) in self.pixels.chunks_exact_mut(w).enumerate() {
            let entering = (y + r + 1).min(h - 1) * w;
            let leaving = y.saturating_sub(r) * w;
            let enter = &self.horizontal[entering..entering + w];
            let leave = &self.horizontal[leaving..leaving + w];
            for (((out, sum), plus), minus) in
                row.iter_mut().zip(&mut self.sums).zip(enter).zip(leave)
            {
                *out = scale(*sum, k);
                *sum = add(*sum, sub(*plus, *minus));
            }
        }
    }

    pub(super) fn run(
        &mut self,
        bytes: &[u8],
        w: usize,
        h: usize,
        sigma: f32,
        video: bool,
    ) -> Option<(Vec<u8>, usize, usize)> {
        if w == 0
            || h == 0
            || w.checked_mul(h)?.checked_mul(4)? != bytes.len()
            || bytes.len() > MAX_BYTES
            || !sigma.is_finite()
            || !(0.0..=100.).contains(&sigma)
        {
            return None;
        }
        if sigma == 0. {
            return Some((bytes.to_vec(), w, h));
        }
        let grid = Grid::new(w, h, sigma, video);
        self.sample(bytes, w, &grid);
        for r in grid.radii {
            if r != 0 {
                self.pass(grid.width, grid.height, r);
            }
        }
        let mut data = Vec::with_capacity(self.pixels.len() * 4);
        for &[b, g, r, a] in &self.pixels {
            let color = if a < 0.5 {
                [0; 4]
            } else {
                let inv = 1. / a;
                [
                    (b * inv + 0.5) as u8,
                    (g * inv + 0.5) as u8,
                    (r * inv + 0.5) as u8,
                    (a + 0.5) as u8,
                ]
            };
            data.extend_from_slice(&color);
        }
        Some((data, grid.width, grid.height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_red_cannot_tint_a_blue_impulse() {
        let mut bytes = [0, 0, 255, 0].repeat(7);
        bytes[12..16].copy_from_slice(&[255, 0, 0, 255]);
        let mut scratch = Scratch::default();
        let (row, _, _) = scratch.run(&bytes, 7, 1, 1., false).unwrap();
        let (column, _, _) = scratch.run(&bytes, 1, 7, 1., false).unwrap();
        assert_eq!(row, column);
        for (p, a) in row.chunks_exact(4).zip([0, 28, 57, 85, 57, 28, 0]) {
            assert_eq!(p, if a == 0 { [0; 4] } else { [255, 0, 0, a] });
        }
        assert_eq!(scratch.run(&bytes, 1, 7, 0., false).unwrap().0, bytes);
    }

    #[test]
    fn borders_preserve_constant_color_alpha_and_small_partial_blocks() {
        let mut scratch = Scratch::default();
        let color = [32, 184, 64, 37];
        for (w, h) in [(1, 1), (3, 21), (27, 25), (137, 92)] {
            let bytes = color.repeat(w * h);
            for sigma in [0.5, 1., 3., 6., 23., 100.] {
                let (data, n, m) = scratch.run(&bytes, w, h, sigma, true).unwrap();
                assert_eq!(data, color.repeat(n * m), "size {w}x{h} sigma {sigma}");
            }
        }
    }

    #[test]
    fn working_memory_is_bounded_and_dimensions_checked_before_allocation() {
        for (w, h) in [
            (3840, 2160),
            (1920, 1080),
            (20000, 1),
            (913, 491),
            (1, 8388608),
        ] {
            for sigma in [0.5, 5., 12., 75., 100.] {
                for video in [true, false] {
                    let grid = Grid::new(w, h, sigma, video);
                    assert!(
                        grid.width * grid.height <= if video { VIDEO_PIXELS } else { PHOTO_PIXELS }
                    );
                    assert!(grid.width.max(grid.height) <= MAX_AXIS);
                    assert!(grid.radii.iter().all(|r| *r <= 100));
                }
            }
        }
        let mut scratch = Scratch::default();
        assert!(scratch.run(&[], 0, 0, 1., true).is_none());
        assert!(scratch.run(&[0; 4], usize::MAX, 2, 1., true).is_none());
        assert!(scratch.run(&[0; 4], 1, 1, f32::NAN, true).is_none());
        assert!(scratch.pixels.is_empty());
    }

    #[test]
    #[ignore = "Run separately in optimized mode for representative timings"]
    fn blur_benchmark() {
        use std::{hint::black_box, time::Instant};
        for (w, h, sigma, video) in [
            (1280, 720, 4., true),
            (1920, 1080, 2., true),
            (1920, 1080, 12., true),
            (1920, 1080, 80., true),
            (3840, 2160, 12., false),
        ] {
            let mut scratch = Scratch::default();
            let pixels = (0..w * h)
                .flat_map(|i| [i as u8, (i / 17) as u8, (i / 71) as u8, 255])
                .collect::<Vec<u8>>();
            let (_, a, b) = scratch.run(&pixels, w, h, sigma, video).unwrap();
            let mut times = Vec::new();
            for _ in 0..if cfg!(debug_assertions) { 3 } else { 21 } {
                let start = Instant::now();
                black_box(scratch.run(black_box(&pixels), w, h, sigma, video).unwrap());
                times.push(start.elapsed());
            }
            times.sort();
            let scratch_bytes = (scratch.pixels.capacity()
                + scratch.horizontal.capacity()
                + scratch.sums.capacity())
                * size_of::<Pixel>();
            eprintln!(
                "Blur {} {w}x{h}, sigma {sigma}px, output {a}x{b}, median {} µs, scratch {scratch_bytes} bytes, {} samples",
                if video { "video" } else { "photo" },
                times[times.len() / 2].as_micros(),
                times.len()
            );
        }
    }
}
