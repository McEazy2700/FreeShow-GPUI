//! RTMP chunks. Control traffic is bounded separately from outgoing media.
//! Accept compressed inbound headers and interleaved chunk stream IDs.
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;
use zeroize::{Zeroize, Zeroizing};

pub(super) const DEFAULT: usize = 128;
pub(super) const CHUNK: usize = 4096;
const MAX_IN: usize = 65536;
const MAX_CHANNELS: usize = 16;
const EXTENDED: u32 = 0x00ff_ffff;
const BAD: &str = "Invalid RTMP chunk";
pub(super) struct Message {
    pub kind: u8,
    pub stream: u32,
    pub body: Zeroizing<Vec<u8>>,
}
#[derive(Clone, Copy)]
struct Header {
    kind: u8,
    stream: u32,
    len: usize,
    extended: bool,
}
struct Channel {
    header: Header,
    body: Zeroizing<Vec<u8>>,
}
pub(super) struct Decoder {
    size: usize,
    pending: Zeroizing<Vec<u8>>,
    channels: BTreeMap<u32, Channel>,
}
fn u24(data: &[u8]) -> usize {
    u32::from_be_bytes([0, data[0], data[1], data[2]]) as usize
}
impl Decoder {
    pub fn new() -> Self {
        Self {
            size: DEFAULT,
            pending: Zeroizing::new(Vec::with_capacity(MAX_IN + 16384)),
            channels: Default::default(),
        }
    }
    pub fn push(&mut self, part: &[u8]) -> Result<Vec<Message>> {
        ensure!(
            self.pending.len() + part.len() <= MAX_IN + 16384,
            "Excess RTMP control data"
        );
        self.pending.extend_from_slice(part);
        let mut output = Vec::new();
        let mut at = 0;
        while at < self.pending.len() {
            let data = &self.pending[at..];
            let form = data[0] >> 6;
            let (channel, base) = match data[0] & 63 {
                0 if data.len() >= 2 => (64 + data[1] as u32, 2),
                1 if data.len() >= 3 => (64 + u16::from_le_bytes([data[1], data[2]]) as u32, 3),
                0 | 1 => break,
                n => (n as u32, 1),
            };
            let mut prefix = base + [11usize, 7, 3, 0][form as usize];
            if data.len() < prefix {
                break;
            }
            let previous = self.channels.get(&channel);
            let count = previous.map_or(0, |c| c.body.len());
            ensure!(count == 0 || form == 3, BAD);
            let bytes = &data[base..];
            let mut header = if form == 0 {
                Header {
                    kind: 0,
                    stream: u32::from_le_bytes(bytes[7..11].try_into()?),
                    len: 0,
                    extended: false,
                }
            } else {
                previous.context(BAD)?.header
            };
            if form <= 1 {
                header.kind = bytes[6];
                header.len = u24(&bytes[3..]);
                ensure!(header.len <= MAX_IN, "Oversized RTMP control message");
            }
            if form <= 2 {
                header.extended = u24(bytes) == EXTENDED as usize;
            }
            if header.extended {
                prefix += 4;
            }
            let amount = header.len.checked_sub(count).context(BAD)?.min(self.size);
            if data.len() < prefix + amount {
                break;
            }
            ensure!(
                previous.is_some() || self.channels.len() < MAX_CHANNELS,
                "Too many RTMP channels"
            );
            let c = self.channels.entry(channel).or_insert_with(|| Channel {
                header,
                body: Default::default(),
            });
            c.header = header;
            if count == 0 {
                c.body.reserve(header.len);
            }
            c.body.extend_from_slice(&data[prefix..prefix + amount]);
            at += prefix + amount;
            if c.body.len() != header.len {
                continue;
            }
            let body = std::mem::take(&mut c.body);
            if matches!(header.kind, 1 | 2) {
                ensure!(header.stream == 0 && body.len() == 4, BAD);
                let n = u32::from_be_bytes(body[..].try_into()?);
                if header.kind == 1 {
                    ensure!((1..=0x7fff_ffff).contains(&n), BAD);
                    self.size = n as usize;
                } else if let Some(old) = self.channels.get_mut(&n) {
                    old.body.clear();
                }
            }
            ensure!(output.len() < 128, "Excess RTMP messages");
            output.push(Message {
                kind: header.kind,
                stream: header.stream,
                body,
            });
        }
        if at != 0 {
            // Errors can echo the stream key. Clear consumed command bytes
            // immediately instead of retaining them in the spare capacity.
            let keep = self.pending.len() - at;
            self.pending.copy_within(at.., 0);
            self.pending[keep..].zeroize();
            self.pending.truncate(keep);
        }
        Ok(output)
    }
}
pub(super) fn encode(
    out: &mut Vec<u8>,
    size: usize,
    channel: u8,
    kind: u8,
    stream: u32,
    ts: u32,
    payload: &[u8],
) -> Result<()> {
    if payload.is_empty()
        || payload.len() > EXTENDED as usize
        || !(2..=63).contains(&channel)
        || size == 0
    {
        bail!("Invalid RTMP output size")
    }
    out.clear();
    // Reserve all bytes before copying data such as a publish key. Reallocating
    // a partially serialized command could leave residual credentials behind.
    out.reserve(payload.len() + 12 + 5 * payload.len().div_ceil(size));
    out.push(channel);
    out.extend_from_slice(&ts.min(EXTENDED).to_be_bytes()[1..]);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes()[1..]);
    out.push(kind);
    out.extend_from_slice(&stream.to_le_bytes());
    for (i, part) in payload.chunks(size).enumerate() {
        if i != 0 {
            out.push(0xc0 | channel);
        }
        if ts >= EXTENDED {
            out.extend_from_slice(&ts.to_be_bytes());
        }
        out.extend_from_slice(part);
    }
    Ok(())
}
