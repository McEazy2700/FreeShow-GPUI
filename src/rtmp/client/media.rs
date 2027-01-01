//! FLV AVC/AAC payloads for timestamped RTMP messages. The encoder supplies
//! one Annex B access unit per call, without B-frames (PTS = DTS).
use anyhow::{Result, bail, ensure};
const MAX_VIDEO: usize = 12 * 1024 * 1024;
const RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];
pub(super) fn aac_config(rate: u32) -> Result<[u8; 4]> {
    let Some(index) = RATES.iter().position(|&n| n == rate) else {
        bail!("Unsupported AAC sample rate")
    };
    // AudioSpecificConfig: AAC-LC object type 2, frequency index, stereo.
    let config = ((2u16 << 11) | ((index as u16) << 7) | (2 << 3)).to_be_bytes();
    Ok([0xaf, 0, config[0], config[1]])
}
fn marker(data: &[u8], mut from: usize) -> Option<(usize, usize)> {
    while from + 2 < data.len() {
        if data[from + 2] > 1 {
            from += 3;
        } else if data[from + 2] == 1 && data[from] == 0 && data[from + 1] == 0 {
            return Some((from, from + 3));
        } else {
            from += 1;
        }
    }
    None
}
#[derive(Default)]
pub(super) struct Avc {
    sps: Vec<u8>,
    pps: Vec<u8>,
    primed: bool,
    pub record: Vec<u8>,
    pub frame: Vec<u8>,
}
impl Avc {
    pub fn packet(&mut self, input: &[u8]) -> Result<()> {
        ensure!(
            input.len() <= MAX_VIDEO,
            "Encoded video frame exceeds 12 MiB"
        );
        let Some((start, mut at)) = marker(input, 0) else {
            bail!("Expected Annex B video")
        };
        ensure!(
            input[..start].iter().all(|&b| b == 0),
            "Expected Annex B start code"
        );
        self.frame.clear();
        self.record.clear();
        self.frame.reserve(input.len() + 5);
        self.frame.extend_from_slice(&[0x27, 1, 0, 0, 0]);
        let mut vcl = false;
        let mut idr = false;
        for _ in 0..1024 {
            let (mut end, next) = marker(input, at).unwrap_or((input.len(), 0));
            while end > at && input[end - 1] == 0 {
                end -= 1;
            }
            let unit = &input[at..end];
            ensure!(
                !unit.is_empty() && unit[0] & 0x80 == 0,
                "Malformed H.264 NAL unit"
            );
            let kind = unit[0] & 31;
            match kind {
                7 | 8 => {
                    ensure!(
                        unit.len() <= u16::MAX as usize
                            && unit.len() >= if kind == 7 { 4 } else { 2 },
                        "Invalid AVC configuration"
                    );
                    let stored = if kind == 7 {
                        &mut self.sps
                    } else {
                        &mut self.pps
                    };
                    if stored.as_slice() != unit {
                        self.primed = false;
                        stored.clear();
                        stored.extend_from_slice(unit);
                    }
                }
                1 | 5 | 6 => {
                    ensure!(unit.len() > 1, "Empty H.264 slice");
                    vcl |= kind != 6;
                    idr |= kind == 5;
                    self.frame
                        .extend_from_slice(&(unit.len() as u32).to_be_bytes());
                    self.frame.extend_from_slice(unit);
                }
                9..=12 => {}
                _ => bail!("Unsupported H.264 NAL unit"),
            }
            if next == 0 {
                if !vcl || (!self.primed && !idr) {
                    self.frame.clear();
                    return Ok(());
                }
                if idr {
                    self.frame[0] = 0x17;
                }
                if !self.primed {
                    ensure!(
                        !self.sps.is_empty() && !self.pps.is_empty(),
                        "Missing AVC sequence or picture parameters"
                    );
                    self.record.extend_from_slice(&[
                        0x17,
                        0,
                        0,
                        0,
                        0,
                        1,
                        self.sps[1],
                        self.sps[2],
                        self.sps[3],
                        0xff,
                        0xe1,
                    ]);
                    self.record
                        .extend_from_slice(&(self.sps.len() as u16).to_be_bytes());
                    self.record.extend_from_slice(&self.sps);
                    self.record.push(1);
                    self.record
                        .extend_from_slice(&(self.pps.len() as u16).to_be_bytes());
                    self.record.extend_from_slice(&self.pps);
                    self.primed = true;
                }
                return Ok(());
            }
            at = next;
        }
        bail!("Too many AVC NAL units")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_audio_specific_config_is_exact() {
        assert_eq!(aac_config(48000).unwrap(), [0xaf, 0, 0x11, 0x90]);
        assert_eq!(aac_config(44100).unwrap(), [0xaf, 0, 0x12, 0x10]);
        assert!(aac_config(0).is_err());
        assert!(aac_config(48001).is_err());
    }
    #[test]
    fn annex_b_to_avcc_waits_for_idr_and_reissues_changed_parameters() {
        let mut avc = Avc::default();
        let delta = [0, 0, 1, 0x41, 0x21];
        let idr = [0, 0, 1, 0x65, 0x45];
        let headers = [
            0, 0, 0, 1, 0x67, 0x42, 0x80, 0x1e, 0x89, 0, 0, 0, 1, 0x68, 0x81,
        ];
        avc.packet(&delta).unwrap();
        assert!(avc.frame.is_empty());
        assert!(avc.packet(&idr).is_err());
        avc.packet(&headers).unwrap();
        assert!(avc.frame.is_empty());
        avc.packet(&idr).unwrap();
        assert_eq!(
            avc.record,
            [
                0x17, 0, 0, 0, 0, 1, 0x42, 0x80, 0x1e, 0xff, 0xe1, 0, 5, 0x67, 0x42, 0x80, 0x1e,
                0x89, 1, 0, 2, 0x68, 0x81
            ]
        );
        assert_eq!(avc.frame, [0x17, 1, 0, 0, 0, 0, 0, 0, 2, 0x65, 0x45]);
        avc.packet(&delta).unwrap();
        assert!(avc.record.is_empty());
        assert_eq!(avc.frame[0], 0x27);
        avc.packet(&[0, 0, 1, 0x68, 0x82]).unwrap();
        avc.packet(&delta).unwrap();
        assert!(avc.frame.is_empty());
        avc.packet(&idr).unwrap();
        assert_eq!(avc.record.last(), Some(&0x82));
    }
    #[test]
    fn access_unit_limits_reject_truncated_and_excess_nals() {
        for data in [
            vec![],
            vec![1, 2, 3, 4],
            vec![0, 0, 1],
            vec![0, 0, 1, 0x67, 0x80],
            vec![0, 0, 1, 0xe5],
            vec![0, 0, 1, 9].repeat(1025),
        ] {
            assert!(Avc::default().packet(&data).is_err());
        }
    }
}
