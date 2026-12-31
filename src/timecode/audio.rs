//! CPAL access stays inside the timecode panel. No PCM leaves the callback.
//! Capture and transmission are limited to channel 1 of the selected device.
use super::{
    ltc::{Generator, Reader},
    protocol::{Packet, Rate},
};
use anyhow::{Context, Result, ensure};
use cpal::{
    FromSample, SampleFormat, SizedSample, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use freeshow_controls::Device;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::SyncSender,
    },
    time::Instant,
};

fn devices(send: bool) -> Result<Vec<cpal::Device>> {
    let host = cpal::default_host();
    Ok(if send {
        host.output_devices()?.collect()
    } else {
        host.input_devices()?.collect()
    })
}
pub(super) fn discover(send: bool) -> Result<Vec<Device>> {
    Ok(devices(send)?
        .into_iter()
        .enumerate()
        .filter_map(|(n, d)| {
            Some(Device {
                id: n.to_string(),
                name: d.name().ok()?,
            })
        })
        .collect())
}
fn selected(d: &Device, send: bool) -> Result<(cpal::Device, cpal::SupportedStreamConfig)> {
    let device = devices(send)?
        .into_iter()
        .nth(d.id.parse()?)
        .filter(|p| p.name().ok().as_ref() == Some(&d.name))
        .context("Audio device disconnected. Scan again.")?;
    let config = if send {
        device.default_output_config()?
    } else {
        device.default_input_config()?
    };
    ensure!(
        (32000..=192000).contains(&config.sample_rate().0) && config.channels() > 0,
        "Choose a 32–192 kHz audio device"
    );
    Ok((device, config))
}
macro_rules! dispatch {
    ($format:expr,$func:ident,$($args:expr),+) => {
        match $format {
            SampleFormat::F32=>$func::<f32>($($args),+),
            SampleFormat::F64=>$func::<f64>($($args),+),
            SampleFormat::I16=>$func::<i16>($($args),+),
            SampleFormat::I32=>$func::<i32>($($args),+),
            SampleFormat::U16=>$func::<u16>($($args),+),
            SampleFormat::U8=>$func::<u8>($($args),+),
            _=>anyhow::bail!("Unsupported audio format. Choose a float or 16-bit device"),
        }
    };
}
pub(super) fn listen(
    d: &Device,
    rate: Rate,
    tx: SyncSender<(Instant, Packet)>,
    error: Arc<AtomicBool>,
) -> Result<cpal::Stream> {
    let (device, config) = selected(d, false)?;
    let stream = dispatch!(
        config.sample_format(),
        input,
        &device,
        &config.config(),
        rate,
        tx,
        error
    )?;
    stream.play()?;
    Ok(stream)
}
fn input<T: SizedSample>(
    device: &cpal::Device,
    config: &StreamConfig,
    rate: Rate,
    tx: SyncSender<(Instant, Packet)>,
    error: Arc<AtomicBool>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let mut decoder = Reader::new(rate, config.sample_rate.0);
    let overflow = error.clone();
    Ok(device.build_input_stream(
        config,
        move |input: &[T], _| {
            for frame in input.chunks_exact(channels) {
                if let Some(message) = decoder.feed(frame[0].to_sample::<f32>())
                    && tx.try_send((Instant::now(), message)).is_err()
                {
                    overflow.store(true, Ordering::Release);
                }
            }
        },
        move |_| error.store(true, Ordering::Release),
        None,
    )?)
}

#[derive(Default)]
struct Control {
    pending: AtomicU64,
    failed: AtomicBool,
}
pub(super) struct Writer {
    _stream: cpal::Stream,
    control: Arc<Control>,
}
impl Writer {
    pub fn open(d: &Device, rate: Rate) -> Result<Self> {
        let (device, config) = selected(d, true)?;
        let control = Arc::new(Control::default());
        let stream = dispatch!(
            config.sample_format(),
            output,
            &device,
            &config.config(),
            rate,
            control.clone()
        )?;
        stream.play()?;
        Ok(Self {
            _stream: stream,
            control,
        })
    }
    pub fn set(&self, pos: Option<u64>) -> Result<()> {
        ensure!(
            !self.control.failed.load(Ordering::Acquire),
            "LTC audio output disconnected"
        );
        // 0 means no update, 1 means pause, other values are positions.
        self.control
            .pending
            .store(pos.map_or(1, |ms| ms + 2), Ordering::Release);
        Ok(())
    }
}
fn output<T: SizedSample + FromSample<f32> + 'static>(
    device: &cpal::Device,
    config: &StreamConfig,
    rate: Rate,
    control: Arc<Control>,
) -> Result<cpal::Stream> {
    let channels = config.channels as usize;
    let sample_rate = config.sample_rate.0;
    let mut fill = render::<T>(rate, sample_rate, channels, control.clone());
    Ok(device.build_output_stream(
        config,
        move |out: &mut [T], _| fill(out, Instant::now()),
        move |_| control.failed.store(true, Ordering::Release),
        None,
    )?)
}

fn render<T: SizedSample + FromSample<f32>>(
    rate: Rate,
    sample_rate: u32,
    channels: usize,
    callback: Arc<Control>,
) -> impl FnMut(&mut [T], Instant) {
    let mut generator = None;
    let mut last = Instant::now();
    let mut previous = 0u64;
    move |out: &mut [T], now: Instant| {
        let elapsed = now.duration_since(last);
        match callback.pending.swap(0, Ordering::AcqRel) {
            0 => {
                if elapsed > super::follower::TIMEOUT {
                    generator = None;
                }
            }
            1 => generator = None,
            n => {
                let pos = n - 2;
                if generator.is_none()
                    || pos < previous
                    || (previous + elapsed.as_millis() as u64).abs_diff(pos) > 100
                {
                    generator = Some(Generator::new(rate, sample_rate, rate.frame(pos)));
                }
                previous = pos;
                last = now;
            }
        }
        out.fill(T::EQUILIBRIUM);
        if let Some(tx) = generator.as_mut() {
            for frame in out.chunks_exact_mut(channels) {
                frame[0] = T::from_sample(tx.sample());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn audio_output_mutes_unused_channels_pause_and_stalled_transport() {
        let control = Arc::new(Control::default());
        let mut fill = render::<f32>(Rate::Pal, 48000, 2, control.clone());
        let mut buffer = [1.; 960];
        let at = Instant::now();
        fill(&mut buffer, at);
        assert!(buffer.iter().all(|x| *x == 0.));
        control.pending.store(2, Ordering::Release);
        fill(&mut buffer, at);
        assert!(
            buffer
                .chunks_exact(2)
                .all(|f| f[0].abs() == 0.2 && f[1] == 0.)
        );
        control.pending.store(1, Ordering::Release);
        fill(&mut buffer, at + Duration::from_millis(10));
        assert!(buffer.iter().all(|x| *x == 0.));
        control.pending.store(1002, Ordering::Release);
        fill(&mut buffer, at + Duration::from_millis(20));
        assert!(buffer[0] != 0.);
        fill(&mut buffer, at + Duration::from_millis(450));
        assert!(buffer.iter().all(|x| *x == 0.));
    }
}
