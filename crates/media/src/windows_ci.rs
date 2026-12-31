//! Opt-in native session test. Uses the real WinRT backend, events and D3D
//! readback. The fixture contains no audio stream and remains muted throughout.
use super::{
    Backend, Control, ID3D11Texture2D, IInspectable, Interface, MediaPlaybackSession, Status,
    TypedEventHandler,
};
use crate::motion::{Phase, phase};
use anyhow::{Context as _, Result, ensure};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Media::Playback::MediaPlaybackState as State;

struct Sample {
    ms: u64,
    state: State,
    pixels: Option<Phase>,
}
struct Probe {
    // Drop the extra D3D references before the backend's COM apartment.
    textures: Option<(ID3D11Texture2D, ID3D11Texture2D)>,
    backend: Backend,
    status: Status,
    frames: u32,
}
impl Probe {
    fn sample(&mut self) -> Result<Sample> {
        let mut pixels = None;
        if let Some(frame) = self.backend.tick(&mut self.status)? {
            let surface = self.backend.surface.as_ref().context("No D3D surface")?;
            let (target, staging) = self
                .textures
                .get_or_insert_with(|| (surface.target.clone(), surface.staging.clone()));
            ensure!(
                target.as_raw() == surface.target.as_raw()
                    && staging.as_raw() == surface.staging.as_raw(),
                "A fixed-size video recreated its D3D textures"
            );
            pixels = Some(phase(&frame)?);
            self.frames += 1;
        }
        let session = &self.backend.session;
        let state = session.PlaybackState()?;
        // While opening or after close, the session has no usable clock.
        // A playing or paused sample must always read real WinRT position.
        let ms = if state == State::Playing || state == State::Paused {
            session.Position()?.Duration.max(0) as u64 / 10000
        } else {
            0
        };
        Ok(Sample { ms, state, pixels })
    }
    fn until(&mut self, what: &str, mut condition: impl FnMut(&Sample) -> bool) -> Result<Sample> {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let s = self.sample().with_context(|| format!("Checking {what}"))?;
            if condition(&s) {
                return Ok(s);
            }
            ensure!(
                Instant::now() < deadline,
                "Timed out waiting for {what}, native state {:?}, clock {} ms, {} frames",
                s.state,
                s.ms,
                self.frames
            );
            thread::sleep(Duration::from_millis(8));
        }
    }
    fn pause(&mut self) -> Result<()> {
        self.backend.control(Control::Pause(true))?;
        self.status.paused = true;
        self.until("native pause", |s| s.state == State::Paused)?;
        thread::sleep(Duration::from_millis(100));
        let paused = self.sample()?;
        ensure!(paused.state == State::Paused, "Pause did not persist");
        let start = paused.ms;
        // Longer than four consecutive fixture frame intervals.
        for _ in 0..8 {
            thread::sleep(Duration::from_millis(50));
            let s = self.sample()?;
            ensure!(
                s.state == State::Paused && start.abs_diff(s.ms) <= 25,
                "Paused native clock advanced from {start} to {} ms",
                s.ms
            );
        }
        Ok(())
    }
    fn seek(&mut self, target: u64, phase: Phase) -> Result<()> {
        ensure!(
            self.sample()?.ms.abs_diff(target) >= 250,
            "Expected a nontrivial seek"
        );
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let token = self.backend.session.SeekCompleted(&TypedEventHandler::<
            MediaPlaybackSession,
            IInspectable,
        >::new(move |_, _| {
            flag.store(true, Ordering::Release);
            Ok(())
        }))?;
        self.backend.control(Control::Seek(target))?;
        let mut observed = None;
        let sample = self
            .until(
                "paused seek pixels, WinRT SeekCompleted and target timestamp",
                |s| {
                    if let Some(pixels) = s.pixels {
                        observed = Some(pixels);
                    }
                    observed == Some(phase)
                        && done.load(Ordering::Acquire)
                        && s.state == State::Paused
                        && target.abs_diff(s.ms) <= 100
                },
            )
            .with_context(|| {
                format!("Paused seek to {target} ms expected {phase:?}, got {observed:?}")
            })?;
        self.backend.session.RemoveSeekCompleted(token)?;
        println!(
            "WinRT paused seek requested {target} ms, observed {} ms",
            sample.ms
        );
        Ok(())
    }
}

