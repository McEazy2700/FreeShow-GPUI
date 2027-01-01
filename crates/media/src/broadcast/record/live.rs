//! Native audience-window encoding for an explicitly approved publisher.
//! No endpoint, credentials, network I/O, microphone discovery or file access.
//! A slow publisher ends the session instead of dropping parts of an AVC GOP.
use super::{Status, audio};
use anyhow::Result;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    thread::JoinHandle,
};
#[cfg(any(windows, test))]
use {
    super::opus,
    anyhow::ensure,
    std::{
        collections::VecDeque,
        sync::mpsc::{self, SyncSender, TrySendError},
    },
};
#[cfg(windows)]
use {
    super::{aac, avc, capture, color, timing},
    anyhow::Context,
    std::time::{Duration, Instant},
};

/// Complete access units ordered by nonnegative timestamp in 100 ns units.
/// At a tie, the video precedes the audio. There is no encoder tail on stop.
pub enum Packet {
    /// H.264 Annex B with SPS/PPS on IDR and no B frames.
    Video {
        data: Vec<u8>,
        time: i64,
        width: u32,
        height: u32,
    },
    /// Raw stereo AAC-LC (128 kbit/s), 1024 samples per channel, no ADTS.
    Audio { data: Vec<u8>, time: i64, rate: u32 },
    /// WHIP only. Raw, 20 ms stereo Opus at a 48 kHz RTP clock.
    Opus { data: Vec<u8>, time: i64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Format {
    Aac,
    Opus,
}

#[cfg(windows)]
enum Sound {
    Aac(Box<aac::Encoder>),
    Opus(Box<opus::Packetizer>),
}

pub struct Live {
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<Status>>,
    worker: Option<JoinHandle<Result<()>>>,
    #[cfg(windows)]
    binding: Option<capture::Binding>,
}
impl Live {
    /// Snapshot the client geometry without starting a capture or keeping
    /// the window reserved while the operator checks the destination.
    #[cfg(windows)]
    pub fn review_size(hwnd: isize) -> Result<[i32; 2]> {
        capture::Binding::new(hwnd)?.target().client()
    }
    /// Call on the owner thread for the specific reviewed audience HWND.
    /// Bitrate is in bits per second. Audio must come from an existing tap.
    pub fn start(
        hwnd: isize,
        approved: [i32; 2],
        fps: u32,
        bitrate: u32,
        audio: Option<audio::Audio>,
    ) -> Result<(Self, Receiver<Packet>)> {
        Self::start_with(
            hwnd,
            approved,
            fps,
            bitrate,
            audio.map(|a| (a, Format::Aac)),
        )
    }
    /// Same reviewed window and optional microphone as start, with Opus
    /// packets instead of AAC for the low-latency WHIP publisher.
    pub fn start_whip(
        hwnd: isize,
        approved: [i32; 2],
        fps: u32,
        bitrate: u32,
        audio: Option<audio::Audio>,
    ) -> Result<(Self, Receiver<Packet>)> {
        Self::start_with(
            hwnd,
            approved,
            fps,
            bitrate,
            audio.map(|a| (a, Format::Opus)),
        )
    }
    fn start_with(
        hwnd: isize,
        approved: [i32; 2],
        fps: u32,
        bitrate: u32,
        audio: Option<(audio::Audio, Format)>,
    ) -> Result<(Self, Receiver<Packet>)> {
        #[cfg(not(windows))]
        {
            let _ = (hwnd, approved, fps, bitrate, audio);
            anyhow::bail!("Live audience encoding requires Windows")
        }
        #[cfg(windows)]
        {
            settings(fps, bitrate)?;
            let binding = capture::Binding::new(hwnd)?;
            let target = binding.target();
            ensure!(
                target.client()? == approved,
                "Audience size changed. Review again."
            );
            let stop = Arc::new(AtomicBool::new(false));
            let status = Arc::new(Mutex::new(Status::default()));
            let (halt, stats) = (stop.clone(), status.clone());
            let (tx, rx) = mpsc::sync_channel(24);
            let worker = std::thread::Builder::new()
                .name("audience-encoder".into())
                .spawn(move || {
                    let result = run(target, approved, fps, bitrate, audio, &halt, &stats, tx);
                    // A local stop revokes the HWND binding immediately. That
                    // can interrupt a pending read, which is a normal shutdown.
                    if halt.load(Ordering::Acquire) {
                        Ok(())
                    } else {
                        result
                    }
                })?;
            Ok((
                Self {
                    stop,
                    status,
                    worker: Some(worker),
                    binding: Some(binding),
                },
                rx,
            ))
        }
    }
    pub fn status(&self) -> Status {
        *self.status.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        #[cfg(windows)]
        {
            self.binding = None;
        }
        if let Some(t) = self.worker.as_ref() {
            t.thread().unpark();
        }
    }
    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    pub fn finished(&mut self) -> Option<Result<()>> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        self.stop();
        Some(self.join())
    }
    pub fn close(mut self) -> Result<()> {
        self.stop();
        self.join()
    }
    fn join(&mut self) -> Result<()> {
        if let Some(t) = self.worker.take() {
            t.join()
                .map_err(|_| anyhow::anyhow!("Live encoder stopped unexpectedly"))??;
        }
        Ok(())
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(any(windows, test))]
fn settings(fps: u32, bitrate: u32) -> Result<()> {
    ensure!(
        matches!(fps, 15 | 25 | 30),
        "Select 15, 25 or 30 fps for live output"
    );
    ensure!(
        (32_000..=100_000_000).contains(&bitrate),
        "Invalid live bitrate"
    );
    Ok(())
}

#[cfg(any(windows, test))]
impl Packet {
    fn time(&self) -> i64 {
        match self {
            Self::Video { time, .. } | Self::Audio { time, .. } | Self::Opus { time, .. } => *time,
        }
    }
    fn bytes(&self) -> usize {
        match self {
            Self::Video { data, .. } | Self::Audio { data, .. } | Self::Opus { data, .. } => {
                data.len()
            }
        }
    }
}

#[cfg(any(windows, test))]
#[derive(Default)]
struct Interleave {
    audio: bool,
    video_queue: VecDeque<Packet>,
    audio_queue: VecDeque<Packet>,
    last_video: Option<i64>,
    last_audio: Option<i64>,
    held: usize,
}
#[cfg(any(windows, test))]
impl Interleave {
    fn push(&mut self, packet: Packet) -> Result<()> {
        let (queue, last, limit) = match packet {
            Packet::Video { .. } => (&mut self.video_queue, &mut self.last_video, 4 * 1024 * 1024),
            Packet::Audio { .. } | Packet::Opus { .. } => {
                ensure!(self.audio, "Unexpected live audio");
                let limit = if matches!(packet, Packet::Opus { .. }) {
                    opus::MAX_RTP_PAYLOAD
                } else {
                    8192
                };
                (&mut self.audio_queue, &mut self.last_audio, limit)
            }
        };
        let time = packet.time();
        ensure!(
            time >= 0 && last.is_none_or(|t| t < time),
            "Invalid live timestamp"
        );
        let size = packet.bytes();
        ensure!(
            (1..=limit).contains(&size) && self.held + size <= 16 * 1024 * 1024 && queue.len() < 64,
            "Live encoder backlog exceeded"
        );
        self.held += size;
        *last = Some(time);
        queue.push_back(packet);
        Ok(())
    }

    /// Wait for the slower encoder, typically AAC. No unbounded buffering,
    /// and never manufacture timestamps to hide an encoder stall.
    fn flush(
        &mut self,
        tx: &SyncSender<Packet>,
        stop: &AtomicBool,
        stats: &mut Status,
    ) -> Result<bool> {
        loop {
            if stop.load(Ordering::Acquire) {
                return Ok(false);
            }
            let video = match (self.video_queue.front(), self.audio_queue.front()) {
                (Some(v), Some(a)) => v.time() <= a.time(),
                (Some(_), None) if !self.audio => true,
                _ => return Ok(true),
            };
            let packet = if video {
                self.video_queue.pop_front()
            } else {
                self.audio_queue.pop_front()
            }
            .expect("selected a nonempty queue");
            self.held -= packet.bytes();
            match tx.try_send(packet) {
                Ok(()) => stats.sent += u64::from(video),
                Err(TrySendError::Disconnected(_)) => return Ok(false),
                Err(TrySendError::Full(_)) => anyhow::bail!("Live publisher is too slow"),
            }
        }
    }
}

#[cfg(windows)]
struct Codecs {
    width: u32,
    height: u32,
    nv12: Vec<u8>,
    video: avc::Encoder,
    sound: Option<(audio::Audio, Sound)>,
    queue: Interleave,
}
#[cfg(windows)]
impl Codecs {
    fn new(
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        mic: Option<(audio::Audio, Format)>,
    ) -> Result<Self> {
        let video = avc::Encoder::new(width, height, fps, bitrate)?;
        let sound = if let Some((a, fmt)) = mic {
            let encoder = match fmt {
                Format::Aac => Sound::Aac(Box::new(aac::Encoder::new(a.rate())?)),
                Format::Opus => Sound::Opus(Box::new(opus::Packetizer::new(a.rate())?)),
            };
            Some((a, encoder))
        } else {
            None
        };
        let queue = Interleave {
            audio: sound.is_some(),
            ..Default::default()
        };
        Ok(Self {
            width,
            height,
            nv12: vec![0; width as usize * height as usize * 3 / 2],
            video,
            sound,
            queue,
        })
    }
    fn encode(&mut self, bgra: &[u8], origin: Instant, time: i64, duration: i64) -> Result<()> {
        let (width, height) = (self.width, self.height);
        ensure!(
            bgra.len() == width as usize * height as usize * 4,
            "Live frame size changed"
        );
        // SAFETY: the initialized byte plane has identical alignment and
        // length as MaybeUninit<u8>. nv12 writes bytes and never deinitializes.
        let dst = unsafe {
            std::slice::from_raw_parts_mut(self.nv12.as_mut_ptr().cast(), self.nv12.len())
        };
        color::nv12(bgra, width as usize, dst);
        for frame in self.video.write(&self.nv12, time, duration)? {
            self.queue.push(Packet::Video {
                data: frame.data,
                time: frame.time,
                width,
                height,
            })?;
        }
        if let Some((mic, encoder)) = &mut self.sound {
            let rate = mic.rate();
            // Absorb the microphone callback's ordinary arrival jitter.
            mic.write_until(
                origin,
                (time - 1_000_000).max(0),
                |pcm, t, d| match encoder {
                    Sound::Aac(aac) => {
                        for frame in aac.write(pcm, t, d)? {
                            self.queue.push(Packet::Audio {
                                data: frame.data,
                                time: frame.time,
                                rate,
                            })?;
                        }
                        Ok(())
                    }
                    Sound::Opus(opus) => opus.write(pcm, t, d, |data, time| {
                        self.queue.push(Packet::Opus { data, time })
                    }),
                },
            )?;
        }
        ensure!(
            time - self.queue.last_video.unwrap_or(0) < 30_000_000
                && (!self.queue.audio || time - self.queue.last_audio.unwrap_or(0) < 30_000_000),
            "Live encoder stalled"
        );
        Ok(())
    }
}

#[cfg(windows)]
fn run(
    target: capture::Target,
    approved: [i32; 2],
    fps: u32,
    bitrate: u32,
    mic: Option<(audio::Audio, Format)>,
    stop: &AtomicBool,
    status: &Mutex<Status>,
    tx: SyncSender<Packet>,
) -> Result<()> {
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let _apt = capture::Apartment::new()?;
    let mut source = capture::Capture::new(target).context("Opening approved audience output")?;
    let crop = source.crop();
    ensure!(
        target.client()? == approved
            && crop.width as i32 == (approved[0] & !1)
            && crop.height as i32 == approved[1],
        "Audience size changed. Review again."
    );
    let (w, h) = (crop.width, crop.height & !1);
    let mut codecs = Codecs::new(w, h, fps, bitrate, mic)?;
    let mut bgra = vec![0; crop.len()];
    let len = w as usize * h as usize * 4;
    let mut state = Status {
        size: [w, h],
        receivers: 1,
        ..Status::default()
    };
    *status.lock().unwrap_or_else(|e| e.into_inner()) = state;
    let start = Instant::now();
    let mut clock = None;
    let mut next = 0u64;
    while !stop.load(Ordering::Acquire) {
        let tick = if let Some(origin) = clock {
            let elapsed = Instant::now().duration_since(origin);
            ensure!(
                elapsed < Duration::from_secs(12 * 3600),
                "12 hour live session limit"
            );
            let due = Duration::from_nanos((next * 1_000_000_000).div_ceil(u64::from(fps)));
            if elapsed < due {
                std::thread::park_timeout(due - elapsed);
                continue;
            }
            ensure!(
                elapsed - due < Duration::from_secs(2),
                "Live output interrupted"
            );
            (elapsed.as_nanos() * u128::from(fps) / 1_000_000_000) as u64
        } else {
            0
        };
        source.check()?;
        let fresh = source.read(&mut bgra)?;
        if clock.is_none() && !fresh {
            ensure!(
                start.elapsed() < Duration::from_secs(5),
                "Windows delivered no audience frames"
            );
            std::thread::park_timeout(Duration::from_millis(15));
            continue;
        }
        let origin = *clock.get_or_insert_with(|| {
            if let Some((audio, _)) = &mut codecs.sound {
                audio.discard_preroll();
            }
            Instant::now()
        });
        let (time, duration) = timing(tick, fps);
        if stop.load(Ordering::Acquire) {
            break;
        }
        source.check()?;
        codecs.encode(&bgra[..len], origin, time, duration)?;
        source.check()?;
        if !codecs.queue.flush(&tx, stop, &mut state)? {
            break;
        }
        state.skipped += tick.saturating_sub(next);
        next = tick + 1;
        *status.lock().unwrap_or_else(|e| e.into_inner()) = state;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn video(time: i64) -> Packet {
        Packet::Video {
            data: vec![0, 0, 0, 1, 0x65],
            time,
            width: 160,
            height: 90,
        }
    }
    fn audio(time: i64) -> Packet {
        Packet::Audio {
            data: vec![0x21, 0x10],
            time,
            rate: 48_000,
        }
    }

    #[test]
    fn timestamp_order_with_independent_encoder_delays() -> Result<()> {
        let mut queue = Interleave {
            audio: true,
            ..Default::default()
        };
        let (tx, rx) = mpsc::sync_channel(8);
        let stop = AtomicBool::new(false);
        let mut stats = Status::default();
        queue.push(video(0))?;
        queue.push(video(33))?;
        assert!(queue.flush(&tx, &stop, &mut stats)?);
        assert!(rx.try_recv().is_err());
        for t in [0, 21, 42, 63, 84] {
            queue.push(audio(t))?;
        }
        queue.push(video(66))?;
        queue.flush(&tx, &stop, &mut stats)?;
        let out: Vec<_> = rx
            .try_iter()
            .map(|p| (p.time(), matches!(p, Packet::Video { .. })))
            .collect();
        assert_eq!(
            out,
            [
                (0, true),
                (0, false),
                (21, false),
                (33, true),
                (42, false),
                (63, false),
                (66, true)
            ]
        );
        assert_eq!((stats.sent, queue.held), (3, 2));
        assert!(queue.push(video(66)).is_err());
        assert!(queue.push(audio(1)).is_err());
        queue.push(video(99))?;
        stop.store(true, Ordering::Release);
        assert!(!queue.flush(&tx, &stop, &mut stats)?);
        assert!(rx.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn no_audio_video_never_waits_and_backpressure_fails_closed() -> Result<()> {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut queue = Interleave::default();
        let stop = AtomicBool::new(false);
        let mut stats = Status::default();
        assert!(queue.push(audio(0)).is_err());
        assert!(queue.push(video(-1)).is_err());
        queue.push(video(0))?;
        assert!(queue.flush(&tx, &stop, &mut stats)?);
        queue.push(video(1))?;
        assert!(queue.flush(&tx, &stop, &mut stats).is_err());
        assert_eq!(stats.sent, 1);
        drop(rx);
        queue.push(video(2))?;
        assert!(!queue.flush(&tx, &stop, &mut stats)?);
        Ok(())
    }

    #[test]
    fn review_limits_and_lagging_encoder_bound() -> Result<()> {
        assert!(settings(30, 4_000_000).is_ok());
        assert!(settings(0, 4_000_000).is_err());
        assert!(settings(25, 0).is_err());
        let mut q = Interleave {
            audio: true,
            ..Default::default()
        };
        for t in 0..64 {
            q.push(audio(t))?;
        }
        assert!(q.push(audio(64)).is_err());
        Ok(())
    }

    #[test]
    fn real_opus_bridge_interleaves_at_each_live_frame_rate() -> Result<()> {
        for (fps, rate) in [(15, 44_100), (25, 48_000), (30, 44_100)] {
            let (tap, mut mic) = audio::channel(rate)?;
            let origin = std::time::Instant::now();
            assert!(tap.feed(origin, 2, &[700, -700, 0, 0]));
            let mut encoder = opus::Packetizer::new(rate)?;
            let (tx, rx) = mpsc::sync_channel(24);
            let stop = AtomicBool::new(false);
            let mut queue = Interleave {
                audio: true,
                ..Default::default()
            };
            let mut stats = Status::default();
            let (mut previous, mut count) = (0, 0);
            for tick in 0..=u64::from(fps) {
                let (t, _) = super::super::timing(tick, fps);
                queue.push(video(t))?;
                mic.write_until(origin, t, |pcm, start, duration| {
                    encoder.write(pcm, start, duration, |data, time| {
                        queue.push(Packet::Opus { data, time })
                    })
                })?;
                assert!(queue.flush(&tx, &stop, &mut stats)?);
                for p in rx.try_iter() {
                    assert!(previous <= p.time());
                    previous = p.time();
                    match p {
                        Packet::Opus { time, data } => {
                            assert_eq!(time, count * 200_000);
                            assert!((1..=opus::MAX_RTP_PAYLOAD).contains(&data.len()));
                            count += 1;
                        }
                        Packet::Video { .. } => {}
                        Packet::Audio { .. } => panic!("Unexpected AAC packet"),
                    }
                }
            }
            assert_eq!((count, stats.sent), (50, u64::from(fps)));
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn synthetic_live_av_mux() -> Result<()> {
        check_mux(Format::Aac)
    }

    #[cfg(windows)]
    #[test]
    fn synthetic_live_whip_mux() -> Result<()> {
        check_mux(Format::Opus)
    }

    #[cfg(windows)]
    fn check_mux(format: Format) -> Result<()> {
        // Use production conversion, both software transforms, common clock
        // and bounded interleave without opening any capture/network device.
        let _apt = capture::Apartment::new()?;
        let (tap, mic) = audio::channel(48_000)?;
        let origin = Instant::now();
        let mut codecs = Codecs::new(320, 180, 30, 1_000_000, Some((mic, format)))?;
        let mut pixels = vec![0; 320 * 180 * 4];
        let (tx, rx) = mpsc::sync_channel(24);
        let stop = AtomicBool::new(false);
        let mut stats = Status::default();
        let mut last = None;
        let mut audio_count = 0;
        for tick in 0..90 {
            let (pts, d) = timing(tick, 30);
            if tick == 0 {
                assert!(tap.feed(origin, 2, &[100, -100, 0, 0]));
            }
            pixels[..320 * 4].fill(tick as u8);
            codecs.encode(&pixels, origin, pts, d)?;
            assert!(codecs.queue.flush(&tx, &stop, &mut stats)?);
            for p in rx.try_iter() {
                if let Some(t) = last {
                    assert!(p.time() >= t);
                } else {
                    assert!(matches!(p, Packet::Video { time: 0, .. }));
                }
                last = Some(p.time());
                match p {
                    Packet::Video {
                        width,
                        height,
                        data,
                        ..
                    } => {
                        assert_eq!([width, height], [320, 180]);
                        assert!(data.starts_with(&[0, 0, 0, 1]));
                    }
                    Packet::Opus { data, time } => {
                        assert_eq!(format, Format::Opus);
                        assert_eq!(time, audio_count * 200_000);
                        assert!(!data.is_empty());
                        audio_count += 1;
                    }
                    Packet::Audio { rate, data, .. } => {
                        assert_eq!(format, Format::Aac);
                        assert_eq!(rate, 48_000);
                        assert!(!data.is_empty());
                        audio_count += 1;
                    }
                }
            }
        }
        assert!(stats.sent >= 60 && audio_count >= 90);
        Ok(())
    }
}
