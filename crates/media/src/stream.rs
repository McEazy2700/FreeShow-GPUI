//! One-way, bounded MPEG Layer III input. A decoder never receives a URL,
//! a playlist, a redirect or a free-form file. Full queues slow the producer.
use super::{Endpoint, Player};
use anyhow::{Context, Result, ensure};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    },
    time::Duration,
};

#[derive(Copy, Clone)]
struct Header {
    rate: u32,
    channels: u32,
    #[cfg(windows)]
    bitrate: u32,
    samples: u32,
    length: usize,
}
impl Header {
    fn read(b: &[u8]) -> Result<Self> {
        ensure!(
            b.len() >= 4 && b[0] == 255 && b[1] & 0xe0 == 0xe0 && b[1] & 6 == 2 && (b[3] & 3) != 2,
            "Expected a direct MP3 audio stream"
        );
        let version = b[1] >> 3 & 3;
        ensure!(version != 1, "Invalid MPEG version");
        let index = (b[2] >> 4) as usize;
        ensure!((1..=14).contains(&index), "Unsupported MP3 bitrate");
        let high = version == 3;
        let bitrate: u32 = if high {
            [
                0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ][index]
        } else {
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160][index]
        } * 1000;
        let sample = (b[2] >> 2 & 3) as usize;
        ensure!(sample < 3, "Unsupported MP3 sample rate");
        let rate = [44100, 48000, 32000][sample]
            / if high {
                1
            } else if version == 2 {
                2
            } else {
                4
            };
        let length =
            ((if high { 144 } else { 72 }) * bitrate / rate + u32::from(b[2] >> 1 & 1)) as usize;
        ensure!((24..=2048).contains(&length), "Invalid MP3 frame length");
        Ok(Self {
            rate,
            channels: if b[3] >> 6 == 3 { 1 } else { 2 },
            #[cfg(windows)]
            bitrate,
            samples: if high { 1152 } else { 576 },
            length,
        })
    }
}

pub(super) struct Packet {
    pub data: Vec<u8>,
    pub start_ns: u64,
    pub end_ns: u64,
    header: Header,
}

pub struct AudioStream {
    tx: SyncSender<Packet>,
    cancel: Arc<AtomicBool>,
    previous: Option<Header>,
    samples: u64,
    buffer: Vec<u8>,
    skip: usize,
    tags: u8,
}
impl AudioStream {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
    /// Feed consecutive bytes, retaining only an incomplete frame or ID3 header.
    pub fn write(&mut self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            ensure!(!self.cancelled(), "Stream stopped");
            if self.skip != 0 {
                let size = self.skip.min(data.len());
                self.skip -= size;
                data = &data[size..];
                continue;
            }
            let required = if self.buffer.len() < 4 {
                4
            } else if self.buffer.starts_with(b"ID3") && self.previous.is_none() {
                10
            } else {
                Header::read(&self.buffer)?.length
            };
            let n = (required - self.buffer.len()).min(data.len());
            self.buffer.extend_from_slice(&data[..n]);
            data = &data[n..];
            if self.buffer.len() < required || required == 4 {
                continue;
            }
            if required == 10 {
                ensure!(
                    self.tags < 2
                        && (2..=4).contains(&self.buffer[3])
                        && self.buffer[6..].iter().all(|b| b & 128 == 0),
                    "Invalid ID3 header"
                );
                self.tags += 1;
                self.skip = self.buffer[6..]
                    .iter()
                    .fold(0usize, |size, &b| (size << 7) | b as usize);
                ensure!(self.skip <= 256 * 1024, "Oversized ID3 tag");
                if self.buffer[3] == 4 && self.buffer[5] & 0x10 != 0 {
                    self.skip += 10;
                }
                self.buffer.clear();
                continue;
            }
            let h = Header::read(&self.buffer)?;
            ensure!(
                self.previous
                    .is_none_or(|p| p.rate == h.rate && p.channels == h.channels),
                "Stream format changed"
            );
            self.previous = Some(h);
            let nanos =
                |samples: u64| (samples as u128 * 1_000_000_000 / u128::from(h.rate)) as u64;
            let start_ns = nanos(self.samples);
            self.samples += u64::from(h.samples);
            let mut packet = Packet {
                data: std::mem::take(&mut self.buffer),
                start_ns,
                end_ns: nanos(self.samples),
                header: h,
            };
            loop {
                match self.tx.try_send(packet) {
                    Ok(()) => break,
                    Err(TrySendError::Disconnected(_)) => anyhow::bail!("Stream stopped"),
                    Err(TrySendError::Full(p)) => {
                        ensure!(!self.cancelled(), "Stream stopped");
                        packet = p;
                        std::thread::sleep(Duration::from_millis(8));
                    }
                }
            }
        }
        Ok(())
    }
    pub fn received_audio(&self) -> bool {
        self.previous.is_some()
    }
}

