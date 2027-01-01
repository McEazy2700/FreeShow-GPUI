//! Windows' in-process synchronous AAC-LC transform. One instance per live
//! session, on the video worker's MTA. No file writer or microphone access.
use anyhow::{Context, Result, ensure};
use std::{mem::ManuallyDrop, ptr, slice};
use windows::Win32::{
    Media::MediaFoundation::*,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
};

const FRAMES: u64 = 1024;
const VALUES: usize = 2 * FRAMES as usize;
const MAX_PACKET: usize = 8192;

struct Foundation;
impl Drop for Foundation {
    fn drop(&mut self) {
        // SAFETY: paired with this thread's successful MFStartup.
        unsafe {
            let _ = MFShutdown();
        }
    }
}
pub(super) struct Frame {
    pub data: Vec<u8>,
    pub time: i64,
}
pub(super) struct Encoder {
    transform: IMFTransform,
    rate: u32,
    input: u64,
    emitted: u64,
    pending: [i16; VALUES],
    used: usize,
    input_alignment: u32,
    output: Option<IMFMediaBuffer>,
    // Declare last so the transform is released before MFShutdown.
    _mf: Foundation,
}

fn clock(n: u64, rate: u32) -> i64 {
    (n * 10_000_000 / u64::from(rate)) as i64
}

fn media(rate: u32, aac: bool) -> Result<IMFMediaType> {
    // SAFETY: constant attributes on a new media type in the worker's MTA.
    unsafe {
        let ty = MFCreateMediaType()?;
        ty.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        ty.SetGUID(
            &MF_MT_SUBTYPE,
            if aac {
                &MFAudioFormat_AAC
            } else {
                &MFAudioFormat_PCM
            },
        )?;
        ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        ty.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        ty.SetUINT32(
            &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
            if aac { 16_000 } else { rate * 4 },
        )?;
        if aac {
            ty.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?; // one raw access unit per sample
            ty.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
        } else {
            ty.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            ty.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        }
        Ok(ty)
    }
}

fn pcm_sample(
    values: &[i16; VALUES],
    time: i64,
    duration: i64,
    alignment: u32,
) -> Result<IMFSample> {
    let bytes = size_of_val(values) as u32;
    // SAFETY: Lock grants exclusive access until Unlock. The source array
    // is contiguous signed 16-bit little-endian stereo on Windows.
    unsafe {
        let buf = MFCreateAlignedMemoryBuffer(bytes, alignment)?;
        let mut p = ptr::null_mut();
        let mut capacity = 0;
        buf.Lock(&mut p, Some(&mut capacity), None)?;
        let valid = !p.is_null() && capacity >= bytes;
        if valid {
            ptr::copy_nonoverlapping(values.as_ptr().cast::<u8>(), p, bytes as usize);
        }
        buf.Unlock()?;
        ensure!(valid, "Invalid AAC input buffer");
        buf.SetCurrentLength(bytes)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buf)?;
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(duration)?;
        Ok(sample)
    }
}

fn packet(sample: &IMFSample) -> Result<Vec<u8>> {
    // SAFETY: the transform owns no writable reference during this copy.
    // Copy only initialized bytes and release the lock before returning.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let mut p = ptr::null_mut();
        let (mut size, mut actual) = (0, 0);
        buffer.Lock(&mut p, Some(&mut size), Some(&mut actual))?;
        let valid = !p.is_null() && actual <= size && (1..=MAX_PACKET).contains(&(actual as usize));
        let data = valid.then(|| slice::from_raw_parts(p, actual as usize).to_vec());
        buffer.Unlock()?;
        data.context("Invalid AAC output length")
    }
}

