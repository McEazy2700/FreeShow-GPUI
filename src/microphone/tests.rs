//! Synthetic control and PCM tests. These never enumerate or open devices.
use super::{
    signal::{self, Control, MUTE, PAUSE},
    wav::{self, Wav},
};
use std::{
    fs,
    path::Path,
    sync::{Arc, atomic::Ordering::*, mpsc::sync_channel},
};

fn active() -> Arc<Control> {
    let c = Arc::new(Control::default());
    c.gain.store(100, Release);
    c.running.store(true, Release);
    c
}
#[test]
fn capture_waits_for_start_and_ignores_samples_after_stop() {
    let c = Arc::new(Control::default());
    let (tx, rx) = sync_channel(2);
    let mut feed = signal::capture::<i16>(c.clone(), 1, Some(tx), None);
    feed(&[12, 34]);
    assert!(rx.try_recv().is_err());
    c.running.store(true, Release);
    c.gain.store(100, Release);
    feed(&[12, 34]);
    c.stop.store(true, Release);
    feed(&[56, 78]);
    assert_eq!(&rx.try_recv().unwrap().pcm[..2], &[12, 34]);
    assert!(rx.try_recv().is_err());
    assert_eq!(c.total.load(Acquire), 2);
}

#[test]
fn gain_clipping_meters_and_nonfinite_samples_ignore_unused_channels() {
    let c = active();
    c.gain.store(200, Release);
    let (tx, rx) = sync_channel(4);
    let mut feed = signal::capture::<f32>(c.clone(), 3, Some(tx), None);
    feed(&[
        0.25,
        -0.75,
        1.,
        f32::INFINITY,
        f32::NAN,
        0.75,
        -1.,
        0.,
        1.,
        1.,
    ]);
    let b = rx.try_recv().unwrap();
    assert_eq!(&b.pcm[..b.len], &[16384, -32768, 0, 0, -32768, 0]);
    assert_eq!(c.peak[0].load(Acquire), 32768);
    assert_eq!(c.peak[1].load(Acquire), 32768);
    assert_eq!(c.clipped.load(Acquire), 2);
    assert_eq!(c.total.load(Acquire), 3);
}

#[test]
fn mono_recording_handles_pause_resume_mute_and_final_header() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Mic.wav");
    let mut file = Wav::create(&path, 48000, 1).unwrap();
    let c = active();
    let (tx, rx) = sync_channel(8);
    let mut feed = signal::capture::<i16>(c.clone(), 1, Some(tx), None);
    feed(&[32767, -32768]);
    c.change(PAUSE);
    feed(&[444, -444]);
    c.change(MUTE);
    c.change(PAUSE);
    feed(&[100, 300]);
    c.change(MUTE);
    feed(&[1234, -5678]);
    for b in rx.try_iter() {
        file.append(&b).unwrap();
    }
    file.finish().unwrap();
    let data = fs::read(path).unwrap();
    assert_eq!(&data[..4], b"RIFF");
    assert_eq!(&data[4..8], &48u32.to_le_bytes());
    assert_eq!(&data[8..16], b"WAVEfmt ");
    assert_eq!(&data[16..24], &[16, 0, 0, 0, 1, 0, 1, 0]);
    assert_eq!(&data[24..28], &48000u32.to_le_bytes());
    assert_eq!(&data[28..32], &96000u32.to_le_bytes());
    assert_eq!(&data[32..36], &[2, 0, 16, 0]);
    assert_eq!(&data[36..40], b"data");
    assert_eq!(&data[40..44], &12u32.to_le_bytes());
    assert_eq!(
        &data[44..],
        &[32767i16, -32768, 0, 0, 1234, -5678]
            .map(i16::to_le_bytes)
            .concat()
    );
    assert_eq!(c.total.load(Acquire), 6);
}

#[test]
fn a_full_queue_counts_lost_stereo_frames_and_preserves_sample_timing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("full.WAV");
    let mut file = Wav::create(&path, 44100, 2).unwrap();
    let c = active();
    let (tx, rx) = sync_channel(1);
    let mut feed = signal::capture::<i16>(c.clone(), 2, Some(tx), None);
    feed(&[1, -1]);
    feed(&[200, -200, 300, -300]);
    file.append(&rx.try_recv().unwrap()).unwrap();
    feed(&[2, -2]);
    feed(&[111, 111]);
    file.append(&rx.try_recv().unwrap()).unwrap();
    file.pad(c.total.load(Acquire)).unwrap();
    assert_eq!(c.lost.load(Acquire), 3);
    assert!(file.pad(2).is_err());
    assert!(file.pad(90000).is_err());
    file.finish().unwrap();
    let data = fs::read(path).unwrap();
    assert_eq!(&data[22..24], &2u16.to_le_bytes());
    assert_eq!(&data[28..32], &176400u32.to_le_bytes());
    assert_eq!(
        &data[44..],
        &[1i16, -1, 0, 0, 0, 0, 2, -2, 0, 0]
            .map(i16::to_le_bytes)
            .concat()
    );
}

#[test]
fn monitoring_is_quiet_and_invalidates_buffered_audio_on_stop_or_mute() {
    let c = active();
    let (tx, rx) = sync_channel(3);
    let mut feed = signal::capture::<f32>(c.clone(), 1, None, Some(tx));
    let mut fill = signal::playback::<f32>(c.clone(), 1, 4, rx);
    let mut out = [9.; 4];
    feed(&[1.]);
    fill(&mut out);
    assert_eq!(out, [0.; 4]);
    c.monitor.store(true, Release);
    feed(&[0.5, 1., 1.]);
    fill(&mut out);
    assert_eq!(out, [0.0625, 0.0625, 0., 0.]);
    c.change(MUTE);
    c.change(MUTE);
    fill(&mut out);
    assert_eq!(out, [0.; 4]);
    assert_eq!(c.monitor_skips.load(Acquire), 2);
    feed(&[0.5]);
    c.stop.store(true, Release);
    fill(&mut out);
    assert_eq!(out, [0.; 4]);
}

#[test]
fn wide_device_packets_split_at_frame_boundaries_and_checkpoint_the_wav() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.wav");
    let mut file = Wav::create(&path, 8000, 2).unwrap();
    let c = active();
    let (tx, rx) = sync_channel(64);
    let mut feed = signal::capture::<i16>(c.clone(), 8, Some(tx), None);
    feed(&[5, 6, 7, 8, 9, 10, 11, 12].repeat(8193));
    for b in rx.try_iter() {
        file.append(&b).unwrap();
    }
    let checkpoint = fs::read(&path).unwrap();
    assert_eq!(&checkpoint[40..44], &(8192u32 * 4).to_le_bytes());
    file.finish().unwrap();
    let data = fs::read(path).unwrap();
    assert_eq!(&data[44..], &[5, 0, 6, 0].repeat(8193));
}

#[test]
fn recording_creates_new_local_files_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing.wav");
    fs::write(&path, b"preserve").unwrap();
    assert!(Wav::create(&path, 48000, 1).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"preserve");
    assert!(wav::validate(Path::new("relative.wav")).is_err());
    assert!(wav::validate(&dir.path().join("other.mp3")).is_err());
    assert!(wav::validate(&dir.path().join("../other.wav")).is_err());
    assert!(Wav::create(&dir.path().join("bad.wav"), 0, 0).is_err());
    #[cfg(windows)]
    {
        assert!(wav::validate(Path::new(r"\\server\share\test.wav")).is_err());
        assert!(wav::validate(Path::new(r"C:\recording:stream.wav")).is_err());
    }
}
