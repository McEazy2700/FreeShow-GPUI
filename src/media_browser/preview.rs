//! Decode at most two local stills at once. Do not enqueue a large directory
//! when scrolling. Only the next render of a visible card can ask for work.
use crate::{Desk, show::local_file};
use anyhow::{Result, ensure};
use gpui::{Context, RenderImage, Window};
use image::{DynamicImage, Frame, ImageDecoder, ImageReader, Limits};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};

const CACHE: usize = 96;
#[derive(Default)]
pub(super) struct Pictures {
    entries: VecDeque<(PathBuf, Option<Arc<RenderImage>>)>,
    pending: HashSet<PathBuf>,
    revision: u64,
}
fn decode(path: &Path) -> Result<Arc<RenderImage>> {
    ensure!(local_file(path), "Local pictures only");
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 48 * 1024 * 1024,
        "Invalid picture or file over 48 MiB"
    );
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 24_000_000,
        "Invalid picture dimensions"
    );
    let orientation = decoder.orientation()?;
    let mut photo = DynamicImage::from_decoder(decoder)?;
    photo.apply_orientation(orientation);
    let mut rgba = if photo.width() > 300 || photo.height() > 168 {
        photo.thumbnail(300, 168).into_rgba8()
    } else {
        photo.into_rgba8()
    };
    for p in rgba.pixels_mut() {
        p.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new([Frame::new(rgba)])))
}
fn retire(image: Arc<RenderImage>, w: &Window) {
    // As with a video frame, wait for any queued atlas writes before removal.
    w.on_next_frame(move |w, _| {
        w.on_next_frame(move |w, _| {
            w.on_next_frame(move |w, _| {
                let _ = w.drop_image(image);
            })
        })
    });
}
impl Pictures {
    pub fn reset(&mut self, w: &Window) {
        self.revision = self.revision.wrapping_add(1);
        for (_, image) in self.entries.drain(..) {
            if let Some(im) = image {
                retire(im, w)
            }
        }
    }
    pub fn get(
        &mut self,
        path: &Path,
        w: &mut Window,
        cx: &mut Context<Desk>,
    ) -> Result<Option<Arc<RenderImage>>> {
        if let Some(index) = self.entries.iter().position(|(p, _)| p == path) {
            let entry = self.entries.remove(index).unwrap();
            let image = entry.1.clone();
            self.entries.push_front(entry);
            ensure!(image.is_some(), "Preview unavailable");
            return Ok(image);
        }
        if self.pending.len() < 2 && self.pending.insert(path.to_owned()) {
            let revision = self.revision;
            let path = path.to_owned();
            let task = cx.background_executor().spawn(async move {
                let thumb = decode(&path).ok();
                (path, thumb)
            });
            cx.spawn_in(w, async move |this, cx| {
                let (path, thumb) = task.await;
                let _ = this.update_in(cx, |d, w, cx| {
                    let cache = &mut d.media_browser.pictures;
                    cache.pending.remove(&path);
                    if cache.revision == revision {
                        cache.entries.push_front((path, thumb));
                        if cache.entries.len() > CACHE
                            && let Some((_, Some(old))) = cache.entries.pop_back()
                        {
                            retire(old, w)
                        }
                    }
                    if d.drawer == "Media" {
                        cx.notify()
                    }
                });
            })
            .detach();
        }
        Ok(None)
    }
}
#[cfg(test)]
mod tests {
    use super::decode;
    #[test]
    fn small_bgra_frames_corrupt_media_and_remote_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Welcome.png");
        image::RgbaImage::from_pixel(900, 504, image::Rgba([240, 100, 12, 255]))
            .save(&path)
            .unwrap();
        let image = decode(&path).unwrap();
        assert_eq!(image.as_bytes(0).unwrap().len(), 300 * 168 * 4);
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[12, 100, 240, 255]);
        std::fs::write(&path, b"invalid").unwrap();
        assert!(decode(&path).is_err());
        assert!(decode(std::path::Path::new("//invalid-host/asset.png")).is_err());
    }
}
