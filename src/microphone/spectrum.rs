//! A single, short rolling analysis window for a microphone with explicit
//! visualization permission. No queuing, FFT, or allocation on the audio thread.
use std::{
    f32::consts::TAU,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering::*},
    },
    time::{Duration, Instant},
};

const N: usize = 256;
const BINS: usize = N / 2;
#[derive(Default)]
pub(super) struct Tap {
    epoch: AtomicU64,
    latest: Mutex<Option<Packet>>,
}
struct Packet {
    token: u64,
    revision: u64,
    at: Instant,
    next: usize,
    filled: usize,
    channels: usize,
    pcm: [[i16; 2]; N],
}
impl Tap {
    pub fn token(&self) -> u64 {
        self.epoch.load(Acquire)
    }
    pub fn enabled(&self) -> bool {
        self.token() & 1 == 1
    }
    pub fn set(&self, on: bool) {
        // The GPUI thread owns permission changes. Refresh the epoch even if
        // disable and re-enable occur inside one callback period.
        self.epoch
            .store((self.token().wrapping_add(2) & !1) | u64::from(on), Release);
        if let Ok(mut slot) = self.latest.try_lock() {
            *slot = None;
        }
    }
    pub fn feed(&self, token: u64, revision: u64, channels: usize, pcm: &[i16], at: Instant) {
        if token & 1 == 0 || !(1..=2).contains(&channels) || pcm.is_empty() {
            return;
        }
        let Ok(mut slot) = self.latest.try_lock() else {
            return;
        };
        if token != self.token() {
            return;
        }
        if slot.as_ref().is_some_and(|p| {
            p.revision != revision
                || p.token != token
                || p.channels != channels
                || at.saturating_duration_since(p.at) > Duration::from_millis(200)
        }) {
            *slot = None;
        }
        let packet = slot.get_or_insert_with(|| Packet {
            token,
            revision,
            at,
            next: 0,
            filled: 0,
            channels,
            pcm: [[0; 2]; N],
        });
        let frames = pcm.chunks_exact(channels);
        let skip = frames.len().saturating_sub(N);
        for f in frames.skip(skip) {
            packet.pcm[packet.next] = [f[0], f.get(1).copied().unwrap_or(0)];
            packet.next = (packet.next + 1) % N;
            packet.filled = (packet.filled + 1).min(N);
        }
        packet.at = at;
        if token != self.token() {
            *slot = None;
        }
    }

    pub fn read(&self, revision: u64, at: Instant) -> Option<[f32; BINS]> {
        let token = self.token();
        if token & 1 == 0 {
            return None;
        }
        // Copy exactly 1 KiB and release the lock before any frequency analysis.
        let (samples, channels) = {
            let slot = self.latest.try_lock().ok()?;
            let p = slot.as_ref()?;
            if p.token != token
                || p.revision != revision
                || p.filled != N
                || at.saturating_duration_since(p.at) > Duration::from_millis(250)
            {
                return None;
            }
            (std::array::from_fn(|i| p.pcm[(i + p.next) % N]), p.channels)
        };
        let bands = analyze(&samples, channels);
        (self.token() == token).then_some(bands)
    }
}

// A fixed 256-sample radix-2 FFT per channel. Averaging channel powers keeps
// a stereo antiphase signal visible. Angles and the Hann taper are precomputed.
struct Plan {
    weights: [f32; N],
    roots: [(f32, f32); BINS],
}
fn analyze(samples: &[[i16; 2]; N], channels: usize) -> [f32; BINS] {
    static PLAN: OnceLock<Plan> = OnceLock::new();
    let plan = PLAN.get_or_init(|| Plan {
        weights: std::array::from_fn(|i| 0.5 - 0.5 * (TAU * i as f32 / N as f32).cos()),
        roots: std::array::from_fn(|i| (-TAU * i as f32 / N as f32).sin_cos()),
    });
    let mut powers = [0.; BINS];
    let mut bins = [(0., 0.); N];
    for channel in 0..channels {
        for (i, sample) in samples.iter().enumerate() {
            let reverse = (i as u8).reverse_bits() as usize;
            bins[reverse] = (sample[channel] as f32 / 32768. * plan.weights[i], 0.);
        }
        let mut stride = 2;
        while stride <= N {
            let half = stride / 2;
            for group in bins.chunks_exact_mut(stride) {
                for j in 0..half {
                    let (s, c) = plan.roots[j * N / stride];
                    let (a, b) = group[j + half];
                    let (x, y) = (a * c - b * s, a * s + b * c);
                    let (u, v) = group[j];
                    group[j] = (u + x, v + y);
                    group[j + half] = (u - x, v - y);
                }
            }
            stride *= 2;
        }
        for (v, &(re, im)) in powers.iter_mut().zip(&bins) {
            *v += re * re + im * im;
        }
    }
    let normalization = (4. / N as f32).powi(2) / channels as f32;
    powers.map(|p| {
        if p == 0. {
            0.
        } else {
            ((10. * (p * normalization).log10() + 78.) / 72.).clamp(0., 1.)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wave(bin: usize) -> [i16; N] {
        std::array::from_fn(|i| {
            ((TAU * bin as f32 * i as f32 / N as f32).sin() * 12000.).round() as i16
        })
    }
    fn peak(s: &[f32; BINS]) -> usize {
        s.iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0
    }
    #[test]
    fn real_bins_preserve_stereo_antiphase_and_exact_silence() {
        assert_eq!(analyze(&[[0; 2]; N], 2), [0.; BINS]);
        for k in [3, 19, 91, 125] {
            let x = wave(k);
            let left = analyze(&x.map(|v| [v, 0]), 1);
            let stereo = analyze(&x.map(|v| [v, -v]), 2);
            assert_eq!(peak(&stereo), k);
            assert_eq!(left, stereo);
            assert!(left[k] > 0.85 && left[k] > left[k + 1]);
            assert!(left.iter().all(|v| (0.0..=1.).contains(v)));
        }
    }
    #[test]
    fn capture_permission_epoch_and_freshness_protect_private_audio() {
        let tap = Tap::default();
        let now = Instant::now();
        let data = wave(9);
        tap.feed(0, 0, 1, &data, now);
        assert!(tap.latest.lock().unwrap().is_none());
        tap.set(true);
        let first = tap.token();
        tap.feed(first, 0, 1, &data[..100], now);
        assert!(tap.read(0, now).is_none());
        tap.feed(first, 0, 1, &data[100..], now);
        assert_eq!(peak(&tap.read(0, now).unwrap()), 9);
        assert!(tap.read(1, now).is_none());
        assert!(tap.read(0, now + Duration::from_millis(260)).is_none());
        tap.set(false);
        tap.set(true);
        tap.feed(first, 0, 1, &data, now);
        assert!(tap.read(0, now).is_none());
        tap.feed(tap.token(), 7, 1, &[wave(10), wave(71)].concat(), now);
        assert_eq!(peak(&tap.read(7, now).unwrap()), 71);
        tap.set(false);
        assert!(tap.read(7, now).is_none());
    }
    #[test]
    fn a_busy_reader_cannot_block_the_audio_callback() {
        let tap = Tap::default();
        tap.set(true);
        let guard = tap.latest.lock().unwrap();
        tap.feed(tap.token(), 0, 1, &wave(2), Instant::now());
        assert!(guard.is_none());
    }
}
