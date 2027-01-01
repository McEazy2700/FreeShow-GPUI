//! Decode a single local source and stream interleaved signed 16-bit
//! samples to a new file. The original is never opened for writing.
use super::dsp::{Processor, Settings, Stats};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufWriter, ErrorKind, Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{CODEC_TYPE_AAC, CodecParameters, Decoder, DecoderOptions},
    errors::Error,
    formats::FormatOptions,
    io::MediaSourceStream,
    meta::{Limit, MetadataOptions},
    probe::Hint,
};
use tempfile::NamedTempFile;

const MIB: u64 = 1024 * 1024;
const MAX_INPUT: u64 = 192 * MIB;
const MAX_WAV: u64 = 256 * MIB;
const MAX_LIBRARY: u64 = 2048 * MIB;
const FRAME_LIMIT: u64 = 131072;
pub const DIR: &str = "audio-renders";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Applied {
    pub settings: Settings,
    pub bypass: bool,
    file: String,
}
impl Applied {
    pub fn validate(&self) -> Result<()> {
        self.settings.validate()?;
        ensure!(
            self.file
                .strip_prefix("fx-")
                .and_then(|s| s.strip_suffix(".wav"))
                .is_some_and(
                    |key| key.len() == 24 && key.bytes().all(|b| b.is_ascii_alphanumeric())
                ),
            "Invalid processed audio reference"
        );
        Ok(())
    }
    pub fn path(&self, home: &Path) -> Result<PathBuf> {
        self.validate()?;
        Ok(home.join(DIR).join(&self.file))
    }
}

#[derive(Default)]
pub struct Work {
    cancelled: AtomicBool,
    pub millis: AtomicU64,
}
impl Work {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    fn check(&self) -> Result<()> {
        ensure!(
            !self.cancelled.load(Ordering::Acquire),
            "Audio processing cancelled"
        );
        Ok(())
    }
}

pub struct Ready {
    pub applied: Applied,
    pub stats: Stats,
    pub rate: u32,
    pub channels: usize,
    pub millis: u64,
    file: NamedTempFile,
}
impl Ready {
    // Keep the file only once the playlist update has been saved successfully.
    // Dropping a cancelled or superseded result discards just that new file.
    pub fn keep(self) -> Result<()> {
        // On Windows keep() also removes FILE_ATTRIBUTE_TEMPORARY. If changing
        // the attribute fails, preserve the already-published file anyway.
        if let Err(mut err) = self.file.keep() {
            err.file.disable_cleanup(true);
            return Err(err.error.into());
        }
        Ok(())
    }
}

