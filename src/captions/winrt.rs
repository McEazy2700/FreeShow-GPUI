//! Exercise the same caption feed and media worker as the desk, including
//! WinRT frame-server readback on Windows and GStreamer on Linux. No mocks.
use super::{Clock, Display, Feed, Track};
use crate::video::Decoder;
use anyhow::{Result, ensure};
use freeshow_media::{Control, Frame, Status};
use std::{
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Copy, Clone, PartialEq)]
enum Pixels {
    Early,
    Late,
    Between,
}

// Same moving patch as freeshow-media's motion fixture test. Never trust
// position alone: a worker can acknowledge a seek before any pixels arrive.
fn pixels(frame: &Frame) -> Result<Pixels> {
    ensure!(
        (frame.width, frame.height, frame.bgra.len()) == (160, 90, 160 * 90 * 4),
        "Wrong H.264 fixture frame size"
    );
    let (mut red, mut green) = (0u32, 0u32);
    for y in 49..=55 {
        for x in 136..=142 {
            let i = (y * 160 + x) * 4;
            red += u32::from(frame.bgra[i + 2]);
            green += u32::from(frame.bgra[i + 1]);
        }
    }
    Ok(if green < 120 * 49 && red > 128 * 49 {
        Pixels::Early
    } else if green > 185 * 49 && red < 75 * 49 {
        Pixels::Late
    } else {
        Pixels::Between
    })
}

fn until(
    decoder: &Decoder,
    step: &str,
    ready: impl Fn(Status, Option<Pixels>) -> bool,
) -> Result<Status> {
    let start = Instant::now();
    let mut image = None;
    loop {
        if let Some(frame) = decoder.0.poll()? {
            image = Some(pixels(&frame)?);
        }
        let state = decoder.0.status();
        ensure!(state.muted, "Video lost mute during {step}");
        if ready(state, image) {
            println!("{step} at {} ms, pixels {image:?}", state.position_ms);
            return Ok(state);
        }
        ensure!(
            start.elapsed() < Duration::from_secs(15),
            "Timeout on {step}, media {state:?}, pixels {image:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn held(path: &Path) -> Result<Decoder> {
    let d = Decoder::start(path, None)?;
    d.0.caption_clock(true);
    until(&d, "running fixture", |s, p| {
        !s.paused
            && s.repeat
            && (1450..=1550).contains(&s.duration_ms)
            && (650..=1250).contains(&s.position_ms)
            && p == Some(Pixels::Late)
    })?;
    d.0.control(Control::Pause(true))?;
    until(&d, "pause", |s, _| s.paused)?;
    // Let the platform complete its pause before issuing the first seek.
    thread::sleep(Duration::from_millis(150));
    seek(&d, 167, Pixels::Early)?;
    Ok(d)
}

fn seek(d: &Decoder, ms: u64, want: Pixels) -> Result<()> {
    d.0.control(Control::Seek(ms))?;
    until(d, "paused seek", |s, image| {
        s.paused && !s.ended && s.position_ms.abs_diff(ms) <= 100 && image == Some(want)
    })?;
    Ok(())
}

fn view(feed: &Feed, track: &Track, d: &Decoder, visible: bool) -> Option<Display> {
    feed.frame(
        Instant::now(),
        Some(track),
        Clock::from_decoder(d, visible),
        0,
    )
}

fn expect(feed: &Feed, track: &Track, d: &Decoder, label: &str) {
    let frame = view(feed, track, d, true).expect("Bound feed unexpectedly stopped");
    assert_eq!(frame.visible(5).as_deref(), Some(label));
}

#[test]
#[ignore = "requires native H.264 decoding and the silent motion.mp4 fixture"]
fn native_subtitle_transport() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let srt = folder.path().join("first.srt");
    let vtt = folder.path().join("second.vtt");
    std::fs::write(
        &srt,
        "1\n00:00:00,000 --> 00:00:00,425\nStart A\n\n2\n00:00:00,750 --> 00:00:03,000\nFinish A\n",
    )?;
    std::fs::write(
        &vtt,
        "WEBVTT\n\n00:00.000 --> 00:00.425\nStart B\n\n00:00.750 --> 00:03.000\nFinish B\n",
    )?;
    let a = Track::open(&srt)?;
    let b = Track::open(&vtt)?;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/motion.mp4");

    let first = held(&path)?;
    let feed = Feed::Sidecar(Arc::downgrade(&first.1));
    let position = first.0.status().position_ms;
    // Cross both cue boundaries in wall time while holding the same frame.
    for _ in 0..10 {
        thread::sleep(Duration::from_millis(90));
        let _ = first.0.poll()?;
        let state = first.0.status();
        ensure!(
            state.paused && state.muted && state.position_ms.abs_diff(position) <= 30,
            "Paused fixture moved from {position} ms to {state:?}"
        );
        expect(&feed, &a, &first, "Start A");
    }
    assert!(view(&feed, &a, &first, false).unwrap().text.is_none());
    seek(&first, 1000, Pixels::Late)?;
    expect(&feed, &a, &first, "Finish A");
    seek(&first, 167, Pixels::Early)?;
    expect(&feed, &a, &first, "Start A");

    // Keep the old identity alive so the stale-feed check must compare
    // decoder identities even with the same file, frame, and seek target.
    let original = first.1.clone();
    drop(first);
    let second = held(&path)?;
    assert!(!Arc::ptr_eq(&original, &second.1));
    assert!(
        view(&feed, &a, &second, true).is_none(),
        "Stale feed followed a new decoder"
    );
    let feed = Feed::Sidecar(Arc::downgrade(&second.1));
    expect(&feed, &b, &second, "Start B");
    second.0.control(Control::Pause(false))?;
    until(&second, "playing across cues", |s, p| {
        !s.paused && (800..=1200).contains(&s.position_ms) && p == Some(Pixels::Late)
    })?;
    expect(&feed, &b, &second, "Finish B");
    second.0.control(Control::Repeat(false))?;
    until(&second, "native end of stream", |s, _| !s.repeat && s.ended)?;
    // The final VTT cue extends far past the 1.5-second fixture. The
    // production clock must disarm rather than retain the last caption.
    assert!(view(&feed, &b, &second, true).is_none());
    println!("FREESHOW_SUBTITLES_TEST=PASS");
    Ok(())
}
