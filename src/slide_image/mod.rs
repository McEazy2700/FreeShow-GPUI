//! One locally reviewed image. Remote requests can only copy JPEG bytes.
//! They never render a new cue, read a file or choose an output path.
mod render;
#[cfg(test)]
mod tests;
mod view;
use crate::{Desk, Show};
use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{Context, RenderImage, Window};
use image::{DynamicImage, Frame, ImageFormat, codecs::jpeg::JpegEncoder, imageops::FilterType};
use serde_json::Value as V;
use std::{
    io::Cursor,
    path::PathBuf,
    sync::{Arc, Weak},
    time::Instant,
};

#[derive(Default)]
pub(crate) struct Panel {
    busy: bool,
    ready: Option<Still>,
    notice: String,
}
struct Still {
    show: Weak<Show>,
    index: usize,
    png: Arc<[u8]>,
    jpeg: Option<String>,
    preview: Arc<RenderImage>,
}
pub(crate) struct Grant {
    show: Weak<Show>,
    index: usize,
    jpeg: String,
    since: Instant,
}
impl Grant {
    fn query(
        &self,
        data: &V,
        show: &Arc<Show>,
        live: Option<(&str, usize, &str)>,
        arrival: Instant,
    ) -> Result<V> {
        ensure!(
            arrival >= self.since && Weak::ptr_eq(&self.show, &Arc::downgrade(show)),
            "Review the slide again"
        );
        let matches_field =
            |field: &str, expected: &str, fallback: Option<&str>| match data.get(field) {
                Some(value) => value.as_str() == Some(expected),
                None => fallback == Some(expected),
            };
        let index = match data.get("index") {
            Some(i) => i.as_u64(),
            None => live.map(|(_, index, _)| index as u64),
        };
        ensure!(
            matches_field("showId", &show.key, live.map(|p| p.0))
                && matches_field("layoutId", show.layout(), live.map(|p| p.2))
                && index == Some(self.index as u64),
            "Slide unavailable"
        );
        Ok(V::String(self.jpeg.clone()))
    }
}
fn validate(show: &Show, index: usize) -> Result<()> {
    let cue = show.cues.get(index).context("No slide selected")?;
    let slide = &show.data["slides"][&cue.id];
    ensure!(
        show.data["private"] != true
            && slide["private"] != true
            && !cue.disabled
            && cue
                .layers
                .iter()
                .all(|l| slide["items"][l.item]["private"] != true),
        "Private or disabled slides cannot be exported"
    );
    Ok(())
}
fn prepare(show: Arc<Show>, index: usize) -> Result<Still> {
    validate(&show, index)?;
    let frame = DynamicImage::ImageRgba8(render::draw(&show.cues[index])?);
    let mut png = Cursor::new(Vec::new());
    frame.write_to(&mut png, ImageFormat::Png)?;
    let half = frame.resize_exact(960, 540, FilterType::Triangle);
    let mut data = Vec::new();
    JpegEncoder::new_with_quality(&mut data, 86).encode_image(&half.to_rgb8())?;
    let jpeg = (data.len() <= 350 * 1024)
        .then(|| format!("data:image/jpeg;base64,{}", STANDARD.encode(data)));
    let mut display = half.into_rgba8();
    for pixel in display.pixels_mut() {
        pixel.0.swap(0, 2)
    }
    Ok(Still {
        show: Arc::downgrade(&show),
        index,
        png: png.into_inner().into(),
        jpeg,
        preview: Arc::new(RenderImage::new([Frame::new(display)])),
    })
}
fn save(mut path: PathBuf, bytes: &[u8]) -> Result<String> {
    use std::io::Write;
    if path.extension().is_none() {
        path.set_extension("png");
    }
    let name = path
        .file_name()
        .and_then(|p| p.to_str())
        .context("Invalid name")?;
    ensure!(
        crate::show::local_file(&path)
            && crate::show::ext(&path) == "png"
            && !name.contains([':', char::from(92)])
            && !crate::song_export::reserved_name(name),
        "Choose a local PNG file"
    );
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("Choose a folder")?)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(&path)
        .map_err(|e| e.error)
        .context("Could not save. Choose a new file name")?;
    Ok(format!("Saved {}", path.display()))
}
impl Desk {
    fn still_selected(&self, still: &Still) -> bool {
        self.selection.cue == still.index
            && Weak::ptr_eq(
                &still.show,
                &Arc::downgrade(&self.project().shows[self.selection.show]),
            )
    }
    pub(crate) fn review_slide(&mut self, w: &Window, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            !self.locked && !self.still.busy,
            "Unlock the desk and wait for the previous image"
        );
        self.api.still = None;
        if let Some(old) = self.still.ready.take() {
            w.on_next_frame(move |w, _| {
                w.on_next_frame(move |w, _| {
                    w.on_next_frame(move |w, _| {
                        let _ = w.drop_image(old.preview);
                    })
                })
            });
        }
        let show = self.project().shows[self.selection.show].clone();
        let index = self.selection.cue;
        self.still.busy = true;
        self.still.notice = "Rendering slide…".into();
        let task = cx
            .background_executor()
            .spawn(async move { prepare(show, index) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |d, cx| {
                d.still.busy = false;
                d.still.notice = match result {
                    Ok(still) if !d.locked && d.still_selected(&still) => {
                        d.still.ready = Some(still);
                        "Check the preview before saving or sharing.".into()
                    }
                    Ok(_) => "Selection changed. Refresh the preview.".into(),
                    Err(e) => format!("{e:#}"),
                };
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    pub(crate) fn slide_thumbnail(&self, data: &V, arrival: Instant) -> Result<V> {
        ensure!(
            self.api_running() && !self.locked && self.page != "Edit",
            "Unavailable"
        );
        let grant = self.api.still.as_ref().context("No approved image")?;
        let show = &self.project().shows[self.selection.show];
        let live = self
            .screen
            .position
            .as_ref()
            .filter(|(id, _)| *id == show.key)
            .map(|(id, i)| (id.as_str(), *i, show.layout()));
        grant.query(data, show, live, arrival)
    }
}
