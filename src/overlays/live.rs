#[path = "../scenes/stack.rs"]
mod scene_stack;
use super::{Arc, Card};
use crate::transition::{Take, Transition};
use crate::{Desk, Screen, screen::items};
use anyhow::{Result, ensure};
use gpui::{Div, WindowTextSystem, prelude::*};
use std::time::Instant;

#[derive(Clone)]
struct Active {
    start: Instant,
    card: Card,
    dynamic: Option<Arc<crate::Cue>>,
    expires: Option<Instant>,
    entrance: Option<Take>,
}
#[derive(Clone, Default)]
pub(crate) struct Stack(Arc<Vec<Active>>);
impl Stack {
    pub(crate) fn api_ids(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|layer| layer.card.api_id())
    }
    pub(crate) fn empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(super) fn contains(&self, key: &str) -> bool {
        self.0.iter().any(|a| a.card.key == key)
    }
    pub(crate) fn ticking(&self) -> bool {
        self.0.iter().any(|a| {
            a.dynamic.is_some()
                || a.card
                    .cue
                    .layers
                    .iter()
                    .any(|l| l.widget.as_ref().is_some_and(|w| w.ticking()))
        })
    }
    // Overlay transitions have their own origin. A later slide change must not
    // restart a name strip or a delayed title which is already on screen.
    pub(crate) fn moving(&self) -> bool {
        self.0.iter().any(|a| {
            a.entrance.is_some_and(|change| {
                let elapsed = change.elapsed();
                elapsed < change.item_end
                    && a.card
                        .cue
                        .layers
                        .iter()
                        .filter_map(|l| l.timing.as_ref())
                        .any(|t| t.changing(change.text, elapsed, true, false))
            })
        })
    }
    fn summary(&self) -> String {
        // The stage message is cloned with each output. Limit this text-only
        // summary without truncating any item in the visual overlays.
        const LIMIT: usize = 64 * 1024;
        let mut text = String::new();
        for label in self
            .0
            .iter()
            .map(|a| a.card.cue.text.as_str())
            .filter(|s| !s.is_empty())
        {
            if !text.is_empty() {
                text.push('\n');
            }
            if text.len() + label.len() > LIMIT {
                let mut remaining = LIMIT.saturating_sub(text.len());
                while !label.is_char_boundary(remaining) {
                    remaining -= 1;
                }
                text.push_str(&label[..remaining]);
                text.push('…');
                break;
            }
            text.push_str(label);
        }
        text
    }
    fn activate(&mut self, card: &Card, toggle: bool, now: Instant) -> Result<()> {
        ensure!(
            !card.cue.layers.is_empty(),
            "Overlay has no supported items"
        );
        let active = Arc::make_mut(&mut self.0);
        let cut = Transition::read(&serde_json::json!({"type":"none"}), false);
        let item_end = card
            .cue
            .layers
            .iter()
            .filter_map(|l| l.timing.as_ref())
            .map(|t| t.end(cut, true, false))
            .max()
            .unwrap_or_default();
        let next = Active {
            start: now,
            entrance: (item_end > 0).then_some(Take {
                start: now,
                media: cut,
                text: cut,
                item_end,
                between: false,
                prior_ms: 0,
            }),
            card: card.clone(),
            dynamic: (card.cue.text.contains('{') || crate::indicators::present(&card.cue))
                .then(|| card.cue.clone()),
            expires: card.duration().and_then(|t| now.checked_add(t)),
        };
        if let Some(i) = active.iter().position(|a| a.card.key == card.key) {
            if toggle {
                active.remove(i);
            } else {
                active[i] = next;
            }
        } else {
            ensure!(active.len() < 64, "Up to 64 active overlays");
            active.push(next);
        }
        Ok(())
    }
    pub(crate) fn draw(
        &self,
        mut view: Div,
        under: bool,
        width: f32,
        canvas: crate::styles::Canvas,
        fonts: &WindowTextSystem,
    ) -> Div {
        for pinned in self.0.iter().filter(|a| a.card.under() == under) {
            let progress = pinned
                .entrance
                .filter(|t| t.active())
                .map(|t| (t, t.elapsed(), true));
            let w = width.min(canvas.height(width) * 16. / 9.);
            view = view.child(
                items(
                    &pinned.card.cue,
                    w,
                    Default::default(),
                    false,
                    false,
                    fonts,
                    progress,
                    Some(pinned.start),
                )
                .left(gpui::px((width - w) * 0.5))
                .top(gpui::px((canvas.height(width) - w * 9. / 16.) * 0.5)),
            );
        }
        view
    }
}
impl Screen {
    pub(crate) fn clear_overlays(&mut self, force: bool) {
        if force {
            self.overlay_layers = Default::default();
        } else {
            Arc::make_mut(&mut self.overlay_layers.0).retain(|a| a.card.locked());
        }
        self.overlay = self.overlay_layers.summary();
    }
    pub(crate) fn expire_overlays(&mut self, now: Instant) -> bool {
        let running = |a: &Active| a.expires.is_none_or(|end| end > now);
        let complete = |a: &Active| a.entrance.is_some_and(|t| !t.active());
        let expired = !self.overlay_layers.0.iter().all(running);
        let finished = self.overlay_layers.0.iter().any(complete);
        if !expired && !finished {
            return self.overlay_layers.moving();
        }
        let active = Arc::make_mut(&mut self.overlay_layers.0);
        active.retain(running);
        for a in active.iter_mut().filter(|a| complete(a)) {
            a.entrance = None;
        }
        if !expired {
            return true;
        }
        self.overlay = self.overlay_layers.summary();
        true
    }
    pub(super) fn set_overlay(&mut self, card: &Card, toggle: bool, now: Instant) -> Result<()> {
        self.overlay_layers.activate(card, toggle, now)?;
        self.overlay = self.overlay_layers.summary();
        Ok(())
    }
}
impl Desk {
    pub(crate) fn refresh_dynamic_overlays(&mut self) {
        let mut stack = self.screen.overlay_layers.clone();
        let mut changed = false;
        for i in 0..stack.0.len() {
            let item = &stack.0[i];
            let Some(original) = &item.dynamic else {
                continue;
            };
            let display = self.dynamic_overlay(original);
            if display.text != item.card.cue.text || crate::indicators::present(original) {
                Arc::make_mut(&mut stack.0)[i].card.cue = display;
                changed = true;
            }
        }
        if changed {
            self.screen.overlay = stack.summary();
            self.screen.overlay_layers = stack;
        }
    }
    pub(crate) fn overlay_cue(&mut self, n: usize) {
        let show = self.show();
        let Some(cue) = show.cues.get(n) else {
            return;
        };
        let Some(keys) = show.options(cue)["overlays"].as_array() else {
            return;
        };
        let mut missing = false;
        let cards = keys
            .iter()
            .take(64)
            .filter_map(|key| {
                let card = self
                    .project()
                    .overlays
                    .iter()
                    .find(|c| key.as_str() == Some(c.key.as_str()));
                missing |= card.is_none();
                card.cloned()
            })
            .collect::<Vec<_>>();
        if keys.len() > 64 || missing {
            self.status = "Review missing or excessive slide overlays".into();
        }
        let now = Instant::now();
        for card in cards {
            if let Err(e) = self.screen.set_overlay(&card, false, now) {
                self.status = e.to_string();
            }
        }
    }
    pub(crate) fn toggle_overlay(&mut self, i: usize) -> Result<()> {
        ensure!(!self.locked, "Unlock output first");
        let Some(card) = self.project().overlays.get(i).cloned() else {
            anyhow::bail!("Missing overlay")
        };
        self.screen.set_overlay(&card, true, Instant::now())
    }
}

impl Desk {
    /// Native project references to an overlay are not independent slides.
    /// Keep the current program and background when taking one of these.
    pub(crate) fn take_overlay_entry(&mut self, n: usize) -> bool {
        let show = self.show();
        if !show.data["timestamps"]["modified"].is_null() {
            return false;
        }
        let Some(meta) = self.project().interchange_data.as_deref() else {
            return false;
        };
        let reference = &meta["entries"][&show.key]["entry"];
        if reference["type"] != "overlay" {
            return false;
        }
        let card = self
            .project()
            .overlays
            .iter()
            .find(|c| reference["id"].as_str() == Some(c.key.as_str()))
            .cloned();
        self.selection.cue = n;
        if let Some(card) = card {
            if let Err(e) = self.screen.set_overlay(&card, true, Instant::now()) {
                self.status = e.to_string();
            }
        } else {
            self.status = "Missing project overlay".into();
        }
        self.reveal();
        true
    }
}