#[test]
#[ignore = "runs the silent H.264 motion fixture through WinRT MediaPlayer and D3D11"]
fn winrt_motion() -> Result<()> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/motion.mp4")
        .canonicalize()?;
    let uri = url::Url::from_file_path(file)
        .map_err(|_| anyhow::anyhow!("Invalid local motion fixture path"))?;
    ensure!(uri.host_str().is_none(), "Expected a local test fixture");
    let mut probe = Probe {
        textures: None,
        backend: Backend::open(uri.as_str(), true, 0, None, &AtomicBool::new(false))?,
        status: Status {
            repeat: true,
            muted: true,
            ..Default::default()
        },
        frames: 0,
    };
    probe.until("H.264 decoded pixels and running clock", |s| {
        s.state == State::Playing && s.ms >= 700 && s.pixels == Some(Phase::Late)
    })?;
    let duration = probe.backend.session.NaturalDuration()?.Duration / 10000;
    ensure!(
        (1450..=1550).contains(&duration) && probe.backend.session.CanSeek()?,
        "Expected seekable 1500 ms fixture, got {duration} ms"
    );
    ensure!(
        probe.backend.player.IsMuted()?
            && probe.backend.player.IsLoopingEnabled()?
            && probe.backend.player.IsVideoFrameServerEnabled()?,
        "Unexpected native frame-server settings"
    );
    probe.pause()?;
    probe.backend.control(Control::Volume(37))?;
    ensure!(
        (probe.backend.player.Volume()? - 0.37).abs() < 0.01 && probe.backend.player.IsMuted()?,
        "WinRT volume or mute state is incorrect"
    );
    probe.seek(167, Phase::Early)?;
    // Reproduce the operator's private cue workflow. Require the actual
    // image to change in both directions, with no Play call in between.
    for pair in 0..3 {
        // Force the intermittent paused transport path on every runner. The
        // decoder, SeekCompleted event, position and D3D readback stay real.
        let lost = pair == 1;
        probe
            .backend
            .events
            .suppress_frame_events
            .store(lost, Ordering::Release);
        let started = Instant::now();
        probe.seek(1000, Phase::Late)?;
        probe.seek(167, Phase::Early)?;
        if lost {
            ensure!(
                started.elapsed() >= Duration::from_millis(200),
                "Missing-event test did not exercise both held-frame probes"
            );
        }
    }
    probe.backend.control(Control::Pause(false))?;
    probe.status.paused = false;
    probe.until("early pixels after backward seek", |s| {
        s.state == State::Playing && s.ms < 450 && s.pixels == Some(Phase::Early)
    })?;
    probe.pause()?;
    probe.seek(1000, Phase::Late)?;
    probe.backend.control(Control::Pause(false))?;
    probe.status.paused = false;
    let tail = probe.until("late pixels after forward seek", |s| {
        s.state == State::Playing && s.ms >= 1000 && s.pixels == Some(Phase::Late)
    })?;
    // No seek or play calls here. Require the actual clock to wrap and the
    // image to change back to the early pattern under native repeat.
    let head = probe.until("unassisted WinRT loop wrap", |s| {
        s.state == State::Playing && s.ms < 400 && s.pixels == Some(Phase::Early)
    })?;
    ensure!(!probe.status.ended, "Looping ended playback");
    println!("WinRT H.264 D3D11 loop {} ms to {} ms", tail.ms, head.ms);
    probe.until("motion after the wrap", |s| {
        s.state == State::Playing && s.ms >= 650 && s.pixels == Some(Phase::Late)
    })?;
    probe.backend.control(Control::Repeat(false))?;
    probe.status.repeat = false;
    ensure!(
        !probe.backend.player.IsLoopingEnabled()?,
        "WinRT repeat remained enabled"
    );
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let s = probe.sample()?;
        if probe.status.ended && s.state != State::Playing {
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "Missing native end of stream, clock {} ms, state {:?}",
            s.ms,
            s.state
        );
        thread::sleep(Duration::from_millis(10));
    }
    ensure!(probe.frames >= 5, "Insufficient decoded frames");
    println!(
        "Checked {} silent H.264 frames with reusable BGRA D3D11 textures",
        probe.frames
    );
    drop(probe);
    println!("\nFREESHOW_MEDIA_TEST=PASS");
    Ok(())
}
