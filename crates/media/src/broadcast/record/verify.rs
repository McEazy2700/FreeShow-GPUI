//! Independent Windows decode of a synthetic click train followed by silence.
use super::*;

pub(super) fn verify(path: &Path, rate: u32) -> Result<()> {
    let mut encoder = Encoder::with_audio(path, 320, 192, 25, Some(rate))?;
    let pixels = vec![128u8; 320 * 192 * 4];
    let (tap, mut track) = super::super::audio::channel(rate)?;
    let origin = std::time::Instant::now();
    for i in 0..25 {
        let (t, d) = super::super::timing(i, 25);
        encoder.write(&pixels, t, d)?;
        let start = i * rate as u64 / 25;
        let mut pcm = vec![0i16; rate as usize / 25];
        if i < 12 {
            for (j, v) in pcm.iter_mut().enumerate() {
                let n = (j as u64 + start) % 96;
                if n < 12 {
                    *v = if n < 6 { 16000 } else { -16000 };
                }
            }
        }
        for (j, chunk) in pcm.chunks(256).enumerate() {
            let instant = origin
                + std::time::Duration::from_nanos(
                    (start + j as u64 * 256) * 1_000_000_000 / rate as u64,
                );
            assert!(tap.feed(instant, 1, chunk));
        }
        track.write_until(origin, t + d, |p, at, span| encoder.audio(p, at, span))?;
    }
    encoder.finish()?;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut pcm = vec![];
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let _runtime = MediaFoundation;
        let reader = MFCreateSourceReaderFromURL(PCWSTR(name.as_ptr()), None)?;
        let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let encoded = reader.GetCurrentMediaType(audio)?;
        assert_eq!(encoded.GetGUID(&MF_MT_SUBTYPE)?, MFAudioFormat_AAC);
        assert_eq!(encoded.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?, rate);
        reader.SetCurrentMediaType(audio, None, &audio_type(rate, false)?)?;
        let output = reader.GetCurrentMediaType(audio)?;
        assert_eq!(output.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?, 2);
        assert_eq!(output.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE)?, 16);
        let mut done = false;
        for _ in 0..128 {
            let mut flags = 0;
            let mut sample = None;
            reader.ReadSample(audio, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(s) = sample {
                let buffer = s.ConvertToContiguousBuffer()?;
                let mut len = 0;
                let mut ptr = ptr::null_mut();
                buffer.Lock(&mut ptr, None, Some(&mut len))?;
                if !ptr.is_null() && len > 0 && len <= 65536 {
                    let bytes = slice::from_raw_parts(ptr, len as usize);
                    pcm.extend(
                        bytes
                            .chunks_exact(4)
                            .map(|p| i16::from_le_bytes([p[0], p[1]]).unsigned_abs() as u64),
                    );
                }
                buffer.Unlock()?;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                done = true;
                break;
            }
        }
        assert!(done);
    }
    let frames = rate as usize;
    assert!(
        frames.abs_diff(pcm.len()) <= 4096,
        "AAC duration, {} samples at {rate}",
        pcm.len()
    );
    let level = |from, to| pcm[from..to].iter().sum::<u64>() / (to - from) as u64;
    let click = level(frames / 10, frames * 4 / 10);
    let silence = level(frames * 7 / 10, frames * 9 / 10);
    assert!(
        click > 250 && silence < 50,
        "Unexpected sound levels {click}, {silence}"
    );
    println!(
        "FREESHOW_AAC_TEST=PASS rate {rate} decoded {} frames, click {click}, silence {silence}",
        pcm.len()
    );
    Ok(())
}
