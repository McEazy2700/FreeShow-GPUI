use super::{Frame, LIMIT, MAX_PARAMETER, Parameters, validate};
use anyhow::{Context, Result, ensure};
use std::{collections::VecDeque, mem::ManuallyDrop, ptr, slice};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Variant::VARIANT,
        },
    },
    core::{GUID, Interface},
};

const MAX_DELAY: usize = 16;

struct Foundation;
impl Drop for Foundation {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
        }
    }
}
struct Locked<'a>(&'a IMFMediaBuffer);
impl Drop for Locked<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Unlock();
        }
    }
}

pub struct Encoder {
    mft: IMFTransform,
    output: Option<IMFMediaBuffer>,
    bytes: usize,
    align: u32,
    parameters: Parameters,
    pending: VecDeque<i64>,
    last: Option<i64>,
    // Drops after all Media Foundation objects.
    _runtime: Foundation,
}

fn media(format: &GUID, w: u32, h: u32, fps: u32) -> Result<IMFMediaType> {
    let pair = |x: u32, y: u32| (u64::from(x) << 32) | u64::from(y);
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, format)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        Ok(t)
    }
}

fn alignment(n: u32) -> Result<u32> {
    ensure!(n <= 4096, "Unsupported encoder buffer alignment");
    // MFCreateAlignedMemoryBuffer expects a mask, even for an MFT reporting
    // an alignment in bytes. Over-align short buffers for the software codec.
    Ok(n.max(32).next_power_of_two() - 1)
}

impl Encoder {
    /// Create on the caller's MTA. Bitrate is in bits/s. No hardware discovery.
    pub fn new(width: u32, height: u32, fps: u32, bitrate: u32) -> Result<Self> {
        let bytes = validate(width, height, fps, bitrate)?;
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL).context("Starting Media Foundation for AVC")?;
            let runtime = Foundation;
            // Direct activation selects Microsoft's synchronous software MFT.
            let mft: IMFTransform =
                CoCreateInstance(&CLSID_MSH264EncoderMFT, None, CLSCTX_INPROC_SERVER)
                    .context("Opening the Windows H.264 software encoder")?;
            let codec: ICodecAPI = mft.cast()?;
            let set = |id: &GUID, v: VARIANT| codec.SetValue(id, &v);
            set(
                &CODECAPI_AVEncCommonRateControlMode,
                VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32),
            )
            .context("Setting H.264 rate control")?;
            set(&CODECAPI_AVLowLatencyMode, VARIANT::from(true))
                .context("Setting H.264 low latency")?;
            set(&CODECAPI_AVEncMPVGOPSize, VARIANT::from(2 * fps))
                .context("Setting H.264 keyframe interval")?;
            // Some Windows versions do not expose these additional hints.
            // Baseline profile itself forbids B slices and sample reordering.
            let _ = set(&CODECAPI_AVEncMPVDefaultBPictureCount, VARIANT::from(0u32));
            let _ = set(&CODECAPI_AVEncCommonRealTime, VARIANT::from(true));
            let _ = set(&CODECAPI_AVEncCommonQualityVsSpeed, VARIANT::from(30u32));

            // The built-in encoder requires compressed output before NV12 input.
            let out = media(&MFVideoFormat_H264, width, height, fps)?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            mft.SetOutputType(0, &out, 0)
                .context("Negotiating H.264 Baseline output")?;
            let input = media(&MFVideoFormat_NV12, width, height, fps)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width)?;
            input.SetUINT32(&MF_MT_SAMPLE_SIZE, bytes as u32)?;
            input.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
            input.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            mft.SetInputType(0, &input, 0)
                .context("Negotiating NV12 input")?;
            let mut info = MFT_INPUT_STREAM_INFO::default();
            mft.GetInputStreamInfo(0, &mut info)?;
            let align = alignment(info.cbAlignment)?;
            let info = mft.GetOutputStreamInfo(0)?;
            let output = if info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 == 0 {
                let capacity = info.cbSize.max(bytes as u32).max(256 * 1024);
                ensure!(capacity <= LIMIT as u32, "AVC output buffer too large");
                Some(MFCreateAlignedMemoryBuffer(
                    capacity,
                    alignment(info.cbAlignment)?,
                )?)
            } else {
                None
            };
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                mft,
                output,
                bytes,
                align,
                parameters: Parameters::default(),
                pending: VecDeque::new(),
                last: None,
                _runtime: runtime,
            })
        }
    }

    /// Submit one complete NV12 sample. A call can return no packets if the
    /// software transform is buffering. Treat transform errors as terminal.
    pub fn write(
        &mut self,
        nv12: &[u8],
        timestamp_100ns: i64,
        duration_100ns: i64,
    ) -> Result<Vec<Frame>> {
        ensure!(nv12.len() == self.bytes, "Incorrect NV12 buffer length");
        let time = timestamp_100ns;
        ensure!(
            time >= 0
                && duration_100ns > 0
                && time.checked_add(duration_100ns).is_some()
                && self.last.is_none_or(|previous| time > previous),
            "Incorrect AVC frame timestamp"
        );
        let mut frames = Vec::new();
        unsafe {
            let sample = sample_from(nv12, time, duration_100ns, self.align)?;
            match self.mft.ProcessInput(0, &sample, 0) {
                Err(e) if e.code() == MF_E_NOTACCEPTING => {
                    self.receive(&mut frames)?;
                    self.mft
                        .ProcessInput(0, &sample, 0)
                        .context("AVC encoder backpressure")?;
                }
                r => r.context("Submitting NV12 to the AVC encoder")?,
            }
        }
        self.last = Some(time);
        self.pending.push_back(time);
        self.receive(&mut frames)?;
        ensure!(
            self.pending.len() <= MAX_DELAY,
            "AVC encoder exceeded real-time delay limit"
        );
        Ok(frames)
    }

    /// Drain any buffered pictures during a graceful shutdown.
    pub fn finish(mut self) -> Result<Vec<Frame>> {
        unsafe {
            self.mft
                .ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
            self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        }
        let mut frames = Vec::new();
        self.receive(&mut frames)?;
        ensure!(self.pending.is_empty(), "Windows dropped AVC input samples");
        Ok(frames)
    }

    fn receive(&mut self, frames: &mut Vec<Frame>) -> Result<()> {
        for _ in 0..(MAX_DELAY + 2) * 2 {
            let sample = match pull(&self.mft, self.output.as_ref())? {
                Step::NeedInput => return Ok(()),
                Step::NoSample => continue,
                Step::Changed => anyhow::bail!("Windows changed the fixed H.264 output type"),
                Step::Sample(sample) => sample,
            };
            if !self.parameters.ready() {
                self.headers()?
            }
            let Some(data) = self.data(&sample)? else {
                continue;
            };
            let time = self.pending.pop_front().context("Unexpected H.264 frame")?;
            if let Ok(actual) = unsafe { sample.GetSampleTime() } {
                ensure!(time == actual, "Windows reordered an AVC frame");
            }
            frames.push(Frame { data, time });
        }
        anyhow::bail!("AVC transform did not consume its output")
    }
    fn headers(&mut self) -> Result<()> {
        unsafe {
            let out = self.mft.GetOutputCurrentType(0)?;
            // Some versions only supply SPS/PPS in-band on the first IDR.
            if let Ok(n) = out.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) {
                ensure!(
                    n as usize <= 2 * MAX_PARAMETER + 16,
                    "Excessive AVC sequence header"
                );
                if n != 0 {
                    let mut header = vec![0; n as usize];
                    out.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut header, None)?;
                    self.parameters.header(&header)?;
                }
            }
        }
        Ok(())
    }
    fn data(&mut self, sample: &IMFSample) -> Result<Option<Vec<u8>>> {
        unsafe {
            ensure!(
                sample.GetTotalLength()? as usize <= LIMIT,
                "Excessive encoded packet"
            );
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut data = ptr::null_mut();
            let (mut cap, mut len) = (0, 0);
            buffer.Lock(&mut data, Some(&mut cap), Some(&mut len))?;
            let _locked = Locked(&buffer);
            ensure!(
                !data.is_null() && len <= cap && len as usize <= LIMIT,
                "Invalid H.264 buffer"
            );
            self.parameters
                .frame(slice::from_raw_parts(data, len as usize))
        }
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
        }
    }
}

