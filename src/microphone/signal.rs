//! The CPAL callbacks do not allocate, wait for the disk, log or notify
//! GPUI. A bounded number of fixed-size packets crosses each queue.
use cpal::{FromSample, SizedSample};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*},
        mpsc::{Receiver, SyncSender},
    },
    time::{Duration, Instant},
};
pub(super) const SAMPLES: usize = 512;
pub(super) const PAUSE: u64 = 1;
pub(super) const MUTE: u64 = 2;

#[derive(Default)]
pub(super) struct Control {
    pub(super) rtmp: super::mp4::Bridge,
    pub(super) icecast: super::mp4::Bridge,
    pub(super) mp4: super::mp4::Bridge,
    pub spectrum: super::spectrum::Tap,
    pub stop: AtomicBool,
    pub state: AtomicU64,
    pub gain: AtomicU32,
    pub running: AtomicBool,
    pub monitor: AtomicBool,
    pub input_failed: AtomicBool,
    pub monitor_failed: AtomicBool,
    pub channels: AtomicU32,
    pub rate: AtomicU32,
    pub peak: [AtomicU32; 2],
    pub total: AtomicU64,
    pub callbacks: AtomicU64,
    pub lost: AtomicU64,
    pub monitor_skips: AtomicU64,
    pub clipped: AtomicU64,
}
impl Control {
    pub fn change(&self, bit: u64) {
        // Invalidate queued monitoring samples even if a mute/unmute
        // pair occurs between two consecutive output callbacks.
        let old = self.state.load(Acquire);
        self.state.store(old.wrapping_add(4) ^ bit, Release);
        if self.spectrum.enabled() {
            self.spectrum.set(true);
        }
    }
}
#[derive(Clone)]
pub(super) struct Block {
    pub start: u64,
    pub len: usize,
    pub pcm: [i16; SAMPLES],
    stamp: Instant,
    state: u64,
}

pub(super) fn capture<T: SizedSample>(
    control: Arc<Control>,
    channels: usize,
    record: Option<SyncSender<Block>>,
    monitor: Option<SyncSender<Block>>,
) -> impl FnMut(&[T])
where
    f32: FromSample<T>,
{
    let width = channels.min(2);
    let mut position = 0;
    move |data: &[T]| {
        if data.is_empty() || !control.running.load(Acquire) || control.stop.load(Acquire) {
            return;
        }
        control.callbacks.fetch_add(1, Release);
        let stamp = Instant::now();
        let token = control.spectrum.token();
        let gain = control.gain.load(Relaxed).min(200) as f32 / 100.;
        let mut remaining = data.len() / channels;
        for input in data.chunks(SAMPLES / width * channels) {
            let state = control.state.load(Acquire);
            if state & PAUSE != 0 || control.stop.load(Acquire) {
                return;
            }
            let count = input.len() / channels;
            if count == 0 {
                continue;
            }
            let mut b = Block {
                start: position,
                len: count * width,
                pcm: [0; SAMPLES],
                stamp,
                state,
            };
            if state & MUTE == 0 {
                let mut peak = [0u32; 2];
                let mut clipped = 0;
                for (frame, out) in input
                    .chunks_exact(channels)
                    .zip(b.pcm.chunks_exact_mut(width))
                {
                    for i in 0..width {
                        let x = frame[i].to_sample::<f32>() * gain;
                        let val = if x.is_finite() { x } else { 0. };
                        if val.abs() > 1. {
                            clipped += 1;
                        }
                        out[i] = (val.clamp(-1., 1.) * 32768.).round() as i16;
                        peak[i] = peak[i].max(u32::from(out[i].unsigned_abs()));
                    }
                }
                for (p, value) in control.peak.iter().zip(peak) {
                    p.fetch_max(value, Relaxed);
                }
                control.clipped.fetch_add(clipped, Relaxed);
                if token & 1 != 0 {
                    control
                        .spectrum
                        .feed(token, state, width, &b.pcm[..b.len], stamp);
                }
            }
            control.mp4.feed(
                stamp,
                control.rate.load(Relaxed),
                remaining,
                width,
                &b.pcm[..b.len],
            );
            control.icecast.feed(
                stamp,
                control.rate.load(Relaxed),
                remaining,
                width,
                &b.pcm[..b.len],
            );
            control.rtmp.feed(
                stamp,
                control.rate.load(Relaxed),
                remaining,
                width,
                &b.pcm[..b.len],
            );
            remaining -= count;
            if let Some(q) = &monitor
                && state & MUTE == 0
                && control.monitor.load(Acquire)
                && q.try_send(b.clone()).is_err()
            {
                control.monitor_skips.fetch_add(count as u64, Relaxed);
            }
            if let Some(q) = &record
                && q.try_send(b).is_err()
            {
                control.lost.fetch_add(count as u64, Relaxed);
            }
            position += count as u64;
            control.total.store(position, Release);
        }
    }
}

pub(super) fn playback<T: SizedSample + FromSample<f32>>(
    control: Arc<Control>,
    input: usize,
    output: usize,
    rx: Receiver<Block>,
) -> impl FnMut(&mut [T]) {
    let mut packet: Option<Block> = None;
    let mut index = 0;
    move |data: &mut [T]| {
        data.fill(T::EQUILIBRIUM);
        let now = Instant::now();
        let state = control.state.load(Acquire);
        if state & (MUTE | PAUSE) != 0
            || control.stop.load(Acquire)
            || !control.monitor.load(Acquire)
        {
            packet = None;
            return;
        }
        let mut remaining = 12; // bounded work on a badly delayed callback
        for frame in data.chunks_exact_mut(output) {
            loop {
                if let Some(b) = &packet
                    && index < b.len
                {
                    if b.state == state
                        && now.saturating_duration_since(b.stamp) <= Duration::from_millis(150)
                    {
                        let left = b.pcm[index] as f32 / 32768.;
                        let right = b.pcm[index + input - 1] as f32 / 32768.;
                        // Fixed -18 dB monitor attenuation, never use surround channels.
                        if output == 1 {
                            frame[0] = T::from_sample((left + right) * 0.0625);
                        } else {
                            frame[0] = T::from_sample(left * 0.125);
                            frame[1] = T::from_sample(right * 0.125);
                        }
                        index += input;
                        break;
                    }
                    control
                        .monitor_skips
                        .fetch_add(((b.len - index) / input) as u64, Relaxed);
                }
                packet = None;
                if remaining == 0 {
                    return;
                }
                remaining -= 1;
                let Ok(next) = rx.try_recv() else {
                    return;
                };
                packet = Some(next);
                index = 0;
            }
        }
    }
}
