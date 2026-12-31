//! SMPTE 12M linear timecode. Bits arrive LSB first. Only edge spacing,
//! the last 80 decoded bits and the previous timestamp are retained.
use super::protocol::{Label, Packet, Rate};
const SYNC: u128 = 0xbffc << 64;

fn encode(label: Label) -> u128 {
    let mut word = SYNC;
    for (shift, value) in [(0, label.f), (16, label.s), (32, label.m), (48, label.h)] {
        word |= u128::from(value % 10) << shift;
        word |= u128::from(value / 10) << (shift + 8);
    }
    if label.rate == Rate::Drop {
        word |= 1 << 10;
    }
    // Biphase mark phase correction keeps polarity consistent frame to frame.
    if word.count_ones() % 2 != 0 {
        word |= 1 << if label.rate == Rate::Pal { 59 } else { 27 };
    }
    word
}
fn decode(word: u128, rate: Rate) -> Option<Label> {
    if word >> 64 != SYNC >> 64 || ((word >> 10) & 1 == 1) != (rate == Rate::Drop) {
        return None;
    }
    let bcd = |shift: u32, mask: u8| {
        let unit = ((word >> shift) & 15) as u8;
        (unit < 10).then_some(((word >> (shift + 8)) as u8 & mask) * 10 + unit)
    };
    let label = Label {
        rate,
        h: bcd(48, 3)?,
        m: bcd(32, 7)?,
        s: bcd(16, 7)?,
        f: bcd(0, 3)?,
    };
    label.number()?;
    Some(label)
}

/// Integer phase accumulator supports sample rates that are not integral
/// multiples of a frame, e.g. 44.1 kHz at 29.97 drop frame.
pub(super) struct Generator {
    rate: Rate,
    frame: u64,
    step: u64,
    period: u64,
    phase: u64,
    half: u8,
    word: u128,
    level: f32,
}
impl Generator {
    pub fn new(rate: Rate, sample_rate: u32, frame: u64) -> Self {
        let (num, den) = rate.ratio();
        Self {
            rate,
            frame,
            step: num * 160,
            period: u64::from(sample_rate) * den,
            phase: 0,
            half: 0,
            word: encode(rate.label(frame)),
            level: 0.2,
        }
    }
    pub fn sample(&mut self) -> f32 {
        let value = self.level;
        self.phase += self.step;
        if self.phase >= self.period {
            self.phase -= self.period;
            self.half += 1;
            if self.half == 160 {
                self.half = 0;
                self.frame += 1;
                self.word = encode(self.rate.label(self.frame));
            }
            if self.half % 2 == 0 || (self.word >> (self.half / 2)) & 1 == 1 {
                self.level = -self.level;
            }
        }
        value
    }
}

pub(super) struct Reader {
    rate: Rate,
    half: f32,
    sign: i8,
    samples: u32,
    short: bool,
    seen: u8,
    bits: u128,
    previous: Option<Label>,
}
impl Reader {
    pub fn new(rate: Rate, sample_rate: u32) -> Self {
        let (num, den) = rate.ratio();
        Self {
            rate,
            half: (u64::from(sample_rate) * den) as f32 / (num * 160) as f32,
            sign: 0,
            samples: 0,
            short: false,
            seen: 0,
            bits: 0,
            previous: None,
        }
    }
    fn reset(&mut self) {
        self.short = false;
        self.seen = 0;
        self.bits = 0;
        self.previous = None;
    }
    pub fn feed(&mut self, sample: f32) -> Option<Packet> {
        let sign = if sample > 0.025 {
            1
        } else if sample < -0.025 {
            -1
        } else {
            self.sign
        };
        self.samples = self.samples.saturating_add(1);
        if sign == self.sign {
            return None;
        }
        let old = self.sign;
        self.sign = sign;
        let width = std::mem::take(&mut self.samples) as f32 / self.half;
        if old == 0 {
            return None;
        }
        if !(0.58..2.48).contains(&width) {
            self.reset();
            return None;
        }
        let bit = width < 1.5;
        if bit && !self.short {
            self.short = true;
            return None;
        }
        if !bit && self.short {
            self.reset();
        }
        self.short = false;
        self.bits = (self.bits >> 1) | ((bit as u128) << 79);
        self.seen = self.seen.saturating_add(1);
        if self.seen < 80 || self.bits >> 64 != SYNC >> 64 {
            return None;
        }
        let stamp = decode(self.bits, self.rate)?;
        let count = std::mem::take(&mut self.seen);
        let previous = self.previous.replace(stamp)?;
        // Reject noise and incompatible frame rates. Like a full MTC
        // quarter-frame cycle, a verified pair advances by two frames.
        if count == 80 && self.rate.label(previous.number()? + 1) == stamp {
            Some(Packet::Forward(previous))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standard_sync_bcd_flags_and_phase_correction() {
        let zero = Rate::Pal.label(0);
        assert_eq!(encode(zero), SYNC | (1 << 59));
        let stamp = Label {
            rate: Rate::Drop,
            h: 23,
            m: 59,
            s: 59,
            f: 29,
        };
        let bits = encode(stamp);
        assert_eq!(bits >> 64, 0xbffc);
        assert_eq!(bits & 0x03ff_07ff_07ff_07ff, 0x0203_0509_0509_0609);
        assert_eq!(bits.count_ones() % 2, 0);
        assert_eq!(decode(bits, Rate::Drop), Some(stamp));
        assert!(decode(bits, Rate::Ntsc).is_none());
        assert!(decode(bits | 15, Rate::Drop).is_none());
        assert!(decode(bits ^ (1 << 70), Rate::Drop).is_none());
    }
    #[test]
    fn synthetic_ltc_recovers_inverted_noisy_audio_at_native_sample_rates() {
        for rate in Rate::ALL {
            for sample_rate in [32000, 44100, 48000, 96000] {
                let mut tx = Generator::new(rate, sample_rate, 1794);
                let mut rx = Reader::new(rate, sample_rate);
                let mut expected = 1794;
                for i in 0..sample_rate {
                    let noise = (i % 17) as f32 * 0.001 - 0.008;
                    if let Some(Packet::Forward(label)) = rx.feed(-tx.sample() * 0.7 + noise) {
                        assert_eq!(label, rate.label(expected));
                        expected += 1;
                    }
                }
                assert_eq!(expected - 1794, rate.frame(999) - 1);
            }
        }
    }
    #[test]
    fn silence_and_unrelated_tones_never_lock() {
        let mut rx = Reader::new(Rate::Pal, 48000);
        for i in 0..96000 {
            let sample = if i < 48000 {
                0.
            } else {
                (i as f32 * 0.11).sin()
            };
            assert!(rx.feed(sample).is_none());
        }
    }
}
