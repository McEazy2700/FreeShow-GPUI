//! Each review validates a bounded local item. Recheck link traversal,
//! file identity and container type before handing the approved path to a
//! native player. A client never supplies a path to this layer.
use super::super::interchange;
use super::{Kind, Playlist};
use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use image::{DynamicImage, Frame, ImageDecoder, ImageReader, Limits};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    bytes: u64,
    changed: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64),
}
impl Stamp {
    pub(crate) fn read(path: &Path) -> Result<Self> {
        let m = interchange::inspect(path, false)?;
        Ok(Self {
            bytes: m.len(),
            changed: m.modified()?,
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                (m.dev(), m.ino())
            },
        })
    }
    pub(crate) fn len(&self) -> u64 {
        self.bytes
    }
    pub(crate) fn video(&self, path: &Path) -> Result<()> {
        self.verify(path, Kind::Video)
    }
    pub(in crate::audio) fn verify_track(&self, path: &Path) -> Result<()> {
        self.verify(path, Kind::Audio)
    }
    pub(super) fn verify(&self, path: &Path, kind: Kind) -> Result<()> {
        ensure!(self == &Self::read(path)?, "File changed since review");
        match kind {
            Kind::Audio => interchange::check_track(path),
            Kind::Video => check_video(path),
            Kind::Image => Ok(()), // Already decoded at review, never reopened.
        }
    }
}

fn check_video(path: &Path) -> Result<()> {
    let mut bytes = [0u8; 12];
    File::open(path)?.read_exact(&mut bytes)?;
    let ok = match crate::show::ext(path).as_str() {
        "mp4" | "m4v" | "mov" => matches!(&bytes[4..8], b"ftyp" | b"moov" | b"mdat" | b"wide"),
        "mkv" | "webm" => bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]),
        "avi" => bytes.starts_with(b"RIFF") && &bytes[8..] == b"AVI ",
        "wmv" => bytes.starts_with(&[0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11]),
        _ => false,
    };
    ensure!(ok, "Invalid video header");
    Ok(())
}

pub(super) fn reviewed_track(list: &Playlist, i: usize) -> Result<PathBuf> {
    let path = list.songs.get(i).context("Missing track")?;
    let cue = list.gpui_cues.get(i).context("Missing playlist cue")?;
    if let Some(fx) = cue.effects.as_ref().filter(|fx| !fx.bypass) {
        return fx.path(&crate::home());
    }
    Ok(path.clone())
}

pub(super) fn tracks(list: &Playlist) -> Result<Arc<[Stamp]>> {
    let mut files = Vec::with_capacity(list.songs.len());
    for i in 0..list.songs.len() {
        let path = reviewed_track(list, i)?;
        let stamp = Stamp::read(&path)?;
        stamp.verify(&path, Kind::Audio)?;
        files.push(stamp);
    }
    Ok(files.into())
}

pub(super) fn review(path: &Path, kind: Kind) -> Result<(Stamp, Option<Arc<RenderImage>>)> {
    let stamp = Stamp::read(path)?;
    stamp.verify(path, kind)?;
    if kind != Kind::Image {
        return Ok((stamp, None));
    }
    let mut rgba = stamp.image(path, 1920, 1080)?;
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2)
    }
    Ok((stamp, Some(Arc::new(RenderImage::new([Frame::new(rgba)])))))
}

impl Stamp {
    /// The controller and playback reviews share decoder limits and EXIF
    /// orientation. Keep straight RGBA until the GPUI display boundary.
    pub(crate) fn image(&self, path: &Path, width: u32, height: u32) -> Result<image::RgbaImage> {
        ensure!(self.bytes <= 48 * 1024 * 1024, "Image exceeds 48 MiB");
        let mut reader = ImageReader::open(path)?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let mut decoder = reader.into_decoder()?;
        let (w, h) = decoder.dimensions();
        ensure!(
            w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 24_000_000,
            "Image too large"
        );
        let orientation = decoder.orientation()?;
        let mut decoded = DynamicImage::from_decoder(decoder)?;
        decoded.apply_orientation(orientation);
        let rgba = if decoded.width() > width || decoded.height() > height {
            decoded.thumbnail(width, height).into_rgba8()
        } else {
            decoded.into_rgba8()
        };
        self.verify(path, Kind::Image)?;
        Ok(rgba)
    }
}