impl Encoder {
    pub(super) fn new(rate: u32) -> Result<Self> {
        ensure!(
            matches!(rate, 44_100 | 48_000),
            "Expected 44.1 or 48 kHz stereo PCM"
        );
        // SAFETY: the worker owns an MTA and all MF objects below. We use
        // the built-in AAC encoder directly and decline other transforms.
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let mf = Foundation;
            let transform: IMFTransform =
                CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER)
                    .context("Opening Windows AAC encoder")?;
            let pcm = media(rate, false)?;
            let aac = media(rate, true)?;
            transform
                .SetInputType(0, &pcm, 0)
                .context("Setting stereo PCM type")?;
            transform
                .SetOutputType(0, &aac, 0)
                .context("Setting AAC-LC output")?;
            let ty = transform.GetOutputCurrentType(0)?;
            ensure!(
                ty.GetGUID(&MF_MT_SUBTYPE)? == MFAudioFormat_AAC
                    && ty.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? == 2
                    && ty.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? == rate
                    && ty.GetUINT32(&MF_MT_AAC_PAYLOAD_TYPE).unwrap_or(0) == 0,
                "Unexpected AAC format"
            );
            let mut input = MFT_INPUT_STREAM_INFO::default();
            transform.GetInputStreamInfo(0, &mut input)?;
            ensure!(input.cbAlignment <= 4096, "Unsupported AAC input alignment");
            let input_alignment = input.cbAlignment.max(32).next_power_of_two() - 1;
            let info = transform.GetOutputStreamInfo(0)?;
            let output = if info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0 {
                None
            } else {
                ensure!(
                    info.cbSize <= 65536 && info.cbAlignment <= 4096,
                    "Unsupported AAC buffer size"
                );
                Some(MFCreateAlignedMemoryBuffer(
                    info.cbSize.max(MAX_PACKET as u32),
                    info.cbAlignment.max(32).next_power_of_two() - 1,
                )?)
            };
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                transform,
                rate,
                input: 0,
                emitted: 0,
                used: 0,
                pending: [0; VALUES],
                input_alignment,
                output,
                _mf: mf,
            })
        }
    }
    pub(super) fn write(&mut self, pcm: &[i16], start: i64, duration: i64) -> Result<Vec<Frame>> {
        ensure!(
            (2..=VALUES).contains(&pcm.len()) && pcm.len() % 2 == 0,
            "Invalid stereo PCM block"
        );
        let end = self.input + (pcm.len() / 2) as u64;
        ensure!(
            end <= u64::from(self.rate) * 43201
                && start == clock(self.input, self.rate)
                && duration == clock(end, self.rate) - start,
            "Non-contiguous AAC input clock"
        );
        let mut frames = Vec::new();
        let n = pcm.len().min(VALUES - self.used);
        self.pending[self.used..self.used + n].copy_from_slice(&pcm[..n]);
        self.used += n;
        if self.used == VALUES {
            let through = self.input + (n / 2) as u64;
            let time = clock(through - FRAMES, self.rate);
            let sample = pcm_sample(
                &self.pending,
                time,
                clock(through, self.rate) - time,
                self.input_alignment,
            )?;
            // SAFETY: user-owned sample references are retained through ProcessInput.
            unsafe {
                match self.transform.ProcessInput(0, &sample, 0) {
                    Err(e) if e.code() == MF_E_NOTACCEPTING => {
                        self.drain(&mut frames)?;
                        self.transform.ProcessInput(0, &sample, 0)?;
                    }
                    result => result?,
                }
            }
            self.drain(&mut frames)?;
            self.used = pcm.len() - n;
            self.pending[..self.used].copy_from_slice(&pcm[n..]);
        }
        self.input = end;
        Ok(frames)
    }
    fn drain(&mut self, frames: &mut Vec<Frame>) -> Result<()> {
        for _ in 0..12 {
            // SAFETY: one output for stream 0. Unwrap both returned COM
            // references on every HRESULT, including NEED_MORE_INPUT.
            unsafe {
                let sample = if let Some(buffer) = &self.output {
                    // Storage is reusable after copying the previous packet
                    // and releasing that output sample.
                    buffer.SetCurrentLength(0)?;
                    let s = MFCreateSample()?;
                    s.AddBuffer(buffer)?;
                    Some(s)
                } else {
                    None
                };
                let mut out = MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: ManuallyDrop::new(sample),
                    dwStatus: 0,
                    pEvents: ManuallyDrop::new(None),
                };
                let mut status = 0;
                let result =
                    self.transform
                        .ProcessOutput(0, slice::from_mut(&mut out), &mut status);
                let sample = ManuallyDrop::take(&mut out.pSample);
                let _events = ManuallyDrop::take(&mut out.pEvents);
                match result {
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    result => result.context("Reading encoded AAC")?,
                }
                if out.dwStatus & MFT_OUTPUT_DATA_BUFFER_NO_SAMPLE.0 as u32
                    == MFT_OUTPUT_DATA_BUFFER_NO_SAMPLE.0 as u32
                {
                    continue;
                }
                let data = packet(&sample.context("Missing AAC sample")?)?;
                // Use the exact access-unit clock. Windows may report a
                // negative initial PTS for encoder priming.
                let time = clock(self.emitted * FRAMES, self.rate);
                self.emitted += 1;
                frames.push(Frame { data, time });
            }
        }
        anyhow::bail!("Excess AAC output")
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        // SAFETY: live stop discards any encoder tail before MF shutdown.
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self
                .transform
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synthetic_stereo_aac() -> Result<()> {
        let _apt = super::super::capture::Apartment::new()?;
        assert!(Encoder::new(32_000).is_err());
        for rate in [44_100, 48_000] {
            let mut encoder = Encoder::new(rate)?;
            assert!(encoder.write(&[0], 0, 1).is_err());
            assert!(encoder.write(&[1, 2], 1, 1).is_err());
            let mut count = 0u64;
            let mut sent = 0u64;
            // Synthetic silence with isolated test impulses. No microphone,
            // files or active windows are needed to exercise the real MFT.
            for n in [319, 704, 777, 1024].into_iter().cycle().take(120) {
                let mut pcm = vec![0; n * 2];
                pcm[0] = 300;
                pcm[1] = -300;
                let t = clock(sent, rate);
                sent += n as u64;
                for frame in encoder.write(&pcm, t, clock(sent, rate) - t)? {
                    assert_eq!(frame.time, clock(count * FRAMES, rate));
                    assert!((2..=MAX_PACKET).contains(&frame.data.len()));
                    assert!(
                        !(frame.data[0] == 0xff && frame.data[1] & 0xf6 == 0xf0),
                        "Unexpected ADTS"
                    );
                    count += 1;
                }
            }
            assert!(
                count.abs_diff(sent / FRAMES) <= 8,
                "AAC encoder produced {count} access units for {sent} frames"
            );
        }
        Ok(())
    }
}
