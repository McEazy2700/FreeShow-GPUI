//! Establish the connection first. The desk rechecks the exact window and
//! opens capture only when the server has accepted publication.
use super::{Source, client};
use anyhow::{Context, Result, ensure};
use freeshow_media::broadcast::record::live::Packet;
use std::{
    sync::{
        Arc,
        atomic::Ordering::{Acquire, Release},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::whip::State;
pub(super) struct Worker {
    state: Arc<State>,
    // Keeps the handoff open until capture attaches or the desk cancels.
    #[cfg_attr(not(windows), allow(dead_code))]
    tx: SyncSender<Receiver<Packet>>,
    handle: Option<JoinHandle<Result<()>>>,
}
impl Worker {
    pub fn connect(target: super::Target, source: &Source) -> Result<Self> {
        let state = Arc::new(State::default());
        let shared = state.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let fps = source.fps;
        let rate = source.mic.as_ref().map_or(0, |m| m.rate());
        let handle = std::thread::Builder::new()
            .name("audience-publisher".into())
            .spawn(move || {
                let target = match target {
                    super::Target::Whip(t) => {
                        return crate::whip::publish(t, rate != 0, &shared, rx);
                    }
                    super::Target::Rtmp(t) => t,
                };
                let mut publisher = target.connect(&shared.stop)?;
                shared.ready.store(true, Release);
                let until = Instant::now() + Duration::from_secs(10);
                while !shared.stop.load(Acquire) {
                    match rx.recv_timeout(Duration::from_millis(50)) {
                        Ok(input) => return publish(&mut publisher, input, fps, rate, &shared),
                        Err(RecvTimeoutError::Disconnected) => break,
                        _ => ensure!(Instant::now() < until, "Audience did not start"),
                    }
                }
                Ok(())
            })?;
        Ok(Self {
            state,
            tx,
            handle: Some(handle),
        })
    }
    pub fn stop(&self) {
        self.state.stop.store(true, Release);
    }
    pub fn ready(&self) -> bool {
        self.state.ready.load(Acquire)
    }
    pub fn sent(&self) -> u64 {
        self.state.sent.load(Acquire)
    }
    #[cfg(windows)]
    pub fn attach(&self, rx: Receiver<Packet>) -> Result<()> {
        self.tx
            .try_send(rx)
            .map_err(|_| anyhow::anyhow!("Publisher disconnected before capture"))
    }
    pub fn finished(&mut self) -> Option<Result<()>> {
        if self.handle.as_ref()?.is_finished() {
            Some(
                self.handle
                    .take()?
                    .join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Publisher closed unexpectedly"))),
            )
        } else {
            None
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.stop()
    }
}
trait Sink {
    fn begin(&mut self, w: u32, h: u32, fps: u32, rate: u32) -> Result<()>;
    fn video(&mut self, data: &[u8], time: u32) -> Result<()>;
    fn audio(&mut self, data: &[u8], rate: u32, time: u32) -> Result<()>;
}
impl Sink for client::Publisher {
    fn begin(&mut self, w: u32, h: u32, fps: u32, rate: u32) -> Result<()> {
        self.metadata(w, h, fps, rate)
    }
    fn video(&mut self, data: &[u8], time: u32) -> Result<()> {
        client::Publisher::video(self, data, time)
    }
    fn audio(&mut self, data: &[u8], rate: u32, time: u32) -> Result<()> {
        client::Publisher::audio(self, data, rate, time)
    }
}
fn publish(
    out: &mut impl Sink,
    rx: Receiver<Packet>,
    fps: u32,
    rate: u32,
    state: &State,
) -> Result<()> {
    let mut start = None;
    let mut last = 0;
    let mut seen = Instant::now();
    while !state.stop.load(Acquire) {
        let packet = match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(packet) => packet,
            Err(RecvTimeoutError::Timeout) => {
                ensure!(
                    seen.elapsed() < Duration::from_secs(10),
                    "No frames from audience"
                );
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => anyhow::bail!("Audience capture interrupted"),
        };
        if state.stop.load(Acquire) {
            break;
        }
        let time = match &packet {
            Packet::Video { time, .. } | Packet::Audio { time, .. } => *time,
            Packet::Opus { .. } => anyhow::bail!("RTMP requires AAC"),
        };
        ensure!(time >= last, "Out-of-order packets");
        last = time;
        let ms = u32::try_from(time / 10_000).context("RTMP timestamp overflow")?;
        match packet {
            Packet::Video {
                width,
                height,
                data,
                ..
            } => {
                if start.is_none() {
                    out.begin(width, height, fps, rate)?;
                    start = Some((width, height));
                }
                ensure!(start == Some((width, height)), "Output size changed");
                if state.stop.load(Acquire) {
                    break;
                }
                out.video(&data, ms)?;
                state.sent.fetch_add(1, Release);
                seen = Instant::now();
            }
            Packet::Opus { .. } => anyhow::bail!("RTMP requires AAC"),
            Packet::Audio { rate: hz, data, .. } => {
                ensure!(
                    start.is_some() && rate != 0 && hz == rate,
                    "Unexpected audio packet"
                );
                out.audio(&data, rate, ms)?;
            }
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Trace(Vec<(u32, u32)>);
    impl Sink for Trace {
        fn begin(&mut self, w: u32, h: u32, fps: u32, rate: u32) -> Result<()> {
            assert_eq!((w, h, fps), (640, 360, 25));
            self.0.push((1, rate));
            Ok(())
        }
        fn video(&mut self, _: &[u8], time: u32) -> Result<()> {
            self.0.push((2, time));
            Ok(())
        }
        fn audio(&mut self, _: &[u8], rate: u32, time: u32) -> Result<()> {
            assert_eq!(rate, 48000);
            self.0.push((3, time));
            Ok(())
        }
    }
    fn video(time: i64) -> Packet {
        Packet::Video {
            width: 640,
            height: 360,
            time,
            data: vec![],
        }
    }
    fn audio(time: i64) -> Packet {
        Packet::Audio {
            rate: 48000,
            time,
            data: vec![],
        }
    }
    #[test]
    fn bounded_publish_orders_streams_and_respects_stop() {
        for rate in [0, 48000] {
            let (tx, rx) = mpsc::channel();
            for p in [
                video(0),
                audio(0),
                audio(213333),
                video(400000),
                video(10000),
            ] {
                tx.send(p).unwrap()
            }
            drop(tx);
            let mut sink = Trace::default();
            let state = State::default();
            assert!(publish(&mut sink, rx, 25, rate, &state).is_err());
            if rate == 0 {
                assert_eq!(sink.0, [(1, 0), (2, 0)])
            } else {
                assert_eq!(sink.0, [(1, 48000), (2, 0), (3, 0), (3, 21), (2, 40)])
            }
            let (tx, rx) = mpsc::channel();
            tx.send(video(0)).unwrap();
            state.stop.store(true, Release);
            sink.0.clear();
            publish(&mut sink, rx, 25, rate, &state).unwrap();
            assert!(sink.0.is_empty());
        }
    }
}
