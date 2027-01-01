use super::{
    dsp::{HZ, Processor, Settings, db},
    render::{self, Applied, Work},
};
use std::{fs, path::Path, sync::atomic::Ordering};

#[test]
fn flat_processing_preserves_every_pcm16_level_and_silence() {
    let mut p = Processor::new(Settings::default(), 44100).unwrap();
    for n in i16::MIN..=i16::MAX {
        assert_eq!(p.frame(&[n as f32 / 32768., 0.]).unwrap(), [n, 0]);
    }
    assert_eq!(p.stats.clipped, 0);
    assert!(p.frame(&[f32::NAN]).is_err());
    assert!(p.frame(&[]).is_err());
}

#[test]
fn each_band_has_the_expected_gain_and_channels_stay_independent() {
    let rate = 48000;
    for (index, center) in HZ.iter().enumerate() {
        let mut settings = Settings::default();
        settings.bands[index] = 6;
        let mut p = Processor::new(settings, rate).unwrap();
        let mut power = [0.; 2];
        for n in 0..24000 {
            let input =
                0.05 * (std::f64::consts::TAU * (*center as f64) * n as f64 / rate as f64).sin();
            let [out, right] = p.frame(&[input as f32, 0.]).unwrap();
            assert_eq!(right, 0);
            if n >= 12000 {
                power[0] += input * input;
                power[1] += (out as f64 / 32768.).powi(2);
            }
        }
        let expected = if matches!(index, 0 | 5) { 3. } else { 6. };
        assert!(
            (db((power[1] / power[0]).sqrt()) - expected).abs() < 0.08,
            "{center} Hz"
        );
    }
    let mut s = Settings::default();
    s.bands[5] = 1;
    assert!(Processor::new(s, 22050).is_err());
    s.gain = 25;
    assert!(Processor::new(s, 48000).is_err());
}

#[test]
fn stereo_dynamics_limit_transients_compress_sustained_level_and_recover() {
    let settings = Settings {
        limiter: true,
        compressor: true,
        threshold: -20,
        knee: 0,
        ratio: 4,
        ceiling: -6,
        release_ms: 50,
        ..Default::default()
    };
    let mut p = Processor::new(settings, 48000).unwrap();
    let peak = p.frame(&[1., 0.5]).unwrap();
    assert!(peak[0] <= 16424 && peak[0] > 16000);
    assert!((peak[0] - 2 * peak[1]).abs() <= 1);
    for _ in 0..24000 {
        p.frame(&[1., 0.5]).unwrap();
    }
    let steady = p.frame(&[1., 0.5]).unwrap();
    assert!((db(steady[0] as f64 / 32768.) + 15.).abs() < 0.02);
    for _ in 0..48000 {
        p.frame(&[0., 0.]).unwrap();
    }
    assert_eq!(p.frame(&[0.0625, 0.03125]).unwrap(), [2048, 1024]);
    assert_eq!(p.stats.clipped, 0);
    assert!(p.stats.reduction > 0.8);
}

pub(super) fn source(path: &Path) {
    let mut bytes = render::header(48000, 2, 4800 * 4);
    for n in 0..4800 {
        let sample = if n % 2 == 0 { 8192i16 } else { -8192i16 };
        bytes.extend_from_slice(&sample.to_le_bytes());
        bytes.extend_from_slice(&(sample / 2).to_le_bytes());
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn actual_wav_processing_persists_only_reviewed_new_files_and_rejects_path_injection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src = root.join("original.wav");
    source(&src);
    let before = fs::read(&src).unwrap();
    let progress = Work::default();
    let tmp = render::run(root, &src, Settings::default(), &progress).unwrap();
    let pending = tmp.applied.path(root).unwrap();
    assert_eq!(fs::read(&pending).unwrap(), before);
    assert_eq!(progress.millis.load(Ordering::Relaxed), 100);
    drop(tmp);
    assert!(!pending.exists());
    let effect = Settings {
        gain: -6,
        ..Default::default()
    };
    let ready = render::run(root, &src, effect, &progress).unwrap();
    assert_eq!((ready.rate, ready.channels, ready.millis), (48000, 2, 100));
    let data = serde_json::to_value(&ready.applied).unwrap();
    let applied: Applied = serde_json::from_value(data.clone()).unwrap();
    let result = applied.path(root).unwrap();
    ready.keep().unwrap();
    let bytes = fs::read(result).unwrap();
    assert_eq!(bytes.len(), before.len());
    assert_eq!(&bytes[..44], &before[..44]);
    assert_eq!(i16::from_le_bytes([bytes[44], bytes[45]]), 4106);
    assert_eq!(fs::read(&src).unwrap(), before);
    for file in [
        "../../private.wav",
        "C:\\outside.wav",
        "fx-abc.wav",
        "/tmp/test.wav",
    ] {
        let mut bad = data.clone();
        bad["file"] = serde_json::json!(file);
        let v: Applied = serde_json::from_value(bad).unwrap();
        assert!(v.path(root).is_err());
    }
}

#[test]
fn invalid_truncated_and_cancelled_jobs_never_publish_partial_results() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let src = root.join("source.wav");
    let progress = Work::default();
    let run = || render::run(root, &src, Settings::default(), &progress);
    fs::write(&src, b"invalid").unwrap();
    assert!(run().is_err());
    source(&src);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&src)
        .unwrap()
        .set_len(100)
        .unwrap();
    assert!(run().is_err());
    source(&src);
    progress.cancel();
    assert!(run().is_err());
    let folder = root.join(render::DIR);
    assert!(!folder.exists() || fs::read_dir(folder).unwrap().next().is_none());
}

#[test]
fn quantized_sample_peaks_respect_each_limiter_ceiling_and_report_unlimited_clips() {
    let mut s = Settings {
        gain: 24,
        ..Default::default()
    };
    let mut p = Processor::new(s, 48000).unwrap();
    assert_eq!(p.frame(&[-1., 0.5]).unwrap(), [i16::MIN, i16::MAX]);
    assert_eq!(p.stats.clipped, 2);
    s.limiter = true;
    for ceiling in -24..=0 {
        s.ceiling = ceiling;
        let mut p = Processor::new(s, 48000).unwrap();
        let frame = p.frame(&[-1., 1.]).unwrap();
        for sample in frame {
            let actual = db((sample as f64).abs() / 32768.);
            assert!(actual <= ceiling as f64 && actual >= ceiling as f64 - 0.01);
        }
        assert_eq!(p.stats.clipped, 0);
    }
}

#[test]
fn m4a_decoder_supplies_missing_track_channels_from_aac_specific_config() {
    use symphonia::core::codecs::{CODEC_TYPE_AAC, CodecParameters, DecoderOptions};
    for count in [1, 2] {
        // MPEG-4 AudioSpecificConfig for AAC-LC at 44100 Hz.
        let mut params = CodecParameters::new();
        params
            .for_codec(CODEC_TYPE_AAC)
            .with_sample_rate(44100)
            .with_extra_data(Box::new([0x12, count << 3]));
        assert!(params.channels.is_none());
        let decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .unwrap();
        assert_eq!(
            render::channels(&params, decoder.as_ref()).unwrap(),
            count as usize
        );
    }
}
