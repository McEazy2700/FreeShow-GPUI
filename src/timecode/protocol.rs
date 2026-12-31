//! MIDI Time Code uses the two high bits in its hours field for the rate.
//! These calculations use frame numbers throughout to avoid cumulative drift
//! and to reject nonexistent 29.97 drop-frame labels.
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Rate {
    Film,
    Pal,
    Drop,
    Ntsc,
}
impl Rate {
    pub const ALL: [Self; 4] = [Self::Film, Self::Pal, Self::Drop, Self::Ntsc];
    pub fn name(self) -> &'static str {
        ["24", "25", "29.97 DF", "30"][self as usize]
    }
    fn nominal(self) -> u64 {
        [24, 25, 30, 30][self as usize]
    }
    pub fn ratio(self) -> (u64, u64) {
        if self == Self::Drop {
            (30000, 1001)
        } else {
            (self.nominal(), 1)
        }
    }
    fn day(self) -> u64 {
        self.nominal() * 86400 - if self == Self::Drop { 2592 } else { 0 }
    }
    pub fn quarter(self, i: u64) -> Duration {
        let (num, den) = self.ratio();
        Duration::from_nanos((i as u128 * den as u128 * 1_000_000_000 / (4 * num) as u128) as u64)
    }
    pub fn frame(self, ms: u64) -> u64 {
        let (num, den) = self.ratio();
        ms * num / (den * 1000)
    }
    pub fn millis(self, frame: u64) -> u64 {
        let (num, den) = self.ratio();
        (frame % self.day() * den * 1000 + num / 2) / num
    }
    pub fn label(self, frame: u64) -> Label {
        let mut n = frame % self.day();
        if self == Self::Drop {
            // Every tenth minute has 1800 frames, all other minutes have
            // 1798 and begin on ;02. One 10-minute block has 17,982 frames.
            n += 18 * (n / 17982) + 2 * ((n % 17982).saturating_sub(2) / 1798);
        }
        let fps = self.nominal();
        let s = n / fps;
        Label {
            rate: self,
            h: (s / 3600) as u8,
            m: (s / 60 % 60) as u8,
            s: (s % 60) as u8,
            f: (n % fps) as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Label {
    pub rate: Rate,
    pub h: u8,
    pub m: u8,
    pub s: u8,
    pub f: u8,
}
impl Label {
    pub fn number(self) -> Option<u64> {
        let Self { rate, h, m, s, f } = self;
        if h >= 24 || m >= 60 || s >= 60 || u64::from(f) >= rate.nominal() {
            return None;
        }
        let minutes = u64::from(h) * 60 + u64::from(m);
        let mut n = (minutes * 60 + u64::from(s)) * rate.nominal() + u64::from(f);
        if rate == Rate::Drop {
            if m % 10 != 0 && s == 0 && f < 2 {
                return None;
            }
            n -= 2 * (minutes - minutes / 10);
        }
        Some(n)
    }
    pub fn full(self) -> [u8; 10] {
        [
            0xf0,
            0x7f,
            0x7f,
            1,
            1,
            self.h | ((self.rate as u8) << 5),
            self.m,
            self.s,
            self.f,
            0xf7,
        ]
    }
    pub fn piece(self, i: u8) -> [u8; 2] {
        let byte = [self.f, self.s, self.m, self.h | ((self.rate as u8) << 5)][(i / 2) as usize];
        [0xf1, (i << 4) | ((byte >> (4 * (i & 1))) & 15)]
    }
    fn unpack(h: u8, m: u8, s: u8, f: u8) -> Option<Self> {
        let rate = *Rate::ALL.get((h >> 5) as usize)?;
        let label = Self {
            rate,
            h: h & 31,
            m,
            s,
            f,
        };
        label.number()?;
        Some(label)
    }
}
impl std::fmt::Display for Label {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "{:02}:{:02}:{:02}{}{:02}",
            self.h,
            self.m,
            self.s,
            if self.rate == Rate::Drop { ';' } else { ':' },
            self.f
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Packet {
    Locate(Label),
    Forward(Label),
    Reverse(Label),
    Pointer(u16),
    Start,
    Continue,
    Stop,
    Tick,
}

#[derive(Default)]
pub(super) struct Decoder {
    pieces: [u8; 8],
    direction: i8,
    next: i8,
}
impl Decoder {
    /// Require a complete, ordered set. A lost quarter frame near a minute
    /// boundary must never combine old minutes and new seconds.
    pub fn decode(&mut self, b: &[u8]) -> Option<Packet> {
        use Packet::*;
        match *b {
            [0xf1, data] if data < 128 => {
                let i = (data >> 4) as i8;
                if self.direction == 0 || self.next != i {
                    self.direction = match i {
                        0 => 1,
                        7 => -1,
                        _ => 0,
                    };
                }
                if self.direction == 0 {
                    return None;
                }
                self.pieces[i as usize] = data & 15;
                self.next = i + self.direction;
                if (0..8).contains(&self.next) {
                    return None;
                }
                let forward = self.direction > 0;
                self.direction = 0;
                let byte = |k: usize| self.pieces[k] | (self.pieces[k + 1] << 4);
                let label = Label::unpack(byte(6), byte(4), byte(2), byte(0))?;
                Some(if forward {
                    Forward(label)
                } else {
                    Reverse(label)
                })
            }
            [0xf0, 0x7f, device, 1, 1, h, m, s, f, 0xf7] if device < 128 => {
                self.direction = 0;
                Label::unpack(h, m, s, f).map(Locate)
            }
            [0xf2, a, b] if a < 128 && b < 128 => Some(Pointer((u16::from(b) << 7) | u16::from(a))),
            [0xfa] => Some(Start),
            [0xfb] => Some(Continue),
            [0xfc] => {
                self.direction = 0;
                Some(Stop)
            }
            [0xf8] => Some(Tick),
            _ => None,
        }
    }
}
