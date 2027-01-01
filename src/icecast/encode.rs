//! One 20 ms Opus packet per Ogg page. The PCM bridge timestamps frames in
//! capture time, so a missing or muted block is silence, never repeated audio.
use anyhow::{Result, ensure};
use opus::{Application, Bitrate, Channels, Encoder};
use std::io::Write;

const fn table() -> [u32; 256] {
    let mut out = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut n = (i as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            n = (n << 1) ^ if n >> 31 != 0 { 0x04c11db7 } else { 0 };
            bit += 1;
        }
        out[i] = n;
        i += 1;
    }
    out
}
const CRC: [u32; 256] = table();
fn crc(page: &[u8]) -> u32 {
    page.iter()
        .fold(0u32, |s, b| (s << 8) ^ CRC[((s >> 24) as u8 ^ b) as usize])
}
pub(super) struct Stream {
    encoder: Encoder,
    serial: u32,
    sequence: u32,
    position: u64,
    page: Vec<u8>,
    pcm: [i16; 1920],
}
impl Stream {
    pub(super) fn start(out: &mut impl Write) -> Result<Self> {
        let mut encoder = Encoder::new(48000, Channels::Stereo, Application::Audio)?;
        encoder.set_bitrate(Bitrate::Bits(96000))?;
        let skip = u16::try_from(encoder.get_lookahead()?)?;
        let serial = uuid::Uuid::new_v4().as_fields().0;
        let mut stream = Self {
            encoder,
            serial,
            sequence: 0,
            position: 0,
            page: Vec::with_capacity(1400),
            pcm: [0; 1920],
        };
        let mut head = b"OpusHead".to_vec();
        head.extend([1, 2]);
        head.extend(skip.to_le_bytes());
        head.extend(48000u32.to_le_bytes());
        head.extend([0; 3]);
        stream.packet(out, 2, &head)?;
        let vendor = b"FreeShow GPUI";
        let mut tags = b"OpusTags".to_vec();
        tags.extend((vendor.len() as u32).to_le_bytes());
        tags.extend(vendor);
        tags.extend(0u32.to_le_bytes());
        stream.packet(out, 0, &tags)?;
        Ok(stream)
    }
    fn packet(&mut self, out: &mut impl Write, flags: u8, data: &[u8]) -> Result<()> {
        let page = &mut self.page;
        page.clear();
        page.extend(b"OggS");
        page.extend([0, flags]);
        page.extend(self.position.to_le_bytes());
        page.extend(self.serial.to_le_bytes());
        page.extend(self.sequence.to_le_bytes());
        page.extend([0; 4]);
        page.push((data.len() / 255 + 1) as u8);
        page.extend(std::iter::repeat_n(255, data.len() / 255));
        page.push((data.len() % 255) as u8);
        page.extend(data);
        let checksum = crc(page);
        page[22..26].copy_from_slice(&checksum.to_le_bytes());
        out.write_all(page)?;
        out.flush()?;
        self.sequence = self.sequence.wrapping_add(1);
        Ok(())
    }
    pub(super) fn audio(&mut self, out: &mut impl Write, pcm: &[i16], end: bool) -> Result<()> {
        ensure!(
            matches!(pcm.len(), 1764 | 1920),
            "Unexpected microphone frame size"
        );
        let pcm = if pcm.len() == 1920 {
            pcm
        } else {
            // Each 20ms block at 44.1 kHz contains exactly 882 stereo frames.
            for (i, pair) in self.pcm.chunks_exact_mut(2).enumerate() {
                let p = i * 147;
                let a = p / 160;
                let b = (a + 1).min(881);
                let mix = (p % 160) as i32;
                for ch in 0..2 {
                    pair[ch] = ((pcm[2 * a + ch] as i32 * (160 - mix)
                        + pcm[2 * b + ch] as i32 * mix)
                        / 160) as i16;
                }
            }
            &self.pcm
        };
        let mut packet = [0; 1276];
        let used = self.encoder.encode(pcm, &mut packet)?;
        self.position += 960;
        self.packet(out, if end { 4 } else { 0 }, &packet[..used])
    }
}

#[cfg(test)]
mod tests {
    use super::{Stream, crc};
    #[test]
    fn opus_decoder_gets_stereo_packets_and_silence() {
        let mut output = Vec::new();
        let mut s = Stream::start(&mut output).unwrap();
        for n in 0..8 {
            let mut block = vec![0; if n % 2 == 0 { 1920 } else { 1764 }];
            if n == 1 {
                block[230] = 28000;
                block[231] = 28000;
            }
            s.audio(&mut output, &block, n == 7).unwrap();
        }
        let mut decoder = opus::Decoder::new(48000, opus::Channels::Stereo).unwrap();
        let mut data = output.as_slice();
        let mut peak = 0;
        for i in 0..10u32 {
            assert_eq!(&data[..4], b"OggS");
            assert_eq!(
                data[5],
                if i == 0 {
                    2
                } else if i == 9 {
                    4
                } else {
                    0
                }
            );
            assert_eq!(u32::from_le_bytes(data[18..22].try_into().unwrap()), i);
            let n = data[26] as usize;
            let len = data[27..27 + n].iter().map(|&v| v as usize).sum::<usize>();
            let (page, rest) = data.split_at(27 + n + len);
            data = rest;
            let mut copy = page.to_vec();
            copy[22..26].fill(0);
            assert_eq!(crc(&copy).to_le_bytes(), page[22..26]);
            let body = &page[27 + n..];
            if i == 0 {
                assert_eq!(&body[..8], b"OpusHead");
                continue;
            }
            if i == 1 {
                assert_eq!(&body[..8], b"OpusTags");
                continue;
            }
            assert_eq!(
                u64::from_le_bytes(page[6..14].try_into().unwrap()),
                u64::from(i - 1) * 960
            );
            let mut result = [0i16; 1920];
            assert_eq!(decoder.decode(body, &mut result, false).unwrap(), 960);
            let max = result.iter().map(|v| v.unsigned_abs()).max().unwrap();
            peak = peak.max(max);
            if i == 9 {
                assert!(max < 100);
            }
        }
        assert!(data.is_empty() && peak > 1000);
    }
}
