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
pub struct Decoder(pub Player, pub(crate) Arc<()>, crate::filters::Video);
impl Decoder {
    pub fn start(path: &Path, output: Option<freeshow_media::Endpoint>) -> Result<Self> {
        ensure!(local_file(path) && video(path), "Select a local video file");
        Ok(Self(
            Player::open_on(path, true, output)?,
            Arc::new(()),
            Default::default(),
        ))
    }
    pub fn program_frame(
        &mut self,
        filter: Option<&Arc<crate::filters::Plan>>,
    ) -> Result<Option<Arc<RenderImage>>> {
        let frame = self.poll()?;
        Ok(self.2.next(frame, filter))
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

/// Track images that actually reached each window. GPUI may queue atlas
/// uploads before presenting, particularly when input and video interleave.
/// Removing such an image on the decoder tick can invalidate the pending
/// texture. Retire it on its own display, after the replacement has presented.
#[derive(Default)]
pub struct Presented(Option<Arc<RenderImage>>);
impl Presented {
    pub fn update(&mut self, frame: &Option<Arc<RenderImage>>, window: &gpui::Window) {
        if let (Some(a), Some(b)) = (&self.0, frame)
            && Arc::ptr_eq(a, b)
        {
            return;
        }
        if let Some(old) = std::mem::replace(&mut self.0, frame.clone()) {
            window.on_next_frame(move |w, _| {
                w.on_next_frame(move |w, _| {
                    w.on_next_frame(move |w, _| {
                        let _ = w.drop_image(old);
                    });
                });
            });
        }
    }
}
