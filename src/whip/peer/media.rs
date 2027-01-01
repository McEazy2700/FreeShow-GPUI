//! Bind the negotiated send-only tracks. The encoder timestamps share one
//! 100 ns clock. Map that clock to one wall time for RTCP sender reports and
//! to the distinct 90 kHz video and 48 kHz audio RTP clocks.
use super::*;

struct Track {
    mid: Mid,
    pt: Pt,
    clock: Frequency,
    last: Option<u64>,
}
impl Track {
    fn negotiated(rtc: &mut Rtc, mid: Mid, codec: Codec, clock: Frequency) -> Result<Self> {
        ensure!(
            rtc.media(mid)
                .is_some_and(|m| m.direction() == Direction::SendOnly),
            "WHIP track did not negotiate send-only"
        );
        let writer = rtc.writer(mid).context("Missing WHIP track")?;
        let pt = writer
            .payload_params()
            .find(|params| {
                let spec = params.spec();
                spec.codec == codec
                    && spec.clock_rate == clock
                    && match codec {
                        Codec::H264 => {
                            spec.format.packetization_mode == Some(1)
                                && spec
                                    .format
                                    .profile_level_id
                                    .is_some_and(|id| id >> 16 == 66)
                        }
                        Codec::Opus => spec.channels == Some(2),
                        _ => false,
                    }
            })
            .context("No compatible WHIP payload type")?
            .pt();
        Ok(Self {
            mid,
            pt,
            clock,
            last: None,
        })
    }
    fn write(&mut self, rtc: &mut Rtc, data: Vec<u8>, time: u64, wall: Instant) -> Result<()> {
        let ticks = ticks(time, self.clock)?;
        ensure!(
            self.last.is_none_or(|t| ticks > t),
            "Duplicate WHIP timestamp"
        );
        rtc.writer(self.mid)
            .context("WHIP sender closed")?
            .write(self.pt, wall, MediaTime::new(ticks, self.clock), data)
            .map_err(|_| anyhow::anyhow!("WHIP media write failed"))?;
        self.last = Some(ticks);
        Ok(())
    }
}
fn ticks(time: u64, clock: Frequency) -> Result<u64> {
    let scaled = (u128::from(time) * u128::from(clock.get()) + 5_000_000) / 10_000_000;
    u64::try_from(scaled).context("WHIP timestamp overflow")
}
fn keyframe(data: &[u8]) -> bool {
    // The native encoder normalizes all start codes to four bytes.
    let mut sps = false;
    let mut pps = false;
    for (i, window) in data.windows(6).enumerate() {
        if window[..4] != [0, 0, 0, 1] {
            continue;
        }
        match window[4] & 31 {
            7 => sps = window[5] == 66,
            8 => pps = sps,
            5 => return sps && pps && i > 0,
            1 => return false,
            _ => {}
        }
    }
    false
}
pub(super) struct Tracks {
    video: Track,
    audio: Option<Track>,
    size: Option<(u32, u32)>,
    start: Option<(Instant, u64)>,
    last: u64,
}
impl Tracks {
    pub(super) fn new(rtc: &mut Rtc, video: Mid, audio: Option<Mid>) -> Result<Self> {
        let video = Track::negotiated(rtc, video, Codec::H264, Frequency::NINETY_KHZ)?;
        let audio = audio
            .map(|mid| Track::negotiated(rtc, mid, Codec::Opus, Frequency::FORTY_EIGHT_KHZ))
            .transpose()?;
        Ok(Self {
            video,
            audio,
            size: None,
            start: None,
            last: 0,
        })
    }

    pub(super) fn send(&mut self, rtc: &mut Rtc, packet: Packet, now: Instant) -> Result<bool> {
        ensure!(rtc.is_connected(), "WHIP peer not connected");
        let (track, data, time, video) = match packet {
            Packet::Video {
                width,
                height,
                time,
                data,
            } => {
                ensure!(
                    (64..=4096).contains(&width)
                        && (64..=2160).contains(&height)
                        && (width | height) & 1 == 0
                        && (6..=4 * 1024 * 1024).contains(&data.len())
                        && data.starts_with(&[0, 0, 0, 1]),
                    "Invalid WHIP video frame"
                );
                if let Some(size) = self.size {
                    ensure!(size == (width, height), "WHIP output size changed");
                } else {
                    ensure!(keyframe(&data), "WHIP requires a Baseline AVC keyframe");
                    self.size = Some((width, height));
                }
                (&mut self.video, data, time, true)
            }
            Packet::Opus { time, data } => {
                ensure!(
                    self.start.is_some() && (1..=1200).contains(&data.len()),
                    "Invalid WHIP Opus packet"
                );
                (
                    self.audio.as_mut().context("WHIP audio was not approved")?,
                    data,
                    time,
                    false,
                )
            }
            Packet::Audio { .. } => bail!("WHIP requires Opus audio"),
        };
        let time = u64::try_from(time).context("Negative WHIP timestamp")?;
        ensure!(time >= self.last, "Out-of-order WHIP packet");
        let (origin, offset) = *self.start.get_or_insert((now, time));
        let relative = time - offset;
        let elapsed =
            Duration::from_nanos(relative.checked_mul(100).context("WHIP time overflow")?);
        let wall = origin.checked_add(elapsed).context("WHIP clock overflow")?;
        ensure!(
            now.saturating_duration_since(wall)
                .max(wall.saturating_duration_since(now))
                < Duration::from_secs(3),
            "WHIP source clock stalled"
        );
        track.write(rtc, data, relative, wall)?;
        self.last = time;
        Ok(video)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fractional_frame_intervals_do_not_accumulate_rounding_error() {
        for i in [0, 1, 60, 300_001, 45_000_000] {
            let time = i * 10_000_000 / 30;
            assert_eq!(ticks(time, Frequency::NINETY_KHZ).unwrap(), i * 3000);
            assert_eq!(ticks(time, Frequency::FORTY_EIGHT_KHZ).unwrap(), i * 1600);
        }
    }
    #[test]
    fn refuses_unframed_or_missing_parameter_sets() {
        for input in [
            vec![],
            vec![0, 0, 0, 1, 0x65, 0x88],
            vec![
                0, 0, 0, 1, 0x67, 100, 0, 0, 0, 1, 0x68, 1, 0, 0, 0, 1, 0x65, 1,
            ],
        ] {
            assert!(!keyframe(&input));
        }
    }
}
