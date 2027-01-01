//! Windows software H.264 transport encoder. The caller owns the MTA and
//! supplies tightly packed, limited-range BT.709 NV12. This module neither
//! captures nor publishes media. Frames are single Annex B access units.
//!
//! Keep one encoder per stream. Submit increasing timestamps in 100 ns
//! units and forward each returned packet in order. The encoder requests a
//! two-second GOP, low latency and constant bitrate. Baseline excludes
//! B pictures, so the packet timestamp serves as both DTS and PTS.
//! Call `finish` to drain on a graceful stop. Dropping discards pending work.
//!
//! On Windows `cargo test -p freeshow-media synthetic_avc_` checks packet
//! headers, timestamps and decoded motion using generated NV12 samples.
//! It requires the built-in Media Foundation H.264 software codecs.
use anyhow::{Context, Result, ensure};
#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::Encoder;
#[cfg(test)]
mod tests;

#[cfg(windows)]
#[derive(Debug)]
pub struct Frame {
    /// Four-byte start codes. Every IDR includes the active SPS and PPS.
    pub data: Vec<u8>,
    /// Presentation and decoding timestamp in 100 ns units. No B pictures.
    pub time: i64,
}

const LIMIT: usize = 16 * 1024 * 1024;
const START: &[u8] = &[0, 0, 0, 1];
const MAX_PARAMETER: usize = u16::MAX as usize;

fn validate(w: u32, h: u32, fps: u32, bitrate: u32) -> Result<usize> {
    ensure!(
        (64..=4096).contains(&w) && (64..=2160).contains(&h) && (w | h) & 1 == 0,
        "H.264 requires even dimensions between 64 × 64 and 4096 × 2160"
    );
    ensure!((1..=60).contains(&fps), "Invalid H.264 frame rate");
    ensure!(
        (32_000..=100_000_000).contains(&bitrate),
        "Invalid H.264 bitrate in bits per second"
    );
    Ok((w * h * 3 / 2) as usize)
}

// Media Foundation's H.264 encoder returns byte-stream NALs. Accept both
// start-code widths and leading/trailing zeros, with a bounded slice count.
fn nals(bytes: &[u8]) -> Result<Vec<&[u8]>> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= LIMIT,
        "Invalid AVC packet size"
    );
    let mut units = Vec::with_capacity(8);
    let mut first = None;
    let mut zeros = 0;
    for (i, &v) in bytes.iter().enumerate() {
        if v == 0 {
            zeros += 1;
            continue;
        }
        if v == 1 && zeros >= 2 {
            if let Some(begin) = first {
                units.push(&bytes[begin..i - zeros]);
                ensure!(units.len() < 4096, "Too many AVC units");
            } else {
                ensure!(i == zeros, "Data before AVC start code");
            }
            first = Some(i + 1);
        }
        zeros = 0;
    }
    let begin = first.context("No Annex B start code")?;
    units.push(&bytes[begin..bytes.len() - zeros]);
    ensure!(
        units.iter().all(|u| u
            .first()
            .is_some_and(|h| h & 0x80 == 0 && (1..=23).contains(&(h & 31)))),
        "Invalid AVC unit"
    );
    Ok(units)
}

#[derive(Default)]
struct Parameters {
    sps: Vec<u8>,
    pps: Vec<u8>,
}
impl Parameters {
    fn remember(&mut self, unit: &[u8]) -> Result<()> {
        let dest = match unit.first().context("Empty AVC parameter")? & 31 {
            7 => {
                ensure!(
                    unit.len() >= 5 && unit[1] == 66,
                    "Expected a Baseline H.264 sequence"
                );
                &mut self.sps
            }
            8 => {
                ensure!(unit.len() >= 2, "Invalid AVC picture parameter set");
                &mut self.pps
            }
            _ => return Ok(()),
        };
        ensure!(unit.len() <= MAX_PARAMETER, "AVC parameter set too large");
        dest.clear();
        dest.extend_from_slice(unit);
        Ok(())
    }
    fn header(&mut self, bytes: &[u8]) -> Result<()> {
        ensure!(
            !bytes.is_empty() && bytes.len() <= MAX_PARAMETER * 2 + 16,
            "Invalid AVC header size"
        );
        if bytes.first() != Some(&1) {
            for unit in nals(bytes)? {
                self.remember(unit)?
            }
        } else {
            // AVCDecoderConfigurationRecord with one active SPS/PPS pair.
            let mut rest = bytes.get(5..).context("Missing AVC sequence settings")?;
            for kind in [7, 8] {
                let count = *rest.first().context("Missing AVC parameter count")?;
                ensure!(
                    if kind == 7 {
                        count & 31 == 1
                    } else {
                        count == 1
                    },
                    "Expected one AVC parameter set"
                );
                let prefix = rest.get(1..3).context("Missing AVC parameter length")?;
                let size = u16::from_be_bytes([prefix[0], prefix[1]]) as usize;
                let unit = rest
                    .get(3..3 + size)
                    .context("Truncated AVC parameter set")?;
                ensure!(
                    unit.first().is_some_and(|h| h & 31 == kind),
                    "Wrong AVC parameter type"
                );
                self.remember(unit)?;
                rest = &rest[3 + size..];
            }
        }
        Ok(())
    }
    fn ready(&self) -> bool {
        !self.sps.is_empty() && !self.pps.is_empty()
    }
    fn frame(&mut self, bytes: &[u8]) -> Result<Option<Vec<u8>>> {
        let units = nals(bytes)?;
        let mut picture = None;
        for unit in &units {
            match unit[0] & 31 {
                kind @ (1 | 5) => {
                    ensure!(
                        unit.len() > 1 && picture.is_none_or(|prev| prev == kind),
                        "Invalid AVC access unit"
                    );
                    picture = Some(kind);
                }
                7 | 8 => self.remember(unit)?,
                6 | 9..=12 => {}
                _ => anyhow::bail!("Unsupported AVC video unit"),
            }
        }
        let Some(kind) = picture else { return Ok(None) };
        let idr = kind == 5;
        ensure!(!idr || self.ready(), "Missing AVC keyframe parameters");
        let size = units
            .iter()
            .filter(|u| !matches!(u[0] & 31, 7 | 8))
            .map(|u| 4 + u.len())
            .sum::<usize>()
            + if idr {
                8 + self.sps.len() + self.pps.len()
            } else {
                0
            };
        ensure!(size <= LIMIT, "AVC access unit too large");
        let mut data = Vec::with_capacity(size);
        let mut push = |u: &[u8]| {
            data.extend_from_slice(START);
            data.extend_from_slice(u);
        };
        // The AUD, if present, precedes the SPS/PPS. SEI and slices follow.
        for unit in &units {
            if unit[0] & 31 == 9 {
                push(unit)
            }
        }
        if idr {
            push(&self.sps);
            push(&self.pps)
        }
        for unit in units {
            if !matches!(unit[0] & 31, 7..=9) {
                push(unit)
            }
        }
        Ok(Some(data))
    }
}
