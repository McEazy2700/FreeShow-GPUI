//! H.264 and optional stereo AAC tracks using the Windows Media Foundation sink writer. The caller
//! owns the worker's COM apartment, capture clock and private staging folder.
use super::color::nv12;
use anyhow::{Context, Result, ensure};
use std::{mem::MaybeUninit, os::windows::ffi::OsStrExt, path::Path, ptr, slice};
use windows::{
    Win32::Media::MediaFoundation::*,
    core::{GUID, PCWSTR},
};

struct MediaFoundation;
impl Drop for MediaFoundation {
    fn drop(&mut self) {
        // Balance only our successful MFStartup, on the recording thread.
        unsafe {
            let _ = MFShutdown();
        }
    }
}

pub(super) struct Encoder {
    writer: IMFSinkWriter,
    stream: u32,
    sound: Option<u32>,
    width: usize,
    pixels: usize,
    next_time: i64,
    // Rust drops fields in declaration order. Release the writer before MF.
    _runtime: MediaFoundation,
}

fn media_type(format: &GUID, width: u32, height: u32, fps: u32) -> Result<IMFMediaType> {
    let pair = |a: u32, b: u32| (u64::from(a) << 32) | u64::from(b);
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media.SetGUID(&MF_MT_SUBTYPE, format)?;
        media.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        media.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
        media.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
        media.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        media.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        media.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        media.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        media.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        Ok(media)
    }
}

fn audio_type(rate: u32, compressed: bool) -> Result<IMFMediaType> {
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        media.SetGUID(
            &MF_MT_SUBTYPE,
            if compressed {
                &MFAudioFormat_AAC
            } else {
                &MFAudioFormat_PCM
            },
        )?;
        media.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        media.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        media.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        media.SetUINT32(
            &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
            if compressed { 16_000 } else { rate * 4 },
        )?;
        if compressed {
            media.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            media.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
        } else {
            media.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            media.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        }
        Ok(media)
    }
}

