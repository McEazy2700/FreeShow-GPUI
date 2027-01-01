//! Display duration is a visibility window, independent of the exit delay.
//! Keep deadlines outside the show so snapshots and linked repeats stay immutable.
use crate::{Cue, Screen};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub(crate) struct Expiry {
    deadlines: BTreeMap<usize, Instant>,
    next: Option<Instant>,
}

impl Expiry {
    fn filter(&self, current: &mut Arc<Cue>, now: Instant) -> bool {
        let visible = |l: &crate::Layer| self.deadlines.get(&l.item).is_none_or(|at| *at > now);
        if current.layers.iter().all(&visible) {
            return false;
        }
        let cue = Arc::make_mut(current);
        Arc::make_mut(&mut cue.layers).retain(visible);
        cue.text = cue
            .layers
            .iter()
            .filter(|l| l.panel.as_ref().is_none_or(|p| p.opacity > 0.))
            .filter_map(crate::table::plain)
            .collect::<Vec<_>>()
            .join("\n")
            .into();
        true
    }
}

impl Screen {
    /// Called after a take, reveal or dynamic refresh supplies the full visible
    /// subset. Preserve expired entries across refreshes. Stepping backwards
    /// past a click reveal removes that entry, so the next click can re-arm it.
    pub(crate) fn sync_durations(&mut self, retake: bool, now: Instant) {
        let previous = self.expiry.take().filter(|_| !retake);
        let Some(cue) = &mut self.current else { return };
        let mut expiry = Expiry::default();
        let mut expired = false;
        for l in cue.layers.iter() {
            let Some(t) = &l.timing else { continue };
            if t.display_ms == 0 {
                continue;
            }
            let at = previous
                .as_ref()
                .and_then(|old| old.deadlines.get(&l.item).copied())
                .unwrap_or_else(|| now + Duration::from_millis(t.display_ms.into()));
            expiry.deadlines.insert(l.item, at);
            if at > now {
                expiry.next = Some(expiry.next.map_or(at, |other| other.min(at)));
            } else {
                expired = true;
            }
        }
        if expiry.deadlines.is_empty() {
            return;
        }
        if expired {
            expiry.filter(cue, now);
        }
        self.expiry = Some(Arc::new(expiry));
    }
    pub(crate) fn expire_items(&mut self, now: Instant) -> bool {
        let Some(clock) = &mut self.expiry else {
            return false;
        };
        if clock.next.is_none_or(|next| now < next) {
            return false;
        }
        let Some(cue) = &mut self.current else {
            self.expiry = None;
            return false;
        };
        let changed = clock.filter(cue, now);
        let next = clock
            .deadlines
            .values()
            .copied()
            .filter(|at| *at > now)
            .min();
        // Only the owner advances the clock. Output clones keep the original
        // deadline table and never start a new timer when they repaint.
        Arc::make_mut(clock).next = next;
        changed
    }
}
