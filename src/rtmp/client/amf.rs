//! Small AMF0 command subset. Never display or retain server-supplied text.
use anyhow::{Context, Result, bail, ensure};
use zeroize::Zeroizing;

pub(super) struct Encoder(pub Zeroizing<Vec<u8>>);
impl Encoder {
    fn new() -> Self {
        Self(Zeroizing::new(Vec::with_capacity(4096)))
    }
    fn utf(&mut self, s: &str) {
        self.0.extend_from_slice(&(s.len() as u16).to_be_bytes());
        self.0.extend_from_slice(s.as_bytes());
    }
    pub fn text(&mut self, s: &str) {
        self.0.push(2);
        self.utf(s)
    }
    pub fn number(&mut self, n: f64) {
        self.0.push(0);
        self.0.extend_from_slice(&n.to_be_bytes());
    }
    pub fn field(&mut self, key: &str, value: &str) {
        self.utf(key);
        self.text(value);
    }
    fn flag(&mut self, k: &str, b: bool) {
        self.utf(k);
        self.0.extend_from_slice(&[1, u8::from(b)]);
    }
    fn num(&mut self, k: &str, n: u32) {
        self.utf(k);
        self.number(n as f64);
    }
    pub fn end(&mut self) {
        self.0.extend_from_slice(&[0, 0, 9]);
    }
    pub fn command(name: &str, tx: u8) -> Self {
        let mut e = Self::new();
        e.text(name);
        e.number(tx.into());
        e
    }
    pub fn connect(app: &str, url: &str) -> Self {
        let mut e = Self::command("connect", 1);
        e.0.push(3);
        e.field("app", app);
        e.field("type", "nonprivate");
        e.field("flashVer", "FMLE/3.0 (compatible; FreeShow GPUI)");
        e.field("tcUrl", url);
        e.flag("fpad", false);
        e.num("capabilities", 15);
        e.num("audioCodecs", 1024);
        e.num("videoCodecs", 128);
        e.num("videoFunction", 1);
        e.num("objectEncoding", 0);
        e.end();
        e
    }
    pub fn create() -> Self {
        let mut e = Self::command("createStream", 2);
        e.0.push(5);
        e
    }
    pub fn publish(key: &str) -> Self {
        let mut e = Self::command("publish", 0);
        e.0.push(5);
        e.text(key);
        e.text("live");
        e
    }
    pub fn metadata(width: u32, height: u32, fps: u32, rate: u32) -> Self {
        let mut e = Self::new();
        e.text("@setDataFrame");
        e.text("onMetaData");
        e.0.push(8);
        e.0.extend_from_slice(&(if rate == 0 { 5u32 } else { 9u32 }).to_be_bytes());
        e.field("encoder", "FreeShow GPUI");
        e.num("width", width);
        e.num("height", height);
        e.num("framerate", fps);
        e.num("videocodecid", 7);
        if rate != 0 {
            e.num("audiocodecid", 10);
            e.num("audiosamplerate", rate);
            e.num("audiosamplesize", 16);
            e.flag("stereo", true);
        }
        e.end();
        e
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Event {
    Connected,
    Created(u32),
    Published,
    Other,
}
const BAD: &str = "Invalid RTMP command";
struct Decoder<'a> {
    data: &'a [u8],
    remaining: usize,
    code: Option<&'a [u8]>,
    error: bool,
}
impl<'a> Decoder<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (part, rest) = self.data.split_at_checked(n).context(BAD)?;
        self.data = rest;
        Ok(part)
    }
    fn utf(&mut self) -> Result<&'a [u8]> {
        let len = u16::from_be_bytes(self.take(2)?.try_into()?) as usize;
        self.take(len)
    }
    fn text(&mut self) -> Result<&'a [u8]> {
        ensure!(self.take(1)? == [2], BAD);
        self.utf()
    }
    fn number(&mut self) -> Result<f64> {
        let n = f64::from_be_bytes(self.take(8)?.try_into()?);
        ensure!(n.is_finite(), BAD);
        Ok(n)
    }
    fn value(&mut self, depth: u8) -> Result<Option<f64>> {
        ensure!(depth <= 8 && self.remaining > 0, BAD);
        self.remaining -= 1;
        match self.take(1)?[0] {
            0 => return Ok(Some(self.number()?)),
            1 => {
                self.take(1)?;
            }
            2 => {
                self.utf()?;
            }
            t @ (3 | 8) => {
                if t == 8 {
                    self.take(4)?;
                }
                loop {
                    let name = self.utf()?;
                    if name.is_empty() && self.data.first() == Some(&9) {
                        self.take(1)?;
                        break;
                    }
                    if depth == 0 && matches!(name, b"code" | b"level") {
                        let value = self.text()?;
                        if name == b"code" {
                            ensure!(self.code.replace(value).is_none(), BAD);
                        } else if value == b"error" {
                            self.error = true;
                        }
                    } else {
                        self.value(depth + 1)?;
                    }
                }
            }
            5 | 6 => {}
            7 => {
                self.take(2)?;
            }
            10 => {
                let n = u32::from_be_bytes(self.take(4)?.try_into()?) as usize;
                ensure!(n <= self.remaining, BAD);
                for _ in 0..n {
                    self.value(depth + 1)?;
                }
            }
            11 => {
                self.take(10)?;
            }
            12 => {
                let n = u32::from_be_bytes(self.take(4)?.try_into()?) as usize;
                self.take(n)?;
            }
            _ => bail!(BAD),
        }
        Ok(None)
    }
}
pub(super) fn event(bytes: &[u8]) -> Result<Event> {
    let mut d = Decoder {
        data: bytes,
        remaining: 256,
        code: None,
        error: false,
    };
    let name = d.text()?;
    if matches!(name, b"_error" | b"close" | b"onFCUnpublish") {
        bail!("RTMP server rejected or ended the stream")
    }
    if !matches!(name, b"_result" | b"onStatus") {
        return Ok(Event::Other);
    }
    ensure!(d.take(1)? == [0], BAD);
    let tx = d.number()?;
    d.value(0)?;
    let result = d.value(0)?;
    while !d.data.is_empty() {
        d.value(0)?;
    }
    ensure!(!d.error, "RTMP server refused the stream");
    if name == b"_result" {
        if tx == 1.0 {
            ensure!(
                d.code == Some(b"NetConnection.Connect.Success".as_slice()),
                "RTMP connection denied"
            );
            return Ok(Event::Connected);
        }
        if tx == 2.0 {
            let stream = result.context(BAD)?;
            ensure!(
                (1.0..=u32::MAX as f64).contains(&stream) && stream.fract() == 0.,
                BAD
            );
            return Ok(Event::Created(stream as u32));
        }
    } else {
        match d.code {
            Some(b"NetStream.Publish.Start") => return Ok(Event::Published),
            Some(b"NetStream.Publish.Notify" | b"NetConnection.Connect.Success") => {}
            _ => bail!("RTMP publishing ended or was refused"),
        }
    }
    Ok(Event::Other)
}
