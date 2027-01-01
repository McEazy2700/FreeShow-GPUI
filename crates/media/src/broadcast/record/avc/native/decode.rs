//! CPU-only round trip of our moving synthetic bar. The decoder receives
//! complete Annex B frames directly, with no file, device or network source.
use super::*;

struct Output {
    stride: usize,
    storage: Option<IMFMediaBuffer>,
}
impl Output {
    fn negotiate(decoder: &IMFTransform) -> Result<Self> {
        unsafe {
            for i in 0..32 {
                let ty = decoder.GetOutputAvailableType(0, i)?;
                if ty.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12 {
                    continue;
                }
                decoder.SetOutputType(0, &ty, 0)?;
                let actual = decoder.GetOutputCurrentType(0)?;
                let stride = actual.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(320) as usize;
                ensure!((320..=4096).contains(&stride), "Invalid decoded stride");
                let info = decoder.GetOutputStreamInfo(0)?;
                let storage = if info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 == 0 {
                    let size = info.cbSize.max((stride * 192 * 3 / 2) as u32);
                    ensure!(size as usize <= LIMIT, "Oversized decoder buffer");
                    Some(MFCreateAlignedMemoryBuffer(
                        size,
                        alignment(info.cbAlignment)?,
                    )?)
                } else {
                    None
                };
                return Ok(Self { stride, storage });
            }
            anyhow::bail!("Windows decoder did not expose NV12")
        }
    }
    fn receive(&mut self, decoder: &IMFTransform, count: &mut usize) -> Result<()> {
        for _ in 0..100 {
            match pull(decoder, self.storage.as_ref())? {
                Step::NeedInput => return Ok(()),
                Step::Changed => *self = Self::negotiate(decoder)?,
                Step::NoSample => continue,
                Step::Sample(sample) => {
                    self.check(&sample, *count)?;
                    *count += 1;
                }
            }
        }
        anyhow::bail!("Decoder kept producing data without input")
    }
    fn check(&self, sample: &IMFSample, index: usize) -> Result<()> {
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut ptr = ptr::null_mut();
            let (mut cap, mut len) = (0, 0);
            buffer.Lock(&mut ptr, Some(&mut cap), Some(&mut len))?;
            let _guard = Locked(&buffer);
            ensure!(
                !ptr.is_null() && len <= cap && len as usize >= 192 * self.stride,
                "Short decoded picture"
            );
            let luma = slice::from_raw_parts(ptr, 192 * self.stride);
            let left = index * 9 % 276;
            for y in [48, 80, 120] {
                let row = &luma[y * self.stride..y * self.stride + 320];
                let mut lit = row
                    .iter()
                    .enumerate()
                    .filter_map(|(x, &v)| (v >= 150).then_some(x));
                let start = lit.next().context("Decoded bar missing")?;
                let end = lit.last().context("Decoded bar too narrow")?;
                ensure!(
                    start.abs_diff(left) <= 3 && end.abs_diff(left + 43) <= 3,
                    "Frame {index}, row {y}: expected bar at {left}, got {start}..{end}"
                );
                ensure!(
                    row[left + 12..left + 32].iter().all(|&v| v >= 160),
                    "Decoded bar contains a gap"
                );
            }
            // Top and bottom backgrounds have different luma values. Verify
            // orientation independently from the moving feature.
            for (y, level) in [(12, 40u8), (164, 76u8)] {
                let row = &luma[y * self.stride..y * self.stride + 320];
                let mean = row.iter().map(|v| usize::from(*v)).sum::<usize>() / 320;
                ensure!(
                    mean.abs_diff(level as usize) < 16,
                    "Frame {index} background at {y} was {mean}"
                );
            }
        }
        Ok(())
    }
}

#[test]
fn synthetic_avc_round_trip() -> Result<()> {
    let _com = crate::broadcast::capture::Apartment::new()?;
    let frames = super::super::tests::synthetic_frames()?;
    let mut count = 0;
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let _mf = Foundation;
        let decoder: IMFTransform =
            CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)
                .context("Opening the Windows H.264 software decoder")?;
        let input = media(&MFVideoFormat_H264, 320, 192, 25)?;
        decoder
            .SetInputType(0, &input, 0)
            .context("Configuring synthetic AVC decoder")?;
        let mut output = Output::negotiate(&decoder)?;
        let mut info = MFT_INPUT_STREAM_INFO::default();
        decoder.GetInputStreamInfo(0, &mut info)?;
        let mask = alignment(info.cbAlignment)?;
        decoder.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        decoder.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        for frame in &frames {
            let sample = sample_from(&frame.data, frame.time, 400_000, mask)?;
            match decoder.ProcessInput(0, &sample, 0) {
                Err(e) if e.code() == MF_E_NOTACCEPTING => {
                    output.receive(&decoder, &mut count)?;
                    decoder.ProcessInput(0, &sample, 0)?;
                }
                r => r?,
            }
            output.receive(&decoder, &mut count)?;
        }
        decoder.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
        decoder.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        output.receive(&decoder, &mut count)?;
        decoder.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0)?;
    }
    assert_eq!(count, frames.len());
    println!("FREESHOW_AVC_DECODE=PASS checked={count}");
    Ok(())
}