fn sample_from(bytes: &[u8], time: i64, duration_100ns: i64, align: u32) -> Result<IMFSample> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= LIMIT,
        "Invalid video sample size"
    );
    // SAFETY: the memory buffer is new, exclusively locked and checked
    // against the byte count before copying this complete sample.
    unsafe {
        let sample = MFCreateSample()?;
        let buffer = MFCreateAlignedMemoryBuffer(bytes.len() as u32, align)?;
        {
            let mut dest = ptr::null_mut();
            let mut cap = 0;
            buffer.Lock(&mut dest, Some(&mut cap), None)?;
            let _locked = Locked(&buffer);
            ensure!(
                !dest.is_null() && bytes.len() <= cap as usize,
                "Short video input sample"
            );
            ptr::copy_nonoverlapping(bytes.as_ptr(), dest, bytes.len());
        }
        buffer.SetCurrentLength(bytes.len() as u32)?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(duration_100ns)?;
        Ok(sample)
    }
}

enum Step {
    Sample(IMFSample),
    NeedInput,
    Changed,
    NoSample,
}
fn pull(mft: &IMFTransform, storage: Option<&IMFMediaBuffer>) -> Result<Step> {
    unsafe {
        let sample = if let Some(buffer) = storage {
            // Reuse our compressed sample storage only after the previous
            // packet has been read and its sample object released.
            buffer.SetCurrentLength(0)?;
            let s = MFCreateSample()?;
            s.AddBuffer(buffer)?;
            Some(s)
        } else {
            None
        };
        let mut out = MFT_OUTPUT_DATA_BUFFER {
            pSample: ManuallyDrop::new(sample),
            ..Default::default()
        };
        let mut flags = 0;
        let result = mft.ProcessOutput(0, slice::from_mut(&mut out), &mut flags);
        // The generated struct has two ManuallyDrop COM fields. Release
        // both on success, failure and NEED_MORE_INPUT.
        let sample = ManuallyDrop::into_inner(out.pSample);
        drop(ManuallyDrop::into_inner(out.pEvents));
        match result {
            Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(Step::NeedInput),
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => Ok(Step::Changed),
            Err(e) => Err(e).context("Reading Windows H.264 output"),
            Ok(()) if out.dwStatus & 0x300 == MFT_OUTPUT_DATA_BUFFER_NO_SAMPLE.0 as u32 => {
                Ok(Step::NoSample)
            }
            Ok(()) => Ok(Step::Sample(sample.context("Missing AVC sample")?)),
        }
    }
}

#[cfg(test)]
mod decode;
