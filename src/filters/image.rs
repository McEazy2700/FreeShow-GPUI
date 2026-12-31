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
struct Key(Resource, Arc<Plan>);
struct Photo;
impl Asset for Photo {
    type Source = Key;
    type Output = Result<(Arc<RenderImage>, usize), ImageCacheError>;
    fn load(key: Key, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let load = ImgResourceLoader::load(key.0, cx);
        async move {
            let image = load.await?;
            convert(&image, &key.1, &mut Scratch::default(), false)
                .ok_or_else(|| ImageCacheError::Asset("Filtered image exceeds limits".into()))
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
    fn touch(&mut self, key: &Key, frame: &Arc<RenderImage>, size: usize) {
        if let Some(pos) = self.entries.iter().position(|(k, _, _)| k == key) {
            let entry = self.entries.remove(pos).unwrap();
            self.entries.push_back(entry);
        } else {
            self.bytes += size;
            self.entries
                .push_back((key.clone(), Arc::downgrade(frame), size));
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
    let key = Key(source, plan.clone());
    ImageSource::from(move |window: &mut Window, cx: &mut App| {
        let Some(result) = window.use_asset::<Photo>(&key, cx) else {
            // Another window can be the first requester of this asset.
            window.request_animation_frame();
            return None;
        };
        Some(result.map(|(frame, bytes)| {
            cx.default_global::<Variants>().touch(&key, &frame, bytes);
            while let Some((old, weak)) = cx.global_mut::<Variants>().excess() {
                let retire = weak.upgrade();
                cx.remove_asset::<Photo>(&old);
                window.on_next_frame(move |w, _| {
                    w.on_next_frame(move |w, cx| {
                        if let Some(old) = retire {
                            cx.drop_image(old, Some(w));
                        }
                    });
                });
            }
            frame
        }))
    })
}