pub(super) struct Input {
    pub rate: u32,
    pub channels: u32,
    #[cfg(windows)]
    pub bitrate: u32,
    rx: Receiver<Packet>,
    first: VecDeque<Packet>,
    pub cancel: Arc<AtomicBool>,
}
impl Input {
    pub fn prepare(rx: Receiver<Packet>, cancel: Arc<AtomicBool>) -> Result<Self> {
        let mut first = VecDeque::new();
        let start = std::time::Instant::now();
        while first.len() < 8 {
            ensure!(!cancel.load(Ordering::Acquire), "Stream stopped");
            ensure!(
                start.elapsed() < Duration::from_secs(20),
                "Stream did not provide enough audio to start"
            );
            match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(p) => first.push_back(p),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        ensure!(first.len() >= 2, "Stream ended before audio started");
        let h = first[0].header;
        Ok(Self {
            rate: h.rate,
            channels: h.channels,
            #[cfg(windows)]
            bitrate: h.bitrate,
            rx,
            first,
            cancel,
        })
    }
    pub fn next(&mut self) -> Option<Packet> {
        let start = std::time::Instant::now();
        while !self.cancel.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(20) {
            if let Some(p) = self.first.pop_front() {
                return Some(p);
            }
            match self.rx.recv_timeout(Duration::from_millis(25)) {
                Ok(p) => return Some(p),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        None
    }
}

impl Player {
    pub fn stream_on(
        volume: u8,
        device: Option<Endpoint>,
        producer: impl FnOnce(&mut AudioStream) -> Result<()> + Send + 'static,
    ) -> Result<Self> {
        ensure!(volume <= 100, "Maximum volume is 100%");
        let (tx, rx) = mpsc::sync_channel(96);
        let player = Self::run(super::Origin::Stream(rx), false, volume, false, device)?;
        let cancel = player.cancelled.clone();
        let state = player.shared.clone();
        std::thread::Builder::new()
            .name("freeshow-stream".into())
            .spawn(move || {
                let mut stream = AudioStream {
                    tx,
                    cancel,
                    previous: None,
                    samples: 0,
                    buffer: Vec::new(),
                    skip: 0,
                    tags: 0,
                };
                if let Err(err) = producer(&mut stream)
                    && !stream.cancelled()
                {
                    state.lock().unwrap().error = Some(err);
                    stream.cancel.store(true, Ordering::Release);
                }
            })
            .context("Start audio stream worker")?;
        Ok(player)
    }
    pub fn streaming(&self) -> bool {
        self.streaming
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    pub(crate) fn silent_frame() -> Vec<u8> {
        // MPEG-1 Layer III, 44.1 kHz, 128 kbit/s stereo. Both granules
        // have zero spectral data and no bit reservoir (digital silence).
        let mut frame = vec![0; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        frame
    }
    fn channel() -> (AudioStream, Receiver<Packet>) {
        let (tx, rx) = mpsc::sync_channel(96);
        (
            AudioStream {
                tx,
                cancel: Default::default(),
                previous: None,
                samples: 0,
                buffer: Vec::new(),
                skip: 0,
                tags: 0,
            },
            rx,
        )
    }
    pub(crate) fn sample_input() -> Input {
        let (mut w, rx) = channel();
        w.write(&silent_frame().repeat(20)).unwrap();
        let cancel = w.cancel.clone();
        drop(w);
        Input::prepare(rx, cancel).unwrap()
    }
    #[test]
    fn frame_boundaries_syncsafe_tags_and_continuous_clock() {
        let mut content = b"ID3\x04\0\0\0\0\0\x03abc".to_vec();
        let silence = silent_frame();
        content.extend(silence.repeat(10));
        for size in [1, 2, 4, 7, 10, 32, 417, 8192] {
            let (mut writer, rx) = channel();
            for part in content.chunks(size) {
                writer.write(part).unwrap();
            }
            assert!(writer.received_audio());
            let flag = writer.cancel.clone();
            drop(writer);
            let mut source = Input::prepare(rx, flag).unwrap();
            assert_eq!((source.rate, source.channels), (44100, 2));
            let mut time = 0;
            for _ in 0..10 {
                let frame = source.next().unwrap();
                assert_eq!(frame.data, silence);
                assert_eq!(frame.start_ns, time);
                time = frame.end_ns;
            }
            assert_eq!(time, 11520u64 * 1_000_000_000 / 44100);
            assert!(source.next().is_none());
        }
    }
    #[test]
    fn blocked_producer_stops_and_invalid_audio_is_never_accepted() {
        for bytes in [
            &b"#EXTM3U\n"[..],
            b"HTTP/1.1",
            b"ID3\x04\0\0\x7f\x7f\x7f\x7f",
            &[255, 251, 0, 0, 0],
            &[255, 251, 156, 0, 0],
        ] {
            let (mut w, rx) = channel();
            assert!(w.write(bytes).is_err());
            assert!(!w.received_audio() && rx.try_recv().is_err());
        }
        let (mut w, _rx) = channel();
        let mut other = silent_frame();
        other[3] = 0xc0;
        w.write(&silent_frame()).unwrap();
        assert!(w.write(&other).is_err());
        let (mut w, _rx) = channel();
        let flag = w.cancel.clone();
        w.write(&silent_frame().repeat(96)).unwrap();
        let thread = std::thread::spawn(move || w.write(&silent_frame()));
        flag.store(true, Ordering::Release);
        assert!(thread.join().unwrap().is_err());
    }
}

#[cfg(test)]
#[test]
fn stream_stop_cancels_buffering_and_queued_gain_controls_without_opening_a_device() {
    use super::Control;
    let (sender, stopped) = mpsc::sync_channel(1);
    let player = Player::stream_on(30, None, move |stream| {
        while !stream.cancelled() {
            std::thread::sleep(Duration::from_millis(5));
        }
        sender.send(()).unwrap();
        Ok(())
    })
    .unwrap();
    assert!(player.streaming());
    player.control(Control::Mute(true)).unwrap();
    player.control(Control::Pause(true)).unwrap();
    player.control(Control::Volume(7)).unwrap();
    assert!(player.status().muted && player.status().paused);
    assert_eq!(player.status().volume, 7);
    assert!(player.control(Control::Seek(1000)).is_err());
    assert!(player.control(Control::Repeat(true)).is_err());
    drop(player);
    stopped.recv_timeout(Duration::from_secs(2)).unwrap();
}
