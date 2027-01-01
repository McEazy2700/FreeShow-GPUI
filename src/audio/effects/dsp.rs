//! Block-independent DSP for offline playlist cue renders. The six band
//! frequencies and default dynamics controls follow FreeShow's mixer.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

pub const HZ: [u32; 6] = [60, 170, 500, 1500, 4500, 12000];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub gain: i8,
    pub bands: [i8; 6],
    pub compressor: bool,
    pub threshold: i8,
    pub knee: u8,
    pub ratio: u8,
    pub attack_ms: u16,
    pub release_ms: u16,
    pub limiter: bool,
    pub ceiling: i8,
    pub limiter_release_ms: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            gain: 0,
            bands: [0; 6],
            compressor: false,
            threshold: -24,
            knee: 30,
            ratio: 12,
            attack_ms: 3,
            release_ms: 250,
            limiter: false,
            ceiling: -3,
            limiter_release_ms: 50,
        }
    }
}
impl Settings {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (-24..=24).contains(&self.gain)
                && self.bands.iter().all(|b| (-24..=24).contains(b))
                && (-60..=0).contains(&self.threshold)
                && self.knee <= 40
                && (1..=20).contains(&self.ratio)
                && (1..=500).contains(&self.attack_ms)
                && (1..=2000).contains(&self.release_ms)
                && (-24..=0).contains(&self.ceiling)
                && (1..=2000).contains(&self.limiter_release_ms),
            "Unsupported audio effect settings"
        );
        Ok(())
    }
}

fn linear(db: f64) -> f64 {
    10f64.powf(db / 20.)
}
pub fn db(peak: f64) -> f64 {
    20. * peak.max(1e-6).log10()
}

struct Band {
    b: [f64; 3],
    a: [f64; 2],
    state: [[f64; 2]; 2],
}
impl Band {
    // RBJ Audio EQ Cookbook biquads. Shelf slope S=1, bell Q=1.
    fn new(n: usize, gain: i8, rate: u32) -> Self {
        let a = linear(gain as f64 / 2.);
        let (s, c) = (std::f64::consts::TAU * HZ[n] as f64 / rate as f64).sin_cos();
        let plus = a + 1.;
        let minus = a - 1.;
        let z = (2. * a).sqrt() * s;
        let [b0, b1, b2, a0, a1, a2] = match n {
            0 => [
                a * (plus - minus * c + z),
                2. * a * (minus - plus * c),
                a * (plus - minus * c - z),
                plus + minus * c + z,
                -2. * (minus + plus * c),
                plus + minus * c - z,
            ],
            5 => [
                a * (plus + minus * c + z),
                -2. * a * (minus + plus * c),
                a * (plus + minus * c - z),
                plus - minus * c + z,
                2. * (minus - plus * c),
                plus - minus * c - z,
            ],
            _ => [
                1. + s * a * 0.5,
                -2. * c,
                1. - s * a * 0.5,
                1. + s * 0.5 / a,
                -2. * c,
                1. - s * 0.5 / a,
            ],
        };
        Self {
            b: [b0 / a0, b1 / a0, b2 / a0],
            a: [a1 / a0, a2 / a0],
            state: [[0.; 2]; 2],
        }
    }
    #[inline]
    fn sample(&mut self, ch: usize, input: f64) -> f64 {
        let [b0, b1, b2] = self.b;
        let [a1, a2] = self.a;
        let state = &mut self.state[ch];
        let out = input * b0 + state[0];
        state[0] = input * b1 - out * a1 + state[1];
        state[1] = input * b2 - out * a2;
        out
    }
}

