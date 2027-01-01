//! Raw stereo Opus. An Icecast page or a WHIP packet covers exactly 20 ms.
//! This module has no access to audio devices or transport connections.
use ::opus::{Application, Bitrate, Channels};
use anyhow::{Result, ensure};

const VALUES: usize = 2 * 960;
const VALUES_44K: usize = 2 * 882;
#[cfg(any(windows, test))]
pub(super) const MAX_RTP_PAYLOAD: usize = 1100;

/// Shared conversion and framing for already-reviewed stereo PCM.
pub struct Encoder {
    inner: ::opus::Encoder,
    resampled: [i16; VALUES],
}
impl Encoder {
    pub fn new() -> Result<Self> {
        let mut inner = ::opus::Encoder::new(48_000, Channels::Stereo, Application::Audio)?;
        inner.set_bitrate(Bitrate::Bits(96_000))?;
        Ok(Self {
            inner,
            resampled: [0; VALUES],
        })
    }
    pub fn lookahead(&mut self) -> Result<u16> {
        Ok(u16::try_from(self.inner.get_lookahead()?)?)
    }
    /// Accept exactly 882 or 960 stereo frames. The resampling ratio is
    /// 160/147 and both rates have integral 20 ms boundaries.
    pub fn encode(&mut self, pcm: &[i16], packet: &mut [u8]) -> Result<usize> {
        ensure!(
            matches!(pcm.len(), VALUES | VALUES_44K),
            "Unexpected microphone frame size"
        );
        ensure!(
            (1..=1276).contains(&packet.len()),
            "Invalid Opus packet buffer"
        );
        let samples = if pcm.len() == VALUES {
            pcm
        } else {
            for (i, pair) in self.resampled.chunks_exact_mut(2).enumerate() {
                let p = i * 147;
                let a = p / 160;
                let b = (a + 1).min(881);
                let mix = (p % 160) as i32;
                for ch in 0..2 {
                    pair[ch] = ((i32::from(pcm[2 * a + ch]) * (160 - mix)
                        + i32::from(pcm[2 * b + ch]) * mix)
                        / 160) as i16;
                }
            }
            &self.resampled
        };
        Ok(self.inner.encode(samples, packet)?)
    }
}

/// The recording bridge supplies arbitrary blocks of up to 1024 frames,
/// independently of video frame rate. Keep at most one partial audio packet.
#[cfg(any(windows, test))]
pub(super) struct Packetizer {
    encoder: Encoder,
    rate: u32,
    consumed: u64,
    used: usize,
    pcm: [i16; VALUES],
}
#[cfg(any(windows, test))]
impl Packetizer {
    pub(super) fn new(rate: u32) -> Result<Self> {
        ensure!(
            matches!(rate, 44_100 | 48_000),
            "Expected 44.1 or 48 kHz stereo PCM"
        );
        let mut encoder = Encoder::new()?;
        encoder.inner.set_force_channels(Some(Channels::Stereo))?;
        Ok(Self {
            encoder,
            rate,
            consumed: 0,
            used: 0,
            pcm: [0; VALUES],
        })
    }
    pub(super) fn write(
        &mut self,
        mut pcm: &[i16],
        start: i64,
        duration: i64,
        mut publish: impl FnMut(Vec<u8>, i64) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            (2..=2048).contains(&pcm.len()) && pcm.len().is_multiple_of(2),
            "Invalid stereo PCM block"
        );
        let rate = u64::from(self.rate);
        let end = self.consumed + (pcm.len() / 2) as u64;
        let time = |n: u64| (n * 10_000_000 / rate) as i64;
        ensure!(
            end <= rate * 43201 && start == time(self.consumed) && duration == time(end) - start,
            "Non-contiguous Opus input clock"
        );
        let frames = rate / 50;
        let required = frames as usize * 2;
        while !pcm.is_empty() {
            let n = (required - self.used).min(pcm.len());
            self.pcm[self.used..self.used + n].copy_from_slice(&pcm[..n]);
            self.used += n;
            self.consumed += (n / 2) as u64;
            pcm = &pcm[n..];
            if self.used == required {
                let mut packet = [0; MAX_RTP_PAYLOAD];
                let len = self.encoder.encode(&self.pcm[..required], &mut packet)?;
                self.used = 0;
                publish(packet[..len].to_vec(), time(self.consumed - frames))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Encoder, MAX_RTP_PAYLOAD, Packetizer};
    use ::opus::{Channels, Decoder};
    use anyhow::Result;

    #[test]
    fn raw_packets_decode_in_stereo_on_exact_twenty_millisecond_boundaries() -> Result<()> {
        for rate in [44_100, 48_000] {
            let mut encoder = Packetizer::new(rate)?;
            let mut decoder = Decoder::new(48_000, Channels::Stereo)?;
            let mut count = 0;
            let mut peak = 0;
            let mut last = 0;
            let mut input = vec![0i16; 2 * rate as usize];
            // Nonmusical test impulses. The final 900 ms are silence.
            input[510] = 24000;
            input[511] = -16000;
            let mut offset = 0usize;
            let time = |n: usize| (n as u64 * 10_000_000 / u64::from(rate)) as i64;
            // Exercise 1-frame fragments and two packets completing in one call.
            for len in [1, rate as usize / 50 - 2, 1024, 512, 389]
                .into_iter()
                .cycle()
            {
                let end = (offset + len).min(rate as usize);
                encoder.write(
                    &input[offset * 2..end * 2],
                    time(offset),
                    time(end) - time(offset),
                    |data, pts| {
                        assert_eq!(pts, count * 200_000);
                        assert!((1..=MAX_RTP_PAYLOAD).contains(&data.len()));
                        assert!(!data.starts_with(b"OggS"));
                        let mut out = [0i16; 1920];
                        assert_eq!(decoder.decode(&data, &mut out, false)?, 960);
                        last = out.iter().map(|v| v.unsigned_abs()).max().unwrap();
                        peak = peak.max(last);
                        count += 1;
                        Ok(())
                    },
                )?;
                offset = end;
                if end == rate as usize {
                    break;
                }
            }
            assert_eq!((count, encoder.used), (50, 0));
            assert!(peak > 1000 && last < 100);
        }
        Ok(())
    }

    #[test]
    fn invalid_input_preserves_pending_samples_and_failed_publish_propagates() -> Result<()> {
        assert!(Packetizer::new(8_000).is_err());
        let mut raw = Encoder::new()?;
        assert!(raw.encode(&[0; 1919], &mut [0; 1100]).is_err());
        assert!(raw.encode(&[0; 1920], &mut []).is_err());
        let mut stream = Packetizer::new(48_000)?;
        stream.write(&[0; 960], 0, 100_000, |_, _| panic!("partial frame"))?;
        for (pcm, t, d) in [
            (1, 100_000, 100_000),
            (960, 0, 100_000),
            (960, 100_000, 1),
            (2050, 100_000, 100_000),
        ] {
            assert!(
                stream
                    .write(&vec![0; pcm], t, d, |_, _| panic!("invalid packet"))
                    .is_err()
            );
            assert_eq!(stream.used, 960);
        }
        let err = stream
            .write(&[0; 960], 100_000, 100_000, |_, t| {
                assert_eq!(t, 0);
                anyhow::bail!("receiver stopped")
            })
            .unwrap_err();
        assert_eq!(err.to_string(), "receiver stopped");
        Ok(())
    }
}
