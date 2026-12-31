//! Short synthesized percussive clicks, generated at the device sample rate.
//! No files, sample packs, allocations, locks or UI callbacks in the audio loop.
use super::Settings;
use anyhow::{Context, Result, ensure};
use cpal::{
    FromSample, SampleFormat, SizedSample, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    f32::consts::TAU,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

// Publish the complete click configuration in one atomic change. A revision
// marks a new downbeat. Ordinary gain changes preserve the current phase.
fn pack(s: Settings, revision: u32) -> u64 {
    (s.tempo as u64)
        | ((s.beats as u64) << 9)
        | ((s.accent as u64) << 14)
        | ((s.secondary as u64) << 23)
        | ((s.wood as u64) << 32)
        | (((revision as u64) & 0x7fff_ffff) << 33)
}
fn unpack(word: u64) -> (Settings, u32) {
    (
        Settings {
            tempo: (word & 511) as u16,
            beats: ((word >> 9) & 31) as u8,
            accent: ((word >> 14) & 511) as u16,
            secondary: ((word >> 23) & 511) as u16,
            wood: word & (1 << 32) != 0,
        },
        (word >> 33) as u32,
    )
}
pub(super) struct Anchor {
    start: Instant,
    offset: AtomicU64,
    config: AtomicU64,
    failed: AtomicBool,
}
impl Anchor {
    pub(super) fn start(&self) -> Option<Instant> {
        let n = self.offset.load(Ordering::Acquire);
        if n == 0 {
            return None;
        }
        self.start.checked_add(Duration::from_nanos(n - 1))
    }
}
pub(super) struct Stream {
    _stream: cpal::Stream,
    pub(super) anchor: Arc<Anchor>,
    revision: u32,
}
impl Stream {
    pub(super) fn open(settings: Settings) -> Result<Self> {
        settings.validate()?;
        let device = cpal::default_host()
            .default_output_device()
            .context("No default audio output")?;
        let config = device.default_output_config()?;
        let cfg = config.config();
        ensure!(
            (8000..=384000).contains(&cfg.sample_rate.0) && (1..=64).contains(&cfg.channels),
            "Unsupported metronome audio format"
        );
        let anchor = Arc::new(Anchor {
            config: AtomicU64::new(pack(settings, 0)),
            start: Instant::now(),
            offset: AtomicU64::new(0),
            failed: AtomicBool::new(false),
        });
        let stream = match config.sample_format() {
            SampleFormat::F32 => output::<f32>(&device, &cfg, anchor.clone()),
            SampleFormat::F64 => output::<f64>(&device, &cfg, anchor.clone()),
            SampleFormat::I16 => output::<i16>(&device, &cfg, anchor.clone()),
            SampleFormat::I32 => output::<i32>(&device, &cfg, anchor.clone()),
            SampleFormat::U16 => output::<u16>(&device, &cfg, anchor.clone()),
            _ => anyhow::bail!("Unsupported metronome output sample format"),
        }?;
        stream.play()?;
        Ok(Self {
            _stream: stream,
            anchor,
            revision: 0,
        })
    }
    pub(super) fn update(&mut self, s: Settings, restart: bool) {
        if restart {
            self.revision = self.revision.wrapping_add(1);
            self.anchor.offset.store(0, Ordering::Release);
        }
        self.anchor
            .config
            .store(pack(s, self.revision), Ordering::Release);
    }
    pub(super) fn failed(&self) -> bool {
        self.anchor.failed.load(Ordering::Acquire)
    }
}
#[derive(Default)]
struct Pulse {
    phase: u64,
    beat: u8,
    age: u32,
    frames: u64,
}
impl Pulse {
    fn sample(&mut self, s: Settings, rate: u32) -> f32 {
        let high = self.beat == 0;
        let level = if high { s.accent } else { s.secondary };
        let span = if s.wood { rate / 80 } else { rate / 40 };
        let v = if self.age < span && level > 0 {
            let t = self.age as f32 / rate as f32;
            let frequency = match (s.wood, high) {
                (true, true) => 1140.,
                (true, false) => 760.,
                (false, true) => 1860.,
                (false, false) => 1240.,
            };
            let a = TAU * frequency * t;
            let component = if s.wood {
                a.sin()
            } else {
                a.sin() * 0.8 + (2.13 * a).sin() * 0.2
            };
            let e = 1. - self.age as f32 / span as f32;
            component * e * e * e * (level as f32 * 0.00085)
        } else {
            0.
        };
        self.frames += 1;
        self.age += 1;
        // Keep the remainder when advancing so fractional periods never
        // accumulate a one-sample rounding error at each beat.
        self.phase += u64::from(s.tempo);
        let unit = u64::from(rate) * 60;
        if self.phase >= unit {
            self.phase -= unit;
            self.beat = (self.beat + 1) % s.beats;
            self.age = 0;
        }
        v
    }
}
fn output<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    cfg: &StreamConfig,
    anchor: Arc<Anchor>,
) -> Result<cpal::Stream> {
    let failed = anchor.clone();
    let channels = cfg.channels as usize;
    let rate = cfg.sample_rate.0;
    let mut pulse = Pulse::default();
    let mut rev = None;
    Ok(device.build_output_stream(
        cfg,
        move |out: &mut [T], info| {
            let (s, id) = unpack(anchor.config.load(Ordering::Acquire));
            let changed = rev != Some(id);
            if changed {
                pulse = Pulse::default();
                rev = Some(id);
            }
            let stamp = info.timestamp();
            let latency = stamp
                .playback
                .duration_since(&stamp.callback)
                .unwrap_or_default()
                .min(Duration::from_secs(1));
            let elapsed = Duration::from_secs_f64(pulse.frames as f64 / rate as f64);
            let epoch = (anchor.start.elapsed() + latency)
                .saturating_sub(elapsed)
                .as_nanos() as u64
                + 1;
            // Use the output device as the master clock. Ignore small amounts
            // of scheduler jitter but follow drift and recover after underruns.
            if changed || anchor.offset.load(Ordering::Relaxed).abs_diff(epoch) > 12_000_000 {
                anchor.offset.store(epoch, Ordering::Release);
            }
            for frame in out.chunks_exact_mut(channels) {
                let v = pulse.sample(s, rate);
                frame.fill(T::from_sample(v));
            }
        },
        move |_| failed.failed.store(true, Ordering::Release),
        None,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_setting_fits_one_atomic_update() {
        for s in [
            Settings::default(),
            Settings {
                tempo: 320,
                beats: 16,
                wood: true,
                accent: 500,
                secondary: 500,
            },
        ] {
            assert_eq!(unpack(pack(s, 91527)), (s, 91527));
        }
    }
    #[test]
    fn rational_grid_preserves_fractional_periods_and_mutes_secondary_clicks() {
        let s = Settings {
            tempo: 177,
            beats: 3,
            secondary: 0,
            accent: 500,
            ..Settings::default()
        };
        let mut p = Pulse::default();
        let mut last = 0;
        let mut audible = false;
        let rate = 44_100;
        for i in 0..rate * 60 {
            let beat = (u64::from(i) * 177) / (u64::from(rate) * 60);
            assert_eq!(u64::from(p.beat), beat % 3);
            let value = p.sample(s, rate);
            assert!(value.is_finite() && value.abs() <= 0.426);
            if beat % 3 != 0 {
                assert_eq!(value, 0.);
            }
            if value != 0. {
                audible = true;
            }
            last = beat;
        }
        assert!(audible);
        assert_eq!(last, 176);
        assert_eq!((p.phase, p.beat, p.age), (0, 0, 0));
    }
}
