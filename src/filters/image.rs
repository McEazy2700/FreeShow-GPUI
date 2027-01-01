use super::{
    Plan,
    blur::{MAX_BYTES as LIMIT, Scratch},
};
use gpui::{
    App, Asset, Global, ImageCacheError, ImageSource, ImgResourceLoader, RenderImage, Resource,
    Window,
};
use image::{Frame, RgbaImage};
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};

fn convert(
    frame: &RenderImage,
    plan: &Plan,
    scratch: &mut Scratch,
    video: bool,
) -> Option<(Arc<RenderImage>, usize)> {
    let count = frame.frame_count();
    if count == 0 || count > 1024 {
        return None;
    }
    let mut frames = Vec::with_capacity(count);
    let mut bytes = 0usize;
    for index in 0..count {
        let source = frame.as_bytes(index)?;
        bytes = bytes.checked_add(source.len())?;
        if bytes > LIMIT {
            return None;
        }
        let size = frame.size(index);
        let w = size.width.0.try_into().ok()?;
        let h = size.height.0.try_into().ok()?;
        let (mut data, w, h) = if plan.sigma > 0. {
            scratch.run(source, w, h, plan.sigma, video)?
        } else {
            (source.to_vec(), w, h)
        };
        plan.apply(&mut data);
        let image = RgbaImage::from_raw(w.try_into().ok()?, h.try_into().ok()?, data)?;
        frames.push(Frame::from_parts(image, 0, 0, frame.delay(index)));
    }
    Some((Arc::new(RenderImage::new(frames)), bytes))
}

// Retain only the latest unmodified decoded frame. A paused video can move
// between occurrences of the same source without applying a filter twice
// or reopening its decoder. Preview and capture streams never enter here.
#[derive(Default)]
pub(crate) struct Video {
    source: Option<Arc<RenderImage>>,
    applied: Option<Arc<Plan>>,
    worker: Option<Worker>,
}
impl Video {
    pub(crate) fn next(
        &mut self,
        incoming: Option<Arc<RenderImage>>,
        plan: Option<&Arc<Plan>>,
    ) -> Option<Arc<RenderImage>> {
        let changed = self.applied.as_ref() != plan;
        let fresh = incoming.is_some();
        if let Some(data) = incoming {
            self.source = Some(data);
        }
        if changed {
            self.applied = plan.cloned();
        }
        let source = self.source.as_ref()?;
        if let Some(p) = plan
            && p.sigma > 0.
        {
            if self.worker.is_none() {
                self.worker = Worker::start();
            }
            let ready = self
                .worker
                .as_mut()
                .and_then(|worker| worker.poll(source, p, fresh, changed));
            // Do not leave an unblurred paused frame on air while processing.
            return ready.or_else(|| (changed || self.worker.is_none()).then(black));
        }
        self.worker = None;
        if !fresh && !changed {
            return None;
        }
        if let Some(plan) = plan {
            convert(source, plan, &mut Scratch::default(), true).map(|v| v.0)
        } else {
            Some(source.clone())
        }
    }
}

fn black() -> Arc<RenderImage> {
    Arc::new(RenderImage::new([Frame::new(RgbaImage::from_pixel(
        1,
        1,
        ::image::Rgba([0, 0, 0, 255]),
    ))]))
}