#[derive(Default, Debug)]
pub struct Stats {
    pub input: f64,
    pub output: f64,
    pub reduction: f64,
    pub clipped: u64,
}
pub struct Processor {
    settings: Settings,
    gain: f64,
    bands: Vec<Band>,
    attack: f64,
    release: f64,
    limiter_release: f64,
    ceiling: f64,
    max_pcm: f64,
    compressor_db: f64,
    limiter_gain: f64,
    pub stats: Stats,
}
impl Processor {
    pub fn new(settings: Settings, rate: u32) -> Result<Self> {
        settings.validate()?;
        ensure!(
            (8000..=192000).contains(&rate),
            "Audio must be 8 to 192 kHz"
        );
        let mut bands = Vec::new();
        for (n, &gain) in settings.bands.iter().enumerate() {
            if gain != 0 {
                ensure!(
                    HZ[n] * 2 < rate,
                    "Reset the {} Hz band for this sample rate",
                    HZ[n]
                );
                bands.push(Band::new(n, gain, rate));
            }
        }
        let smooth = |ms: u16| (-1000. / (rate as f64 * ms as f64)).exp();
        Ok(Self {
            settings,
            gain: linear(settings.gain as f64),
            bands,
            attack: smooth(settings.attack_ms),
            release: smooth(settings.release_ms),
            limiter_release: smooth(settings.limiter_release_ms),
            ceiling: linear(settings.ceiling as f64),
            max_pcm: (linear(settings.ceiling as f64) * 32768.).floor(),
            compressor_db: 0.,
            limiter_gain: 1.,
            stats: Stats::default(),
        })
    }
    // Positive reduction in dB. The quadratic region joins both slopes
    // continuously. The hard knee branch avoids division by zero.
    fn reduction(&self, peak: f64) -> f64 {
        let knee = self.settings.knee as f64;
        let above = db(peak) - self.settings.threshold as f64;
        let slope = 1. - 1. / self.settings.ratio as f64;
        if above <= -knee * 0.5 {
            0.
        } else if above >= knee * 0.5 {
            slope * above
        } else {
            slope * (above + knee * 0.5).powi(2) / (2. * knee)
        }
    }
    // Exactly one mono/stereo frame. Both channels share their peak
    // detector so a one-sided transient cannot shift the stereo image.
    pub fn frame(&mut self, samples: &[f32]) -> Result<[i16; 2]> {
        ensure!((1..=2).contains(&samples.len()), "Use mono or stereo audio");
        let mut signal = [0.; 2];
        let mut peak = 0f64;
        for (ch, &raw) in samples.iter().enumerate() {
            let mut v = raw as f64;
            ensure!(v.is_finite() && v.abs() <= 16., "Invalid audio samples");
            self.stats.input = self.stats.input.max(v.abs());
            v *= self.gain;
            for band in &mut self.bands {
                v = band.sample(ch, v);
            }
            ensure!(v.is_finite(), "Invalid filter result");
            signal[ch] = v;
            peak = peak.max(v.abs());
        }
        let mut level = 1.;
        if self.settings.compressor {
            let target = self.reduction(peak);
            let smooth = if target > self.compressor_db {
                self.attack
            } else {
                self.release
            };
            self.compressor_db = target + smooth * (self.compressor_db - target);
            level = linear(-self.compressor_db);
        }
        if self.settings.limiter {
            let limit = self.ceiling / (peak * level).max(self.ceiling);
            self.limiter_gain = (1. - self.limiter_release * (1. - self.limiter_gain)).min(limit);
            level *= self.limiter_gain;
        }
        let mut pcm = [0i16; 2];
        for ch in 0..samples.len() {
            let v = signal[ch] * level;
            let mut rounded = (v * 32768.).round().clamp(-32768., 32767.);
            if self.settings.limiter {
                // Prevent the nearest integer sample from exceeding the
                // selected ceiling by up to half of a PCM quantization step.
                rounded = rounded.clamp(-self.max_pcm, self.max_pcm);
            } else if v.abs() > 1. {
                self.stats.clipped += 1;
            }
            pcm[ch] = rounded as i16;
            self.stats.output = self.stats.output.max(rounded.abs() / 32768.);
        }
        self.stats.reduction = self.stats.reduction.max(1. - level);
        Ok(pcm)
    }
}
