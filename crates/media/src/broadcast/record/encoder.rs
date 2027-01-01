//! One H.264 track using the Windows Media Foundation sink writer. The caller
//! owns the worker's COM apartment, capture clock and private staging folder.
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

impl Encoder {
    pub(super) fn new(path: &Path, width: u32, height: u32, fps: u32) -> Result<Self> {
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
            let rate = (pixels * fps / 8).clamp(600_000, 30_000_000);
            output.SetUINT32(&MF_MT_AVG_BITRATE, rate)?;
            let stream = writer
                .AddStream(&output)
                .context("Adding the H.264 video track")?;
            let input = media_type(&MFVideoFormat_NV12, width, height, fps)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width)?;
            input.SetUINT32(&MF_MT_SAMPLE_SIZE, pixels * 3 / 2)?;
            input.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
            input.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            writer
                .SetInputMediaType(stream, &input, None)
                .context("Configuring the Windows H.264 encoder")?;
            writer.BeginWriting().context("Beginning MP4 recording")?;
            Ok(Self {
                writer,
                stream,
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

    pub(super) fn finish(self) -> Result<()> {
        // No asynchronous callback was registered. Finalize drains pending
        // frames and writes the MP4 index before the caller publishes the file.
        unsafe { self.writer.Finalize().context("Writing the MP4 index") }
    }
}

// Limited-range BT.709, fixed point with 14 fractional bits. NV12 is always
// top-down. Average chroma across all four opaque pixels before rounding to
// preserve colored text edges instead of sampling only the top-left pixel.
fn nv12(bgra: &[u8], width: usize, dst: &mut [MaybeUninit<u8>]) {
    let pixels = bgra.len() / 4;
    let (luma, chroma) = dst.split_at_mut(pixels);
    let stride = width * 4;
    for ((rows, y), uv) in bgra
        .chunks_exact(2 * stride)
        .zip(luma.chunks_exact_mut(2 * width))
        .zip(chroma.chunks_exact_mut(width))
    {
        let (top, bottom) = rows.split_at(stride);
        let (upper, lower) = y.split_at_mut(width);
        for (i, (a, b)) in top.chunks_exact(8).zip(bottom.chunks_exact(8)).enumerate() {
            let mut r = 0;
            let mut g = 0;
            let mut blue = 0;
            for (pair, out) in [(a, &mut *upper), (b, &mut *lower)] {
                for j in 0..2 {
                    let p = &pair[j * 4..];
                    let (bb, gg, rr) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
                    let value = (2991 * rr + 10064 * gg + 1016 * bb + 8192) >> 14;
                    out[2 * i + j].write((16 + value) as u8);
                    r += rr;
                    g += gg;
                    blue += bb;
                }
            }
            let cb = (-1649 * r - 5547 * g + 7196 * blue + 32768) >> 16;
            let cr = (7196 * r - 6536 * g - 660 * blue + 32768) >> 16;
            uv[2 * i].write((128 + cb) as u8);
            uv[2 * i + 1].write((128 + cr) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_down_bgra_becomes_limited_range_nv12() {
        let red = [0, 0, 255, 255];
        let green = [0, 255, 0, 255];
        let blue = [255, 0, 0, 255];
        let white = [255; 4];
        let black = [0, 0, 0, 255];
        let input = [
            red, red, blue, blue, red, red, blue, blue, red, green, white, black, blue, white,
            black, white,
        ]
        .concat();
        let mut output = [MaybeUninit::new(0xcc); 24];
        nv12(&input, 4, &mut output);
        // Even an unwritten slot is initialized to the sentinel above.
        let frame = output.map(|v| unsafe { v.assume_init() });
        assert_eq!(&frame[..8], &[63, 63, 32, 32, 63, 63, 32, 32]);
        assert_eq!(&frame[8..16], &[63, 173, 235, 16, 32, 235, 16, 235]);
        assert_eq!(&frame[16..], &[102, 240, 240, 118, 128, 128, 128, 128]);
    }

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
        println!("FREESHOW_H264_RECORDING_TEST=PASS");
        Ok(())
    }
}
