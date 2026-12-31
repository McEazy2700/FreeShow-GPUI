use super::Plan;
use gpui::{
    App, Asset, Global, ImageCacheError, ImageSource, ImgResourceLoader, RenderImage, Resource,
    Window,
};
use image::{Frame, RgbaImage};
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};

const LIMIT: usize = 128 * 1024 * 1024;

fn convert(frame: &RenderImage, plan: &Plan) -> Option<(Arc<RenderImage>, usize)> {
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
        let mut data = source.to_vec();
        plan.apply(&mut data);
        let image = RgbaImage::from_raw(
            size.width.0.try_into().ok()?,
            size.height.0.try_into().ok()?,
            data,
        )?;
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
}
impl Video {
    pub(crate) fn next(
        &mut self,
        incoming: Option<Arc<RenderImage>>,
        plan: Option<&Arc<Plan>>,
    ) -> Option<Arc<RenderImage>> {
        if let Some(data) = incoming {
            self.source = Some(data);
        } else if self.applied.as_ref() == plan {
            return None;
        }
        self.applied = plan.cloned();
        let frame = self.source.as_ref()?;
        if let Some(plan) = plan {
            convert(frame, plan).map(|v| v.0)
        } else {
            Some(frame.clone())
        }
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
            convert(&image, &key.1)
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
