//! Each session lives entirely on a worker. No default-device fallback,
//! automatic retry or access from saved documents.
use super::{
    signal::{self, Block, Control},
    wav::Wav,
};
use anyhow::{Context, Result, ensure};
use cpal::{
    FromSample, SampleFormat, SizedSample, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::Ordering::*,
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Endpoint {
    pub name: String,
    pub index: usize,
}
#[derive(Default)]
pub(super) struct Devices {
    pub inputs: Vec<Endpoint>,
    pub outputs: Vec<Endpoint>,
}
fn enumerate(output: bool) -> Result<Vec<cpal::Device>> {
    let host = cpal::default_host();
    Ok(if output {
        host.output_devices()?.collect()
    } else {
        host.input_devices()?.collect()
    })
}
fn list(output: bool) -> Result<Vec<Endpoint>> {
    Ok(enumerate(output)?
        .into_iter()
        .enumerate()
        .filter_map(|(index, device)| {
            let name = device.name().ok()?;
            if name.trim().is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
                return None;
            }
            Some(Endpoint { name, index })
        })
        .take(128)
        .collect())
}
pub(super) fn scan() -> Result<JoinHandle<Result<Devices>>> {
    Ok(thread::Builder::new().name("mic-list".into()).spawn(|| {
        Ok(Devices {
            inputs: list(false)?,
            outputs: list(true).unwrap_or_default(),
        })
    })?)
}
impl Endpoint {
    fn resolve(&self, output: bool) -> Result<(cpal::Device, cpal::SupportedStreamConfig)> {
        let devices = enumerate(output)?;
        ensure!(
            devices
                .iter()
                .filter(|d| d.name().ok().as_ref() == Some(&self.name))
                .count()
                == 1,
            "Audio device unavailable or name ambiguous. Use a unique device name and scan again."
        );
        let device = devices
            .into_iter()
            .nth(self.index)
            .filter(|d| d.name().ok().as_ref() == Some(&self.name))
            .context("Audio device changed. Scan again.")?;
        let c = if output {
            device.default_output_config()?
        } else {
            device.default_input_config()?
        };
        ensure!(
            (8000..=192000).contains(&c.sample_rate().0) && (1..=32).contains(&c.channels()),
            "Choose an 8–192 kHz device with 1–32 channels"
        );
        Ok((device, c))
    }
}
#[derive(Clone, PartialEq)]
pub(super) struct Request {
    pub input: Endpoint,
    pub output: Option<Endpoint>,
    pub path: Option<PathBuf>,
}
pub(super) struct Session {
    pub control: Arc<Control>,
    worker: Option<JoinHandle<Result<()>>>,
}
impl Session {
    #[cfg(test)]
    pub(super) fn synthetic() -> Self {
        let control = Arc::new(Control::default());
        control.running.store(true, Release);
        control.gain.store(100, Release);
        Self {
            control,
            worker: None,
        }
    }

    pub fn start(req: Request, gain: u32) -> Result<Self> {
        let control = Arc::new(Control::default());
        control.gain.store(gain.min(200), Release);
        control.monitor.store(req.output.is_some(), Release);
        let state = control.clone();
        let worker = thread::Builder::new()
            .name("mic-capture".into())
            .spawn(move || run(req, state))?;
        Ok(Self {
            control,
            worker: Some(worker),
        })
    }
    pub fn stop(&self) {
        self.control.stop.store(true, Release);
    }
    pub fn finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }
    pub fn finish(mut self) -> Result<()> {
        self.stop();
        self.worker
            .take()
            .context("Microphone closed")?
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("Microphone worker stopped unexpectedly")))
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

