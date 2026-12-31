//! Convert tightly packed BGRA from the native playback service directly to GPUI.
use crate::show::{ext, local_file};
use anyhow::{Context, Result, ensure};
use freeshow_media::Player;
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use std::{path::Path, sync::Arc};

pub fn video(path: &Path) -> bool {
    matches!(
        ext(path).as_str(),
        "mp4" | "webm" | "mkv" | "m4v" | "mov" | "avi" | "wmv"
    )
}
pub struct Decoder(pub Player);
impl Decoder {
    pub fn start(path: &Path) -> Result<Self> {
        ensure!(local_file(path) && video(path), "Select a local video file");
        Ok(Self(Player::open(path, true)?))
    }
    pub fn poll(&self) -> Result<Option<Arc<RenderImage>>> {
        let Some(frame) = self.0.poll()? else {
            return Ok(None);
        };
        let image = RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
            .context("Invalid BGRA frame")?;
        Ok(Some(Arc::new(RenderImage::new([Frame::new(image)]))))
    }
}
