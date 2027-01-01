//! Bound retained data, not just the number of operator actions. Count each
//! immutable show and manifest once while its Arc lives in this stack. An
//! oversized project always keeps its most recent undo point.
use crate::{Cue, Layer, Selection, Show, V};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    mem::size_of,
    sync::Arc,
};

const STEPS: usize = 40;
const TARGET: usize = 96 * 1024 * 1024;
#[derive(Clone, Default)]
pub(super) struct History {
    stack: VecDeque<(Selection, usize)>,
    // The stack owns every allocation whose pointer is used as a key.
    shared: HashMap<usize, (usize, usize)>,
    bytes: usize,
}

fn json_size(v: &V) -> usize {
    match v {
        V::String(s) => s.capacity(),
        V::Array(a) => a.capacity() * size_of::<V>() + a.iter().map(json_size).sum::<usize>(),
        V::Object(m) => {
            m.len() * (size_of::<V>() + size_of::<String>() + 32)
                + m.iter()
                    .map(|(k, v)| k.capacity() + json_size(v))
                    .sum::<usize>()
        }
        _ => 0,
    }
}

fn show_size(s: &Show) -> usize {
    let mut bytes = size_of::<Show>()
        + s.key.capacity()
        + json_size(&s.data)
        + s.cues.capacity() * size_of::<Arc<Cue>>()
        + s.groups.capacity() * size_of::<usize>();
    let mut seen = HashSet::with_capacity(s.cues.len().min(4096));
    for cue in &s.cues {
        bytes += size_of::<Cue>() + cue.id.capacity() + cue.group.capacity() + cue.bg.capacity();
        // Layout repetitions share the render data and source text.
        if seen.insert(Arc::as_ptr(&cue.layers)) {
            bytes += cue.text.len() + cue.notes.len() + cue.layers.capacity() * size_of::<Layer>();
            for l in cue.layers.iter() {
                bytes += l.text.capacity()
                    + l.rich.run_bytes()
                    + l.family.as_ref().map_or(0, String::capacity);
            }
        }
    }
    bytes
}
impl History {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.stack.len()
    }
    pub fn clear(&mut self) {
        self.stack.clear();
        self.shared.clear();
        self.bytes = 0;
    }
    fn track<T>(&mut self, arc: &Arc<T>, estimate: impl FnOnce(&T) -> usize) {
        let entry = self
            .shared
            .entry(Arc::as_ptr(arc) as usize)
            .or_insert_with(|| {
                let size = estimate(arc);
                self.bytes += size;
                (0, size)
            });
        entry.0 += 1;
    }
    fn release<T>(&mut self, arc: &Arc<T>) {
        let key = Arc::as_ptr(arc) as usize;
        if let Some((count, size)) = self.shared.get_mut(&key) {
            *count -= 1;
            if *count == 0 {
                self.bytes -= *size;
                self.shared.remove(&key);
            }
        }
    }
    fn drop_count(&mut self, (entry, local): (Selection, usize)) -> Selection {
        let p = &entry.project;
        self.bytes -= local;
        for s in &p.shows {
            self.release(s);
        }
        for card in &p.overlays {
            self.release(card.history_document());
        }
        if let Some(m) = &p.interchange_data {
            self.release(m);
        }
        entry
    }
    pub fn pop(&mut self) -> Option<Selection> {
        let entry = self.stack.pop_back()?;
        Some(self.drop_count(entry))
    }
    pub fn push(&mut self, entry: Selection) {
        self.push_with_limit(entry, TARGET)
    }
    fn push_with_limit(&mut self, entry: Selection, limit: usize) {
        let p = &entry.project;
        let mut local = size_of::<Selection>()
            + p.name.capacity()
            + p.date.capacity()
            + p.agenda.capacity()
            + p.shows.capacity() * size_of::<Arc<Show>>()
            + p.overlays.capacity() * size_of::<crate::overlays::Card>()
            + (p.media.capacity() + p.audio.capacity()) * size_of::<std::path::PathBuf>();
        for path in p.media.iter().chain(&p.audio) {
            local += path.capacity();
        }
        for show in &p.shows {
            self.track(show, show_size);
        }
        if let Some(m) = &p.interchange_data {
            self.track(m, json_size);
        }
        for card in &p.overlays {
            self.track(card.history_document(), json_size);
            local += card.key.capacity();
        }
        self.bytes += local;
        self.stack.push_back((entry, local));
        while self.stack.len() > STEPS || self.bytes > limit && self.stack.len() > 1 {
            let old = self.stack.pop_front().unwrap();
            self.drop_count(old);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Project, json};
    fn state() -> Selection {
        let mut project = Project::empty();
        project.shows[0] = Arc::new(Show::new("Memo", &[("One", "A"), ("Two", "B")]));
        project.interchange_data = Some(Arc::new(json!({"manifest":{"name":"Meeting"}})));
        Selection {
            show: 0,
            cue: 0,
            project,
        }
    }
    #[test]
    fn shared_references_are_only_charged_once_and_release_in_any_order() {
        let a = state();
        let mut stack = History::default();
        let n = a.project.overlays.len() + 2;
        stack.push(a.clone());
        let single = stack.bytes;
        stack.push(a.clone());
        assert!(stack.bytes < single * 2);
        assert_eq!(stack.shared.len(), n);
        for _ in 0..60 {
            stack.push(a.clone());
        }
        assert_eq!(stack.len(), 40);
        let mut other = stack.clone();
        stack.clear();
        assert_eq!(stack.bytes, 0);
        assert_eq!(other.pop().unwrap().project.name, a.project.name);
        assert_eq!(other.len(), 39);
        while other.pop().is_some() {}
        assert!(other.shared.is_empty() && other.bytes == 0);
    }
    #[test]
    fn eviction_retains_latest_edit_even_when_show_exceeds_budget() {
        let mut a = state();
        let mut stack = History::default();
        stack.push(a.clone());
        let budget = stack.bytes * 2;
        a.cue = 1;
        Arc::make_mut(&mut a.project.shows[0]).data["memo"] = json!("A".repeat(budget));
        stack.push_with_limit(a.clone(), budget);
        assert_eq!(stack.len(), 1);
        let latest = stack.pop().unwrap();
        assert_eq!(latest.cue, 1);
        let mut redo = History::default();
        redo.push_with_limit(latest, 1);
        assert_eq!(
            redo.pop().unwrap().project.shows[0].data["memo"],
            a.project.shows[0].data["memo"]
        );
        assert!(redo.shared.is_empty() && redo.bytes == 0);
    }
}