macro_rules! dispatch{
    ($format:expr,$open:ident,$($args:expr),+)=>{match $format{
        SampleFormat::F32=>$open::<f32>($($args),+),
        SampleFormat::F64=>$open::<f64>($($args),+),
        SampleFormat::I8=>$open::<i8>($($args),+),
        SampleFormat::I16=>$open::<i16>($($args),+),
        SampleFormat::I32=>$open::<i32>($($args),+),
        SampleFormat::I64=>$open::<i64>($($args),+),
        SampleFormat::U8=>$open::<u8>($($args),+),
        SampleFormat::U16=>$open::<u16>($($args),+),
        SampleFormat::U32=>$open::<u32>($($args),+),
        SampleFormat::U64=>$open::<u64>($($args),+),
        _=>anyhow::bail!("Unsupported audio device format"),
    }};
}
fn capture<T: SizedSample + 'static>(
    d: &cpal::Device,
    cfg: &StreamConfig,
    control: Arc<Control>,
    file: Option<SyncSender<Block>>,
    monitor: Option<SyncSender<Block>>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let mut send = signal::capture::<T>(control.clone(), cfg.channels as usize, file, monitor);
    Ok(d.build_input_stream(
        cfg,
        move |x, _| send(x),
        move |_| control.input_failed.store(true, Release),
        None,
    )?)
}
fn play<T: SizedSample + FromSample<f32> + 'static>(
    d: &cpal::Device,
    cfg: &StreamConfig,
    control: Arc<Control>,
    input: usize,
    rx: Receiver<Block>,
) -> Result<cpal::Stream> {
    let mut fill = signal::playback::<T>(control.clone(), input, cfg.channels as usize, rx);
    Ok(d.build_output_stream(
        cfg,
        move |x, _| fill(x),
        move |_| {
            control.monitor_failed.store(true, Release);
            control.monitor.store(false, Release);
        },
        None,
    )?)
}

fn run(req: Request, control: Arc<Control>) -> Result<()> {
    let (input, config) = req.input.resolve(false)?;
    let rate = config.sample_rate().0;
    let width = config.channels().min(2);
    control.rate.store(rate, Release);
    control.channels.store(width as u32, Release);
    if control.stop.load(Acquire) {
        anyhow::bail!("Start cancelled");
    }
    let (mut headphones, monitor) = if let Some(output) = req.output {
        let (device, c) = output.resolve(true)?;
        ensure!(
            c.sample_rate().0 == rate,
            "Choose headphones at {rate} Hz, or start without monitoring"
        );
        let (tx, rx) = mpsc::sync_channel(8);
        let stream = dispatch!(
            c.sample_format(),
            play,
            &device,
            &c.config(),
            control.clone(),
            width as usize,
            rx
        )?;
        stream.play()?;
        (Some(stream), Some(tx))
    } else {
        (None, None)
    };
    let (tx, rx) = mpsc::sync_channel(128);
    let file = req.path.as_ref().map(|_| tx);
    if control.stop.load(Acquire) {
        anyhow::bail!("Start cancelled");
    }
    let stream = dispatch!(
        config.sample_format(),
        capture,
        &input,
        &config.config(),
        control.clone(),
        file,
        monitor
    )?;
    stream.play().context("Open the selected microphone")?;
    if control.stop.load(Acquire) {
        anyhow::bail!("Start cancelled");
    }
    let mut wav = req
        .path
        .as_ref()
        .map(|p| Wav::create(p, rate, width))
        .transpose()?;
    control.running.store(true, Release);
    let mut last = Instant::now();
    let mut callbacks = 0;
    let result = (|| -> Result<()> {
        while !control.stop.load(Acquire) {
            if !control.monitor.load(Acquire) {
                headphones = None;
            }
            if control.input_failed.load(Acquire) {
                break;
            }
            let now = control.callbacks.load(Acquire);
            if now != callbacks {
                callbacks = now;
                last = Instant::now();
            }
            ensure!(
                last.elapsed() < Duration::from_secs(4),
                "Microphone stopped responding"
            );
            if let Some(w) = wav.as_mut() {
                match rx.recv_timeout(Duration::from_millis(20)) {
                    Ok(block) => w.append(&block)?,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        anyhow::bail!("Microphone stream closed")
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            } else {
                thread::sleep(Duration::from_millis(20));
            }
        }
        Ok(())
    })();
    control.running.store(false, Release);
    control.stop.store(true, Release);
    drop(stream);
    drop(headphones);
    if let Some(mut w) = wav {
        let outcome = result.and_then(|()| {
            while let Ok(block) = rx.try_recv() {
                w.append(&block)?;
            }
            w.pad(control.total.load(Acquire))
        });
        w.finish().context("Finalize WAV")?;
        outcome?;
    } else {
        result?;
    }
    ensure!(
        !control.input_failed.load(Acquire),
        "Microphone disconnected or input lost"
    );
    Ok(())
}