impl Encoder {
    #[cfg(test)]
    pub(super) fn new(path: &Path, width: u32, height: u32, fps: u32) -> Result<Self> {
        Self::with_audio(path, width, height, fps, None)
    }
    pub(super) fn with_audio(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        rate: Option<u32>,
    ) -> Result<Self> {
        ensure!(
            (64..=4096).contains(&width)
                && (64..=2160).contains(&height)
                && (width | height) & 1 == 0,
            "H.264 needs even dimensions between 64 × 64 and 4096 × 2160"
        );
        ensure!(
            matches!(fps, 15 | 25 | 30),
            "Unsupported recording frame rate"
        );
        let mut name: Vec<_> = path.as_os_str().encode_wide().collect();
        ensure!(!name.contains(&0), "Invalid MP4 filename");
        name.push(0);
        let pixels = width * height;
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL).context("Starting Windows Media Foundation")?;
            let runtime = MediaFoundation;
            // Use MF's exclusive creation mode, including for temporary files.
            let file = MFCreateFile(
                MF_ACCESSMODE_READWRITE,
                MF_OPENMODE_FAIL_IF_EXIST,
                MF_FILEFLAGS_NONE,
                PCWSTR(name.as_ptr()),
            )
            .context("Creating a new MP4 file")?;
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1)?;
            let attributes = attributes.context("Creating MP4 settings")?;
            attributes.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let writer = MFCreateSinkWriterFromURL(PCWSTR::null(), &file, &attributes)
                .context("Opening the Windows MP4 sink")?;
            let output = media_type(&MFVideoFormat_H264, width, height, fps)?;
            let bitrate = (pixels * fps / 8).clamp(600_000, 30_000_000);
            output.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            let stream = writer
                .AddStream(&output)
                .context("Adding the H.264 video track")?;
            let sound = rate
                .map(|rate| -> Result<_> {
                    ensure!(
                        matches!(rate, 44_100 | 48_000),
                        "Unsupported AAC sample rate"
                    );
                    let output = audio_type(rate, true)?;
                    let stream = writer
                        .AddStream(&output)
                        .context("Adding the stereo AAC track")?;
                    Ok(stream)
                })
                .transpose()?;
            let input = media_type(&MFVideoFormat_NV12, width, height, fps)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width)?;
            input.SetUINT32(&MF_MT_SAMPLE_SIZE, pixels * 3 / 2)?;
            input.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
            input.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            writer
                .SetInputMediaType(stream, &input, None)
                .context("Configuring the Windows H.264 encoder")?;
            if let (Some(stream), Some(rate)) = (sound, rate) {
                let input = audio_type(rate, false)?;
                writer
                    .SetInputMediaType(stream, &input, None)
                    .context("Configuring the Windows AAC encoder")?;
            }
            writer.BeginWriting().context("Beginning MP4 recording")?;
            Ok(Self {
                writer,
                stream,
                sound,
                width: width as usize,
                pixels: pixels as usize,
                next_time: 0,
                _runtime: runtime,
            })
        }
    }

    pub(super) fn write(
        &mut self,
        bgra: &[u8],
        time_100ns: i64,
        duration_100ns: i64,
    ) -> Result<()> {
        ensure!(bgra.len() == self.pixels * 4, "Unexpected BGRA frame size");
        ensure!(
            time_100ns >= self.next_time && duration_100ns > 0,
            "Invalid MP4 frame timing"
        );
        let end = time_100ns
            .checked_add(duration_100ns)
            .context("MP4 time overflow")?;
        let bytes = (self.pixels * 3 / 2) as u32;
        unsafe {
            // Write directly into the sample's memory. WriteSample may keep a
            // reference after it returns, so a later frame cannot reuse it.
            let buffer = MFCreateMemoryBuffer(bytes)?;
            let mut dst = ptr::null_mut();
            let mut capacity = 0;
            buffer.Lock(&mut dst, Some(&mut capacity), None)?;
            let valid = !dst.is_null() && capacity >= bytes;
            if valid {
                // Lock grants exclusive access until Unlock. No assumption is
                // made about initialization of the returned storage.
                let plane =
                    slice::from_raw_parts_mut(dst.cast::<MaybeUninit<u8>>(), bytes as usize);
                nv12(bgra, self.width, plane);
            }
            buffer.Unlock()?;
            ensure!(valid, "Windows returned an invalid video buffer");
            buffer.SetCurrentLength(bytes)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time_100ns)?;
            sample.SetSampleDuration(duration_100ns)?;
            self.writer
                .WriteSample(self.stream, &sample)
                .context("Encoding an MP4 video frame")?;
        }
        self.next_time = end;
        Ok(())
    }

    pub(super) fn audio(&self, pcm: &[i16], time: i64, duration: i64) -> Result<()> {
        let id = self.sound.context("No MP4 audio stream")?;
        ensure!(
            time >= 0 && duration > 0 && (2..=2048).contains(&pcm.len()) && pcm.len() % 2 == 0,
            "Invalid PCM block"
        );
        let bytes = std::mem::size_of_val(pcm) as u32;
        unsafe {
            let buffer = MFCreateMemoryBuffer(bytes)?;
            let mut dst = ptr::null_mut();
            let mut capacity = 0;
            buffer.Lock(&mut dst, Some(&mut capacity), None)?;
            let valid = !dst.is_null() && capacity >= bytes;
            if valid {
                // Windows PCM is little-endian, interleaved signed 16-bit.
                ptr::copy_nonoverlapping(pcm.as_ptr().cast::<u8>(), dst, bytes as usize);
            }
            buffer.Unlock()?;
            ensure!(valid, "Invalid media audio buffer");
            buffer.SetCurrentLength(bytes)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time)?;
            sample.SetSampleDuration(duration)?;
            self.writer
                .WriteSample(id, &sample)
                .context("Encoding MP4 audio")?;
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Result<()> {
        // No asynchronous callback was registered. Finalize drains pending
        // frames and writes the MP4 index before the caller publishes the file.
        unsafe { self.writer.Finalize().context("Writing the MP4 index") }
    }
}

#[cfg(test)]
#[path = "verify.rs"]
mod verify;
#[cfg(test)]
mod tests {
    use super::*;

