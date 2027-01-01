//! Bounded PCM bridge. Only an explicitly reviewed, already active microphone
//! can be connected. No device handles or preferences are stored here.
use anyhow::{Result, ensure};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::time::{Duration, Instant};

const CAPACITY: usize = 256;

struct Packet {
    start: Instant,
    samples: [i16; 512],
    len: usize,
}
pub struct Tap {
    tx: SyncSender<Packet>,
    rate: u32,
}
pub struct Audio {
    rx: Receiver<Packet>,
    rate: u32,
    // Audio position is measured in stereo sample frames from video PTS 0.
    cursor: u64,
    pending: Option<(u64, Packet)>,
    previous_end: Option<u64>,
}

pub fn channel(rate: u32) -> Result<(Tap, Audio)> {
    ensure!(
        matches!(rate, 44_100 | 48_000),
        "Set microphone to 44.1 or 48 kHz"
    );
    let (tx, rx) = mpsc::sync_channel(CAPACITY);
    Ok((
        Tap { tx, rate },
        Audio {
            rx,
            rate,
            cursor: 0,
            pending: None,
            previous_end: None,
        },
    ))
}

impl Tap {
    /// Called after gain and mute. Returns false when the recorder has closed.
    /// Only bounded, fixed-size packets ever cross the callback boundary.
    pub fn feed(&self, start: Instant, width: usize, pcm: &[i16]) -> bool {
        if !(1..=2).contains(&width) || pcm.len() > 512 || !pcm.len().is_multiple_of(width) {
            return false;
        }
        for (i, part) in pcm.chunks(256 * width).enumerate() {
            let mut packet = Packet {
                start: start
                    + Duration::from_nanos(i as u64 * 256_000_000_000 / u64::from(self.rate)),
                samples: [0; 512],
                len: part.len() / width,
            };
            if width == 2 {
                packet.samples[..part.len()].copy_from_slice(part);
            } else {
                for (out, sample) in packet.samples.chunks_exact_mut(2).zip(part) {
                    out.fill(*sample);
                }
            }
            if matches!(self.tx.try_send(packet), Err(TrySendError::Disconnected(_))) {
                return false;
            }
        }
        true
    }
}

impl Audio {
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Call once immediately before establishing the first video timestamp.
    /// Slow capture or encoder setup can otherwise leave a full queue of
    /// pre-video samples blocking the first live microphone callbacks.
    /// Take at most one queue so a concurrent producer cannot stall startup.
    /// write_until still filters any late-arriving pre-origin samples.
    #[cfg(any(windows, test))]
    pub(super) fn discard_preroll(&mut self) {
        debug_assert!(self.cursor == 0 && self.pending.is_none());
        self.rx.try_iter().take(CAPACITY).for_each(drop);
    }

