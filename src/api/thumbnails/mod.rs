//! A controller can only read pixels reviewed by the operator. File access,
//! video decoding and PDF parsing are exclusive to the native picker flow.
mod panel;
mod prepare;
mod request;
#[cfg(test)]
mod tests;

use super::wire::Call;
use crate::{Desk, V, json};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, RenderImage, Window};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const MIB: usize = 1024 * 1024;
const MAX_ITEMS: usize = 16;
const MAX_SESSION: usize = 16 * MIB;
const MAX_DOCUMENT: usize = 8 * MIB;
const MAX_PAGE: usize = 352 * 1024;
const MAX_PAGES: usize = 64;
const EDGE: u32 = 480;
const REVIEW_TIME: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Image,
    Video,
    Pdf,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Pdf => "pdf",
        }
    }
}
struct Page {
    bytes: Vec<u8>,
    width: u32,
    height: u32,
}
struct Snapshot {
    key: String,
    path: PathBuf,
    name: String,
    kind: Kind,
    pages: Vec<Page>,
}
impl Snapshot {
    fn bytes(&self) -> usize {
        self.pages.iter().map(|p| p.bytes.len()).sum()
    }
    fn summary(&self) -> V {
        json!({"id":self.key,"name":self.name,"type":self.kind.name(),"pageCount":self.pages.len()})
    }
}
struct Review {
    snapshot: Snapshot,
    previews: Vec<Arc<RenderImage>>,
    current: usize,
}
impl Review {
    fn finish(self, w: &Window) -> Snapshot {
        let frames = self.previews;
        // GPUI can have outstanding atlas uploads when the card closes.
        w.on_next_frame(move |w, _| {
            w.on_next_frame(move |w, _| {
                w.on_next_frame(move |w, _| {
                    for image in frames {
                        let _ = w.drop_image(image);
                    }
                })
            })
        });
        self.snapshot
    }
}

#[derive(Default)]
pub(super) struct State {
    enabled: Vec<Arc<Snapshot>>,
    review: Option<Review>,
    pending: Option<Arc<AtomicBool>>,
    notice: String,
    busy: bool,
    last_resize: Option<Instant>,
    #[cfg(test)]
    probe: Option<tests::Probe>,
}
impl State {
    fn clear_review(&mut self, w: &Window) {
        if let Some(pending) = self.pending.take() {
            pending.store(true, Ordering::Release);
        }
        if let Some(review) = self.review.take() {
            review.finish(w);
        }
    }
    pub(super) fn stop(&mut self, w: &Window) {
        self.clear_review(w);
        *self = Self::default();
    }
    fn check_capacity(&self, item: &Snapshot) -> Result<()> {
        ensure!(
            self.enabled.len() < MAX_ITEMS,
            "Revoke another thumbnail first"
        );
        ensure!(
            self.enabled
                .iter()
                .all(|s| s.key != item.key && s.path != item.path),
            "This copy is already shared. Revoke it to replace it."
        );
        ensure!(
            item.bytes() <= MAX_DOCUMENT
                && self.enabled.iter().map(|s| s.bytes()).sum::<usize>() + item.bytes()
                    <= MAX_SESSION,
            "Thumbnail limit reached. Revoke another copy first."
        );
        Ok(())
    }
    fn share(&mut self, key: &str, w: &Window) -> Result<()> {
        let review = self.review.as_ref().context("Choose a thumbnail")?;
        ensure!(review.snapshot.key == key, "Review changed");
        self.check_capacity(&review.snapshot)?;
        let item = self.review.take().unwrap().finish(w);
        self.enabled.push(Arc::new(item));
        self.notice = "Snapshot shared until revoked or the local API stops.".into();
        Ok(())
    }
    fn revoke(&mut self, key: &str) {
        self.enabled.retain(|s| s.key != key);
        self.notice = "Thumbnail revoked".into();
    }
    fn items(&self) -> V {
        V::Array(self.enabled.iter().map(|s| s.summary()).collect())
    }
    fn approved(&self, s: &Arc<Snapshot>) -> bool {
        self.enabled.iter().any(|v| Arc::ptr_eq(v, s))
    }
}

pub(super) fn handles(data: &V) -> bool {
    matches!(
        data["action"].as_str(),
        Some("get_thumbnail" | "get_pdf_thumbnails" | "get_thumbnail_items")
    )
}
fn error() -> V {
    // Do not distinguish an unapproved file, an invalid path or a stale ID.
    json!({"status":400,"error":"Use an approved thumbnail ID and bounded options, or retry later"})
}
impl Desk {
    fn thumbnails_available(&self) -> bool {
        !self.locked && self.page != "Edit" && self.api_running()
    }
    pub(super) fn queue_thumbnail_request(
        &mut self,
        call: Call,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.thumbnails_available() || Instant::now() >= call.deadline {
            let _ = call.reply.try_send(Some(error()));
            return;
        }
        if call.data["action"] == "get_thumbnail_items" {
            let answer = if call.data.as_object().is_some_and(|v| v.len() == 1) {
                json!({"action":"get_thumbnail_items","data":self.api.thumbnails.items()})
            } else {
                error()
            };
            let _ = call.reply.try_send(Some(answer));
            return;
        }
        let generation = self.api_generation();
        let state = &mut self.api.thumbnails;
        let Ok(job) = state.request(&call.data) else {
            let _ = call.reply.try_send(Some(error()));
            return;
        };
        let source = job.source.clone();
        state.busy = true;
        let task = cx.background_executor().spawn(async move {
            std::panic::catch_unwind(|| job.render(call.deadline))
                .ok()
                .and_then(Result::ok)
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |d, _, _| {
                if d.api_generation() != generation {
                    return;
                }
                d.api.thumbnails.busy = false;
                let current = Instant::now() < call.deadline
                    && d.thumbnails_available()
                    && d.api.thumbnails.approved(&source);
                let answer = result.filter(|_| current).unwrap_or_else(error);
                let _ = call.reply.try_send(Some(answer));
            });
        })
        .detach();
    }
}
