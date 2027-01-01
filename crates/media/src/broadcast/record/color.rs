use std::mem::MaybeUninit;

// Limited-range BT.709, fixed point with 14 fractional bits. NV12 is always
// top-down. Average chroma across all four opaque pixels before rounding to
// preserve colored text edges instead of sampling only the top-left pixel.
fn scalar(bgra: &[u8], width: usize, dst: &mut [MaybeUninit<u8>]) {
    let pixels = bgra.len() / 4;
    let (luma, chroma) = dst.split_at_mut(pixels);
    let stride = width * 4;
    for ((rows, y), uv) in bgra
        .chunks_exact(2 * stride)
        .zip(luma.chunks_exact_mut(2 * width))
        .zip(chroma.chunks_exact_mut(width))
    {
        let (top, bottom) = rows.split_at(stride);
        let (upper, lower) = y.split_at_mut(width);
        for (i, (a, b)) in top.chunks_exact(8).zip(bottom.chunks_exact(8)).enumerate() {
            let mut r = 0;
            let mut g = 0;
            let mut blue = 0;
            for (pair, out) in [(a, &mut *upper), (b, &mut *lower)] {
                for j in 0..2 {
                    let p = &pair[j * 4..];
                    let (bb, gg, rr) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
                    let value = (2991 * rr + 10064 * gg + 1016 * bb + 8192) >> 14;
                    out[2 * i + j].write((16 + value) as u8);
                    r += rr;
                    g += gg;
                    blue += bb;
                }
            }
            let cb = (-1649 * r - 5547 * g + 7196 * blue + 32768) >> 16;
            let cr = (7196 * r - 6536 * g - 660 * blue + 32768) >> 16;
            uv[2 * i].write((128 + cb) as u8);
            uv[2 * i + 1].write((128 + cr) as u8);
        }
    }
}
pub(super) fn nv12(bgra: &[u8], width: usize, dst: &mut [MaybeUninit<u8>]) {
    assert!(width > 0 && width.is_multiple_of(2));
    assert!(bgra.len().is_multiple_of(width * 8) && dst.len() == bgra.len() / 8 * 3);
    #[cfg(target_arch = "x86_64")]
    if width.is_multiple_of(4) && is_x86_feature_detected!("ssse3") {
        // CPU support was checked and both rows comprise whole four-pixel groups.
        return unsafe { vector(bgra, width, dst) };
    }
    scalar(bgra, width, dst);
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn vector(bgra: &[u8], width: usize, dst: &mut [MaybeUninit<u8>]) {
    use std::arch::x86_64::*;
    let (luma, chroma) = dst.split_at_mut(bgra.len() / 4);
    let z = _mm_setzero_si128();
    let yf = _mm_setr_epi16(1016, 10064, 2991, 0, 1016, 10064, 2991, 0);
    let uf = _mm_setr_epi16(7196, -5547, -1649, 0, 7196, -5547, -1649, 0);
    let vf = _mm_setr_epi16(-660, -6536, 7196, 0, -660, -6536, 7196, 0);
    for ((rows, y), uv) in bgra
        .chunks_exact(8 * width)
        .zip(luma.chunks_exact_mut(2 * width))
        .zip(chroma.chunks_exact_mut(width))
    {
        let (top, bottom) = rows.split_at(width * 4);
        let (upper, lower) = y.split_at_mut(width);
        let input = top
            .as_chunks::<16>()
            .0
            .iter()
            .zip(bottom.as_chunks::<16>().0);
        let yout = upper
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(lower.as_chunks_mut::<4>().0);
        for (((a, b), (u, l)), uv) in input.zip(yout).zip(uv.as_chunks_mut::<4>().0) {
            let read = |row: &[u8; 16]| {
                // Every 16-byte input bit pattern is a valid SIMD vector.
                let v = unsafe { std::mem::transmute::<[u8; 16], __m128i>(*row) };
                (_mm_unpacklo_epi8(v, z), _mm_unpackhi_epi8(v, z))
            };
            let bytes = |v| {
                let short = _mm_packs_epi32(v, z);
                let packed = _mm_packus_epi16(short, z);
                _mm_cvtsi128_si32(packed)
                    .to_le_bytes()
                    .map(MaybeUninit::new)
            };
            let luminance = |(x, y)| {
                let lum = _mm_hadd_epi32(_mm_madd_epi16(x, yf), _mm_madd_epi16(y, yf));
                bytes(_mm_srli_epi32::<14>(_mm_add_epi32(
                    lum,
                    _mm_set1_epi32(8192 + (16 << 14)),
                )))
            };
            let a = read(a);
            let b = read(b);
            *u = luminance(a);
            *l = luminance(b);
            // Sum four B,G,R,A values in 16-bit lanes before the dot products.
            let x = _mm_add_epi16(a.0, b.0);
            let y = _mm_add_epi16(a.1, b.1);
            let sum = _mm_add_epi16(_mm_unpacklo_epi64(x, y), _mm_unpackhi_epi64(x, y));
            let planar = _mm_hadd_epi32(_mm_madd_epi16(sum, uf), _mm_madd_epi16(sum, vf));
            let mixed = _mm_shuffle_epi32::<0xd8>(planar);
            *uv = bytes(_mm_srli_epi32::<16>(_mm_add_epi32(
                mixed,
                _mm_set1_epi32(32768 + (128 << 16)),
            )));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_down_bgra_becomes_limited_range_nv12() {
        let red = [0, 0, 255, 255];
        let green = [0, 255, 0, 255];
        let blue = [255, 0, 0, 255];
        let white = [255; 4];
        let black = [0, 0, 0, 255];
        let input = [
            red, red, blue, blue, red, red, blue, blue, red, green, white, black, blue, white,
            black, white,
        ]
        .concat();
        let mut output = [MaybeUninit::new(0xcc); 24];
        nv12(&input, 4, &mut output);
        // Even an unwritten slot is initialized to the sentinel above.
        let frame = output.map(|v| unsafe { v.assume_init() });
        assert_eq!(&frame[..8], &[63, 63, 32, 32, 63, 63, 32, 32]);
        assert_eq!(&frame[8..16], &[63, 173, 235, 16, 32, 235, 16, 235]);
        assert_eq!(&frame[16..], &[102, 240, 240, 118, 128, 128, 128, 128]);
    }

    fn data(n: usize) -> Vec<u8> {
        let mut seed = 4567u32;
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect()
    }
    #[test]
    fn conversion_matches_scalar_across_widths() {
        for width in [
            2, 4, 6, 8, 12, 14, 16, 64, 100, 258, 800, 1280, 1920, 3840, 4096,
        ] {
            let pixels = width * 22;
            let input = data(pixels * 4);
            let mut expected = vec![MaybeUninit::new(0u8); pixels * 3 / 2];
            let mut actual = vec![MaybeUninit::new(0xffu8); pixels * 3 / 2];
            scalar(&input, width, &mut expected);
            nv12(&input, width, &mut actual);
            for (a, b) in actual.into_iter().zip(expected) {
                // Both buffers start initialized with distinct sentinels.
                unsafe { assert_eq!(a.assume_init(), b.assume_init(), "width {width}") };
            }
        }
    }
    #[test]
    #[ignore = "paired color conversion timings"]
    fn nv12_benchmark() {
        use std::{hint::black_box, time::Instant};
        for (w, h) in [(320, 200), (1920, 1080), (3840, 2160)] {
            let input = data(4 * w * h);
            let mut out = vec![MaybeUninit::new(0u8); w * h * 3 / 2];
            let mut timings = [vec![], vec![]];
            for n in 0..26 {
                for i in [n % 2, 1 - n % 2] {
                    let f = [scalar, nv12][i];
                    let start = Instant::now();
                    f(black_box(&input), black_box(w), black_box(&mut out));
                    black_box(&out);
                    if n > 0 {
                        timings[i].push(start.elapsed().as_micros());
                    }
                }
            }
            let [before, after] = timings.map(|mut samples| {
                samples.sort_unstable();
                samples[12]
            });
            println!("NV12 {w}x{h} scalar {before} us, dispatched {after} us");
        }
    }
}