    /// Serialize PCM on the video clock. Ignore samples from before the
    /// first picture. Fill lost packets and paused intervals with silence.
    pub fn write_until(
        &mut self,
        origin: Instant,
        end: i64,
        mut write: impl FnMut(&[i16], i64, i64) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            (0..=43201 * 10_000_000_i64).contains(&end),
            "Invalid audio timestamp"
        );
        let rate = u64::from(self.rate);
        let goal = (end as u64 * rate + 5_000_000) / 10_000_000;
        let time = |n: u64| (n * 10_000_000 / rate) as i64;
        while self.cursor < goal {
            let mut stereo = [0i16; 2048];
            let from = self.cursor;
            let to = goal.min(from + 1024);
            while self.cursor < to {
                if self.pending.is_none() {
                    let Ok(packet) = self.rx.try_recv() else {
                        break;
                    };
                    let Some(since) = packet.start.checked_duration_since(origin) else {
                        continue;
                    };
                    let at =
                        ((since.as_nanos() * rate as u128 + 500_000_000) / 1_000_000_000) as u64;
                    // Absorb normal callback jitter without inserting clicks.
                    // Re-anchor after a pause, dropped block or clock drift.
                    let pos = self
                        .previous_end
                        .filter(|p| p.abs_diff(at) < rate / 250)
                        .unwrap_or(at);
                    self.previous_end = Some(pos + packet.len as u64);
                    self.pending = Some((pos, packet));
                }
                let Some((start, packet)) = &self.pending else {
                    break;
                };
                if *start >= to {
                    break;
                }
                let begin = self.cursor.max(*start);
                let finish = *start + packet.len as u64;
                if begin < finish {
                    let length = 2 * (finish.min(to) - begin) as usize;
                    let offset = 2 * (begin - *start) as usize;
                    let dest = 2 * (begin - from) as usize;
                    stereo[dest..dest + length]
                        .copy_from_slice(&packet.samples[offset..offset + length]);
                    self.cursor = to.min(finish);
                }
                if finish <= self.cursor {
                    self.pending = None;
                }
            }
            write(
                &stereo[..2 * (to - from) as usize],
                time(from),
                time(to) - time(from),
            )?;
            self.cursor = to;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn start_stop_mute_pause_and_packet_splits_keep_stereo_in_sync() {
        let (tap, mut track) = channel(48_000).unwrap();
        let zero = Instant::now();
        assert!(tap.feed(zero - Duration::from_millis(10), 1, &[500; 480]));
        assert!(tap.feed(zero, 1, &[7; 480]));
        assert!(tap.feed(zero + Duration::from_millis(10), 2, &[0; 480]));
        assert!(tap.feed(zero + Duration::from_millis(30), 2, &[23, -23].repeat(240)));
        let mut out = Vec::new();
        for until in [50_000, 120_000, 400_000] {
            track
                .write_until(zero, until, |pcm, t, _| {
                    assert_eq!(t, (out.len() / 2 * 10_000_000 / 48_000) as i64);
                    out.extend_from_slice(pcm);
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(out.len(), 3840);
        assert!(out[..960].iter().all(|&x| x == 7));
        assert!(out[960..2880].iter().all(|&x| x == 0));
        assert_eq!(out[2880..3360], [23, -23].repeat(240));
        assert!(out[3360..].iter().all(|&x| x == 0));
        drop(track);
        assert!(!tap.feed(zero, 1, &[9; 10]));
    }
    #[test]
    fn slow_encoder_start_cannot_silence_the_first_hundred_milliseconds() -> Result<()> {
        for rate in [44_100, 48_000] {
            let (tap, mut track) = channel(rate)?;
            let start = Instant::now();
            // Fill the entire queue before the first picture. Simulate a
            // cold encoder and a microphone that has already been running.
            for i in 0..=CAPACITY {
                let at = start + Duration::from_millis(i as u64 * 10);
                assert!(tap.feed(at, 2, &[99; 512]));
            }
            track.discard_preroll();
            let origin = start + Duration::from_secs(3);
            // The callback may straddle startup. No stale audio may leak.
            assert!(tap.feed(origin - Duration::from_millis(8), 2, &[88; 512]));
            let block = vec![7; (rate / 100) as usize];
            for n in 0..10 {
                assert!(tap.feed(origin + Duration::from_millis(n * 10), 1, &block));
            }
            let mut samples = Vec::new();
            track.write_until(origin, 1_000_000, |pcm, _, _| {
                samples.extend_from_slice(pcm);
                Ok(())
            })?;
            assert_eq!(samples, vec![7; (rate / 10 * 2) as usize]);
        }
        Ok(())
    }

    #[test]
    fn bounded_queue_and_non_integral_frame_times() {
        assert!(channel(96000).is_err());
        let (tap, mut track) = channel(44_100).unwrap();
        let start = Instant::now();
        for i in 0..800 {
            assert!(tap.feed(start + Duration::from_millis(i * 5), 1, &[1; 220]));
        }
        let mut end = 0;
        let mut total = 0;
        for i in 1..=90 {
            track
                .write_until(start, i * 10_000_000 / 30, |pcm, t, d| {
                    assert_eq!(t, end);
                    assert!(d > 0);
                    end += d;
                    total += pcm.len() / 2;
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(total, 132300);
        assert_eq!(end, 30_000_000);
    }
}