    // Inspect the container structure, never just matching four-byte strings
    // which might occur by chance in compressed video data.
    fn atoms(mut bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
        std::iter::from_fn(move || {
            if bytes.is_empty() {
                return None;
            }
            let kind = bytes[4..8].try_into().unwrap();
            let (header, len) = match u32::from_be_bytes(bytes[..4].try_into().unwrap()) {
                0 => (8, bytes.len()),
                1 => (
                    16,
                    usize::try_from(u64::from_be_bytes(bytes[8..16].try_into().unwrap())).unwrap(),
                ),
                n => (8, n as usize),
            };
            assert!((header..=bytes.len()).contains(&len));
            let (atom, rest) = bytes.split_at(len);
            bytes = rest;
            Some((kind, &atom[header..]))
        })
    }

    fn atom<'a>(bytes: &'a [u8], key: &[u8; 4]) -> &'a [u8] {
        atoms(bytes)
            .find(|(kind, _)| kind == key)
            .unwrap_or_else(|| panic!("Missing MP4 box {}", String::from_utf8_lossy(key)))
            .1
    }

    fn inspect(mp4: &[u8], width: u16, height: u16, frames: u32) {
        assert!(atom(mp4, b"ftyp").len() >= 8);
        assert!(!atom(mp4, b"mdat").is_empty());
        let movie = atom(mp4, b"moov");
        assert_eq!(atoms(movie).filter(|(kind, _)| kind == b"trak").count(), 1);
        let media = atom(atom(movie, b"trak"), b"mdia");
        assert_eq!(&atom(media, b"hdlr")[8..12], b"vide");
        let samples = atom(atom(media, b"minf"), b"stbl");
        let sizes = atom(samples, b"stsz");
        assert_eq!(u32::from_be_bytes(sizes[8..12].try_into().unwrap()), frames);
        let descriptions = atom(samples, b"stsd");
        let avc = atom(&descriptions[8..], b"avc1");
        assert_eq!(u16::from_be_bytes(avc[24..26].try_into().unwrap()), width);
        assert_eq!(u16::from_be_bytes(avc[26..28].try_into().unwrap()), height);
        let config = atom(&avc[78..], b"avcC");
        assert!(config.len() > 7 && config[0] == 1);
    }

    #[test]
    fn synthetic_h264_mp4() -> Result<()> {
        use crate::broadcast::capture::Apartment;
        let _com = Apartment::new()?;
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("Pattern 01.mp4");
        let (width, height, frames) = (320, 192, 20);
        assert!(Encoder::new(&path, width + 1, height, 25).is_err());
        assert!(!path.exists());
        let mut encoder = Encoder::new(&path, width, height, 25)?;
        let mut pixels = vec![0; (width * height * 4) as usize];
        assert!(encoder.write(&pixels[1..], 0, 400_000).is_err());
        assert!(encoder.write(&pixels, 0, 0).is_err());
        for tick in 0..frames {
            for (i, pixel) in pixels.chunks_exact_mut(4).enumerate() {
                let x = i as u32 % width;
                let y = i as u32 / width;
                let bgra = if (tick * 14..tick * 14 + 32).contains(&x) && (14..90).contains(&y) {
                    [0, 190, 255, 255]
                } else if y >= height / 2 {
                    [188, 72, 32, 255]
                } else {
                    [64, 39, 18, 255]
                };
                pixel.copy_from_slice(&bgra);
            }
            let (pts, duration) = super::super::timing(tick as u64, 25);
            encoder.write(&pixels, pts, duration)?;
            if tick == 0 {
                assert!(encoder.write(&pixels, pts, duration).is_err());
            }
        }
        encoder.finish()?;
        let movie = std::fs::read(&path)?;
        inspect(&movie, width as u16, height as u16, frames);
        assert!(Encoder::new(&path, width, height, 25).is_err());
        assert_eq!(
            std::fs::read(path)?,
            movie,
            "Existing recording overwritten"
        );
        for rate in [44_100, 48_000] {
            super::verify::verify(&folder.path().join(format!("Audio {rate}.mp4")), rate)?;
        }
        println!("FREESHOW_H264_RECORDING_TEST=PASS");
        Ok(())
    }
}
