//! All audience outputs share one ticket per live take. A ticket counts only
//! when GPUI paints the audience frame, after per-display masking, reveal and
//! style application. Operator thumbnails, still exports and stage views
//! never install this observer.
use super::{Panel, model::Entry};
use crate::{Desk, Screen, Show, transition::Pose};
use gpui::{Div, WeakEntity, canvas, prelude::*};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(crate) struct Ticket {
    generation: u64,
    serial: u64,
    occurrence: String,
    cue: String,
    row: Option<Entry>,
    allowed: Vec<usize>,
    claimed: AtomicBool,
}
impl Panel {
    pub(super) fn ticket(&mut self, s: &Show, index: usize) -> Option<Arc<Ticket>> {
        let cue = s.cues.get(index)?;
        if !self.enabled
            || cue.disabled
            || s.data["private"] == true
            || s.data["origin"] == "scripture"
            || s.key.is_empty()
            || s.key.len() > 1024
            || cue.id.len() > 1024
        {
            return None;
        }
        let slide = &s.data["slides"][&cue.id];
        if slide["private"] == true {
            return None;
        }
        let allowed = cue
            .layers
            .iter()
            .filter_map(|layer| {
                let item = &slide["items"][layer.item];
                (layer.editable
                    && layer.widget.is_none()
                    && layer.camera.is_none()
                    && layer.image.is_none()
                    && layer.video.is_none()
                    && item["private"] != true
                    && matches!(item["type"].as_str(), None | Some("" | "text")))
                .then_some(layer.item)
            })
            .collect::<Vec<_>>();
        if allowed.is_empty() {
            return None;
        }
        let row = Entry::from_show(s).filter(|e| !self.songs_only || e.song(s));
        self.serial = self.serial.wrapping_add(1);
        Some(Arc::new(Ticket {
            generation: self.generation,
            serial: self.serial,
            occurrence: s.key.clone(),
            cue: cue.id.clone(),
            row,
            allowed,
            claimed: AtomicBool::new(false),
        }))
    }
    pub(super) fn presented(&mut self, t: &Ticket, time: i64) -> bool {
        if !self.enabled || self.generation != t.generation || t.serial <= self.last_serial {
            return false;
        }
        self.last_serial = t.serial;
        if self.last.as_deref() == Some(t.occurrence.as_str()) {
            return false;
        }
        self.last = Some(t.occurrence.clone());
        let Some(mut entry) = t.row.clone() else {
            return false;
        };
        entry.time = time;
        Arc::make_mut(&mut self.log).add(Arc::new(entry));
        self.save_log();
        true
    }
}

impl Ticket {
    pub(super) fn visible(&self, scene: &Screen, w: f32) -> bool {
        let Some(cue) = &scene.current else {
            return false;
        };
        if scene.hide_text
            || scene.scripture
            || cue.id != self.cue
            || cue.disabled
            || w <= 1.
            || !scene
                .position
                .as_ref()
                .is_some_and(|(k, _)| *k == self.occurrence)
        {
            return false;
        }
        let change = scene
            .item_visibility
            .filter(|v| v.enter && v.change.active())
            .map(|v| v.change)
            .or_else(|| scene.change.filter(|c| c.active()));
        let progress = change.map(|c| (c, c.elapsed()));
        let (width, left, top) = scene
            .spot
            .as_ref()
            .and_then(|s| s.zoom(w))
            .unwrap_or((w, 0., 0.));
        let height = scene.canvas.height(width);
        cue.layers.iter().any(|l| {
            if l.text.trim().is_empty()
                || l.panel.as_ref().is_some_and(|p| p.opacity <= 0.)
                || !self.allowed.contains(&l.item)
            {
                return false;
            }
            let pose = match (progress, &l.timing) {
                (Some((c, ms)), Some(timing)) => timing.pose(c.text, ms, true, c.between),
                (Some((c, ms)), None) => c.text.poses(ms).1,
                _ => Some(Pose::REST),
            };
            let Some(p) = pose.filter(|p| p.opacity > 0. && p.scale > 0.) else {
                return false;
            };
            let [x, y, bw, bh] = l.bounds.map(|v| v * width * p.scale / 1920.);
            let center = (1. - p.scale) * 0.5;
            let x = left + x + width * (p.left + center);
            let y = top * scene.canvas.y_factor() + y + height * (p.top + center);
            x < w && y < scene.canvas.height(w) && x + bw > 0. && y + bh > 0.
        })
    }
}

pub(crate) fn observe(frame: Div, scene: &Screen, w: f32, desk: &WeakEntity<Desk>) -> Div {
    let Some(t) = scene.usage.as_ref() else {
        return frame;
    };
    if t.claimed.load(Ordering::Relaxed) || !t.visible(scene, w) {
        return frame;
    }
    let t = t.clone();
    let desk = desk.clone();
    frame.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                if !window.content_mask().bounds.intersects(&bounds)
                    || t.claimed.swap(true, Ordering::Relaxed)
                {
                    return;
                }
                let time = chrono::Utc::now().timestamp_millis();
                cx.defer(move |cx| {
                    let _ = desk.update(cx, |d, cx| {
                        if d.usage.presented(&t, time) && d.page == "Usage" {
                            d.usage.refresh();
                            cx.notify();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}

impl Desk {
    pub(crate) fn stage_usage(&mut self, n: usize) {
        if !self.usage.enabled
            || self.page == "Edit"
            || !self
                .outputs
                .iter()
                .enumerate()
                .any(|(i, o)| o.is_some() && !self.displays.is_stage(i))
        {
            return;
        }
        let s = &self.selection.project.shows[self.selection.show];
        if let Some(meta) = self.selection.project.interchange_data.as_deref() {
            let entry = &meta["entries"][&s.key]["entry"];
            if entry["private"] == true
                || entry["type"]
                    .as_str()
                    .is_some_and(|k| !matches!(k, "" | "show"))
            {
                return;
            }
        }
        self.screen.usage = self.usage.ticket(s, n);
    }
}
