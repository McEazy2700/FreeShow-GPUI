//! A pending choice is bound to a particular live capture. It cannot start a
//! device, hold it open, or attach to a different microphone on a restart.
use super::{
    Panel,
    signal::{Control, MUTE, PAUSE},
};
use anyhow::{Context, Result, ensure};
use freeshow_media::broadcast::record::audio::Tap;
use freeshow_media::broadcast::record::audio::{self, Audio};
use std::{
    sync::{
        Arc, Mutex, Weak,
        atomic::{
            AtomicBool,
            Ordering::{Acquire, Release},
        },
    },
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(crate) struct Permission {
    input: Weak<Control>,
    rate: u32,
}
impl PartialEq for Permission {
    fn eq(&self, other: &Self) -> bool {
        self.rate == other.rate && self.input.ptr_eq(&other.input)
    }
}
impl Permission {
    pub(crate) fn label(&self) -> String {
        format!("Live microphone • {} Hz • Stereo AAC", self.rate)
    }
    pub(crate) fn active(&self) -> bool {
        self.input.upgrade().is_some_and(|source| {
            source.running.load(Acquire)
                && !source.stop.load(Acquire)
                && !source.input_failed.load(Acquire)
        })
    }
    #[cfg(any(windows, test))]
    pub(crate) fn attach(&self) -> Result<Audio> {
        self.bind(|s| &s.mp4)
    }
    pub(crate) fn attach_stream(&self) -> Result<Audio> {
        self.bind(|s| &s.icecast)
    }
    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }
    #[cfg(any(windows, test))]
    pub(crate) fn attach_rtmp(&self) -> Result<Audio> {
        self.bind(|s| &s.rtmp)
    }
    fn bind(&self, select: fn(&Control) -> &Bridge) -> Result<Audio> {
        let source = self.input.upgrade().context("Microphone closed")?;
        ensure!(
            self.active() && source.state.load(Acquire) & (MUTE | PAUSE) == 0,
            "Microphone unavailable. Check the input and review again."
        );
        let (tap, audio) = audio::channel(self.rate)?;
        let bridge = select(&source);
        *bridge
            .tap
            .lock()
            .map_err(|_| anyhow::anyhow!("Audio tap unavailable"))? = Some(tap);
        bridge.enabled.store(true, Release);
        Ok(audio)
    }
}
impl Panel {
    pub(crate) fn mp4_input(&self) -> Option<Permission> {
        let control = &self.session.as_ref()?.control;
        let rate = control.rate.load(Acquire);
        let token = Permission {
            input: Arc::downgrade(control),
            rate,
        };
        (token.active()
            && matches!(rate, 44100 | 48000)
            && control.state.load(Acquire) & (MUTE | PAUSE) == 0)
            .then_some(token)
    }
}

#[derive(Default)]
pub(super) struct Bridge {
    enabled: AtomicBool,
    tap: Mutex<Option<Tap>>,
}
impl Bridge {
    pub(super) fn feed(&self, at: Instant, rate: u32, remaining: usize, width: usize, pcm: &[i16]) {
        if !self.enabled.load(Acquire) || rate == 0 {
            return;
        }
        let Ok(tap) = self.tap.try_lock() else {
            return;
        };
        let delay = Duration::from_nanos(remaining as u64 * 1_000_000_000 / rate as u64);
        if let Some(start) = at.checked_sub(delay)
            && !tap
                .as_ref()
                .is_some_and(|sender| sender.feed(start, width, pcm))
        {
            // Let the operator thread release the old queue, never CPAL.
            self.enabled.store(false, Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::microphone::{device::Session, signal};
    #[test]
    fn mp4_review_binds_only_an_active_supported_unmuted_input() {
        let mut panel = Panel::default();
        assert!(panel.mp4_input().is_none());
        panel.session = Some(Session::synthetic());
        let c = panel.session.as_ref().unwrap().control.clone();
        c.rate.store(96_000, Release);
        assert!(panel.mp4_input().is_none());
        c.rate.store(48_000, Release);
        let permit = panel.mp4_input().unwrap();
        c.change(MUTE);
        assert!(panel.mp4_input().is_none() && permit.attach().is_err());
        c.change(MUTE);
        let mut audio = permit.attach().unwrap();
        let mut broadcast = permit.attach_rtmp().unwrap();
        let mut radio = permit.attach_stream().unwrap();
        let mut feed = signal::capture::<f32>(c.clone(), 1, None, None);
        let start = Instant::now() - Duration::from_millis(15);
        feed(&[0.25; 480]);
        c.change(MUTE);
        feed(&[0.75; 480]);
        c.change(PAUSE);
        feed(&[1.; 480]);
        let mut pcm = Vec::new();
        audio
            .write_until(start, 600_000, |inbound, _, _| {
                pcm.extend_from_slice(inbound);
                Ok(())
            })
            .unwrap();
        for track in [&mut broadcast, &mut radio] {
            let mut copy = Vec::new();
            track
                .write_until(start, 600_000, |p, _, _| {
                    copy.extend_from_slice(p);
                    Ok(())
                })
                .unwrap();
            assert_eq!(pcm, copy);
        }
        assert_eq!(pcm.iter().filter(|&&s| s == 8192).count(), 960);
        assert!(pcm.iter().all(|s| matches!(*s, 0 | 8192)));
        c.stop.store(true, Release);
        assert!(!permit.active() && permit.attach().is_err());
        panel.session = Some(Session::synthetic());
        panel
            .session
            .as_ref()
            .unwrap()
            .control
            .rate
            .store(48000, Release);
        assert!(panel.mp4_input().unwrap() != permit);
        drop(audio);
    }
}