pub(super) fn header(rate: u32, channels: usize, size: u32) -> Vec<u8> {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&(size + 36).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&(channels as u16).to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    bytes.extend_from_slice(&(channels as u16 * 2).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes
}

fn remaining(dir: &Path) -> Result<u64> {
    fs::create_dir_all(dir)?;
    let mut budget = MAX_LIBRARY;
    for (i, entry) in fs::read_dir(dir)?.enumerate() {
        ensure!(i < 4096, "Too many processed audio files");
        budget = budget.saturating_sub(entry?.metadata()?.len());
    }
    ensure!(budget > 44, "Processed audio folder has reached 2 GiB");
    Ok(budget.min(MAX_WAV) - 44)
}

pub(super) fn channels(params: &CodecParameters, decoder: &dyn Decoder) -> Result<usize> {
    // The ISO MP4 demuxer supplies AAC's AudioSpecificConfig to the decoder,
    // leaving the channel layout out of the track. The initialized AAC
    // buffer already has the resolved spec, even before the first packet.
    let count = match params.channels {
        Some(channels) => channels.count(),
        None if params.codec == CODEC_TYPE_AAC => decoder.last_decoded().spec().channels.count(),
        None => anyhow::bail!("Unknown channel layout"),
    };
    ensure!((1..=2).contains(&count), "Use mono or stereo audio");
    Ok(count)
}

pub fn run(home: &Path, path: &Path, settings: Settings, work: &Work) -> Result<Ready> {
    work.check()?;
    settings.validate()?;
    let ext = crate::show::ext(path);
    ensure!(
        path.is_absolute()
            && crate::show::local_file(path)
            && matches!(ext.as_str(), "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg"),
        "Use a local WAV, MP3, FLAC, AAC, M4A or Ogg Vorbis track"
    );
    let info = fs::symlink_metadata(path)?;
    ensure!(
        info.is_file() && info.len() <= MAX_INPUT && info.len() > 0,
        "Choose a regular audio file up to 192 MiB"
    );
    let file = File::open(path)?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    hint.with_extension(&ext);
    let options = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let metadata = MetadataOptions {
        limit_metadata_bytes: Limit::Maximum(1024 * 1024),
        limit_visual_bytes: Limit::Maximum(1024 * 1024),
    };
    let mut format = symphonia::default::get_probe()
        .format(&hint, stream, &options, &metadata)
        .context("Unsupported or unreadable audio container")?
        .format;
    let track = format.default_track().context("No audio track")?;
    let params = &track.codec_params;
    let rate = params.sample_rate.context("Unknown source sample rate")?;
    if let Some(layout) = params.channels {
        ensure!(
            (1..=2).contains(&layout.count()),
            "Use mono or stereo audio"
        );
    }
    ensure!(
        params
            .max_frames_per_packet
            .is_none_or(|n| n <= FRAME_LIMIT),
        "Oversized audio packet"
    );
    let expected = params.n_frames;
    let mut dsp = Processor::new(settings, rate)?;
    let mut decoder = symphonia::default::get_codecs()
        .make(params, &DecoderOptions { verify: true })
        .context("Unsupported audio codec")?;
    let channels = channels(params, decoder.as_ref())?;
    let id = track.id;
    let dir = home.join(DIR);
    let limit = remaining(&dir)? / (channels as u64 * 2);
    let mut file = tempfile::Builder::new()
        .prefix("fx-")
        .rand_bytes(24)
        .suffix(".wav")
        .tempfile_in(&dir)?;
    let applied = Applied {
        settings,
        bypass: false,
        file: file
            .path()
            .file_name()
            .and_then(|n| n.to_str())
            .context("Invalid audio render name")?
            .to_string(),
    };
    applied.validate()?;
    let mut output = BufWriter::with_capacity(64 * 1024, file.as_file_mut());
    output.write_all(&[0; 44])?;
    let mut scratch = None::<SampleBuffer<f32>>;
    let mut frames = 0u64;
    let mut packets = 0u32;
    loop {
        work.check()?;
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        packets += 1;
        ensure!(
            packets <= 1_000_000 && packet.buf().len() <= 8 * 1024 * 1024,
            "Too many or oversized audio packets"
        );
        if packet.track_id() != id {
            continue;
        }
        let audio = decoder.decode(&packet).context("Audio decoding failed")?;
        let spec = *audio.spec();
        ensure!(
            spec.rate == rate
                && spec.channels.count() == channels
                && audio.frames() as u64 <= FRAME_LIMIT,
            "Changing or unsupported sample format"
        );
        if audio.frames() == 0 {
            continue;
        }
        frames += audio.frames() as u64;
        ensure!(
            frames <= limit && frames <= rate as u64 * 3600,
            "Render exceeds 256 MiB, one hour, or the 2 GiB folder limit"
        );
        let samples = audio.frames() * channels;
        if scratch.as_ref().is_none_or(|s| s.capacity() < samples) {
            scratch = Some(SampleBuffer::new(audio.frames() as u64, spec));
        }
        let buffer = scratch.as_mut().context("Missing audio buffer")?;
        buffer.copy_interleaved_ref(audio);
        for samples in buffer.samples().chunks_exact(channels) {
            let frame = dsp.frame(samples)?;
            for sample in &frame[..channels] {
                output.write_all(&sample.to_le_bytes())?;
            }
        }
        work.millis
            .store(frames * 1000 / rate as u64, Ordering::Relaxed);
    }
    ensure!(frames > 0, "No usable samples");
    ensure!(
        decoder.finalize().verify_ok != Some(false),
        "Audio checksum mismatch"
    );
    if matches!(ext.as_str(), "wav" | "flac") {
        ensure!(
            expected.is_none_or(|n| n == 0 || n == frames),
            "Incomplete audio file"
        );
    }
    let after = fs::symlink_metadata(path)?;
    ensure!(
        after.len() == info.len() && after.modified().ok() == info.modified().ok(),
        "The source changed during processing"
    );
    work.check()?;
    output.rewind()?;
    output.write_all(&header(
        rate,
        channels,
        (frames * channels as u64 * 2) as u32,
    ))?;
    output.flush()?;
    drop(output);
    file.as_file().sync_all()?;
    Ok(Ready {
        file,
        applied,
        stats: dsp.stats,
        rate,
        channels,
        millis: frames * 1000 / rate as u64,
    })
}