// Never queue frames behind a slow filter. The decoder retains its newest
// source. A single in-flight request is followed by the latest available
// frame, including a paused frame when the occurrence settings change.
type Job = (u64, Arc<RenderImage>, Arc<Plan>);
struct Worker {
    input: std::sync::mpsc::SyncSender<Job>,
    output: std::sync::mpsc::Receiver<(u64, Arc<RenderImage>)>,
    generation: u64,
    busy: bool,
    pending: bool,
}
impl Worker {
    fn start() -> Option<Self> {
        let (input, jobs) = std::sync::mpsc::sync_channel::<Job>(1);
        let (done, output) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("freeshow-blur".into())
            .spawn(move || {
                let mut scratch = Scratch::default();
                while let Ok((generation, raw, plan)) = jobs.recv() {
                    let result = convert(&raw, &plan, &mut scratch, true)
                        .map(|v| v.0)
                        .unwrap_or_else(black);
                    if done.send((generation, result)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            input,
            output,
            generation: 0,
            busy: false,
            pending: true,
        })
    }
    fn poll(
        &mut self,
        source: &Arc<RenderImage>,
        plan: &Arc<Plan>,
        fresh: bool,
        changed: bool,
    ) -> Option<Arc<RenderImage>> {
        if changed {
            self.generation = self.generation.wrapping_add(1);
        }
        self.pending |= fresh || changed;
        let mut ready = None;
        if self.busy {
            match self.output.try_recv() {
                Ok((generation, result)) => {
                    self.busy = false;
                    if generation == self.generation {
                        ready = Some(result);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
            }
        }
        if !self.busy && self.pending {
            self.busy = self
                .input
                .try_send((self.generation, source.clone(), plan.clone()))
                .is_ok();
            self.pending = !self.busy;
        }
        ready
    }
}

#[derive(Clone, Hash, Eq, PartialEq)]
struct Key(Resource, Option<Arc<Plan>>, Option<crate::rotation::Raster>);
struct Photo;
impl Asset for Photo {
    type Source = Key;
    type Output = Result<(Arc<RenderImage>, usize), ImageCacheError>;
    fn load(key: Key, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let load = ImgResourceLoader::load(key.0, cx);
        async move {
            let image = load.await?;
            let too_large = || ImageCacheError::Asset("Filtered image exceeds limits".into());
            let adjusted = if let Some(plan) = key.1 {
                Some(convert(&image, &plan, &mut Scratch::default(), false).ok_or_else(too_large)?)
            } else {
                None
            };
            if let Some(raster) = key.2 {
                let raw = adjusted.as_ref().map_or(&image, |v| &v.0);
                return raster.render(raw).ok_or_else(too_large);
            }
            adjusted.ok_or_else(too_large)
        }
    }
}

// GPUI assets otherwise persist for the lifetime of the app. Evict old
// variants after edits, and give submitted textures time to reach the GPU.
#[derive(Default)]
struct Variants {
    entries: VecDeque<(Key, Weak<RenderImage>, usize)>,
    bytes: usize,
}
impl Global for Variants {}
impl Variants {
    fn touch(&mut self, key: &Key, frame: Option<&Arc<RenderImage>>, size: usize) {
        // Jobs for transient resize positions can finish after the draft
        // has moved on. Track them immediately so those stale GPUI assets
        // cannot bypass the byte/entry limit.
        if let Some(pos) = self.entries.iter().position(|(k, _, _)| k == key) {
            let mut entry = self.entries.remove(pos).unwrap();
            if let Some(frame) = frame {
                self.bytes = self.bytes - entry.2 + size;
                entry.1 = Arc::downgrade(frame);
                entry.2 = size;
            }
            self.entries.push_back(entry);
        } else {
            self.bytes += size;
            self.entries.push_back((
                key.clone(),
                frame.map(Arc::downgrade).unwrap_or_default(),
                size,
            ));
        }
    }
    fn excess(&mut self) -> Option<(Key, Weak<RenderImage>)> {
        if self.bytes <= LIMIT && self.entries.len() <= 48 {
            return None;
        }
        let (k, image, size) = self.entries.pop_front()?;
        self.bytes -= size;
        Some((k, image))
    }
}

pub(crate) fn still(source: Resource, adjustment: Option<&Arc<Plan>>) -> ImageSource {
    let Some(plan) = adjustment else {
        return ImageSource::Resource(source);
    };
    variant(Key(source, Some(plan.clone()), None))
}

pub(crate) fn rotated(
    source: Resource,
    adjustment: Option<&Arc<Plan>>,
    raster: crate::rotation::Raster,
) -> ImageSource {
    variant(Key(source, adjustment.cloned(), Some(raster)))
}

fn variant(key: Key) -> ImageSource {
    ImageSource::from(move |window: &mut Window, cx: &mut App| {
        let result = window.use_asset::<Photo>(&key, cx);
        if let Some(Ok((frame, bytes))) = &result {
            cx.default_global::<Variants>()
                .touch(&key, Some(frame), *bytes);
        } else if let Some(raster) = &key.2 {
            cx.default_global::<Variants>()
                .touch(&key, None, raster.bytes());
        }
        while let Some((old, weak)) = cx.default_global::<Variants>().excess() {
            let retire = weak.upgrade();
            cx.remove_asset::<Photo>(&old);
            if let Some(old) = retire {
                window.on_next_frame(move |w, _| {
                    w.on_next_frame(move |w, cx| cx.drop_image(old, Some(w)));
                });
            }
        }
        if result.is_none() {
            // Another window can be the first requester of this asset.
            window.request_animation_frame();
        }
        result.map(|out| out.map(|(frame, _)| frame))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abandoned_rotation_assets_count_towards_eviction() {
        let mut variants = Variants::default();
        let key = |i| Key(Resource::Embedded(format!("sample-{i}").into()), None, None);
        variants.touch(&key(0), None, LIMIT / 2);
        variants.touch(&key(1), None, LIMIT / 2);
        variants.touch(&key(1), Some(&black()), 4);
        assert_eq!(variants.bytes, LIMIT / 2 + 4);
        variants.touch(&key(2), None, LIMIT / 2);
        let (evicted, weak) = variants.excess().unwrap();
        assert!(evicted == key(0) && weak.upgrade().is_none());
        assert!(variants.excess().is_none());
    }
}
