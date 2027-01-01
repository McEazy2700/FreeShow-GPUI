//! Build once per show revision. Distinct source slides receive numbers,
//! while repeated layout occurrences receive separate parenthesized suffixes.
use super::*;
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

struct Label {
    text: String,
    color: u32,
    shortcut: Option<char>,
    occurrences: usize,
}
#[derive(Default)]
pub(super) struct Index {
    owner: Weak<Show>,
    labels: Vec<Label>,
    order: Vec<(usize, usize)>,
    keys: HashMap<char, Vec<usize>>,
}
impl Index {
    pub(super) fn new(show: &Arc<Show>, rules: &Rules) -> Self {
        let mut index = Self {
            owner: Arc::downgrade(show),
            ..Self::default()
        };
        let presets: HashMap<_, _> = rules.groups.iter().map(|g| (g.id.as_str(), g)).collect();
        let mut sources = HashMap::new();
        let mut totals = HashMap::<String, usize>::new();
        let mut assigned = HashSet::new();
        for (i, c) in show.cues.iter().enumerate() {
            if !c.disabled
                && let Some(key) = string(&show.options(c)["actions"]["slide_shortcut"]["key"])
                    .chars()
                    .next()
            {
                assigned.extend(key.to_lowercase());
            }
            if c.child {
                continue;
            }
            let src = *sources.entry(&c.id).or_insert_with(|| {
                let preset = presets.get(string(&show.data["slides"][&c.id]["globalGroup"]));
                let text = preset.map_or_else(|| c.group.clone(), |g| g.label());
                *totals.entry(text.clone()).or_default() += 1;
                index.labels.push(Label {
                    text,
                    color: preset.map_or(c.accent, |g| g.rgb()),
                    shortcut: preset.and_then(|g| g.shortcut),
                    occurrences: 0,
                });
                index.labels.len() - 1
            });
            let label = &mut index.labels[src];
            label.occurrences += 1;
            index.order.push((src, label.occurrences));
            if !c.disabled
                && let Some(ch) = label.shortcut.and_then(|k| k.to_lowercase().next())
            {
                index.keys.entry(ch).or_default().push(i);
            }
        }
        index.keys.retain(|key, _| !assigned.contains(key));
        if rules.numbers {
            let mut sequence = HashMap::<String, usize>::new();
            for label in &mut index.labels {
                if label.text != "." && !label.text.is_empty() && totals[&label.text] > 1 {
                    let n = sequence.entry(label.text.clone()).or_default();
                    *n += 1;
                    label.text.push_str(&format!(" {n}"));
                }
            }
        }
        index
    }
    pub(super) fn target(&self, key: char, live: Option<usize>, reverse: bool) -> Option<usize> {
        let hits = self.keys.get(&key)?;
        let hit = if reverse {
            let end = live.map_or(hits.len(), |n| hits.partition_point(|&i| i < n));
            hits.get(end.wrapping_sub(1)).or_else(|| hits.last())
        } else {
            let next = live.map_or(0, |n| hits.partition_point(|&i| i <= n));
            hits.get(next).or_else(|| hits.first())
        };
        hit.copied()
    }
    pub(super) fn caption(
        &self,
        show: &Show,
        i: usize,
        numbers: bool,
    ) -> (String, u32, Option<char>) {
        let c = &show.cues[i];
        let (source, n) = self.order[c.index];
        let label = &self.labels[source];
        let text = if numbers && label.occurrences > 1 && label.text != "." {
            format!("{} ({n})", label.text)
        } else {
            label.text.clone()
        };
        (text, label.color, label.shortcut.filter(|_| !c.child))
    }
}
impl Desk {
    fn with_group_index<T>(&self, f: impl FnOnce(&Index, Option<usize>) -> T) -> T {
        let show = &self.project().shows[self.selection.show];
        let mut index = self.groups.cache.borrow_mut();
        if !index.owner.ptr_eq(&Arc::downgrade(show)) {
            *index = Index::new(show, &self.groups.rules);
        }
        let live = self
            .screen
            .position
            .as_ref()
            .filter(|(key, _)| key == &show.key)
            .map(|(_, n)| *n);
        f(&index, live)
    }
    pub(crate) fn group_target(&self, key: char, reverse: bool) -> Option<usize> {
        self.with_group_index(|index, live| index.target(key, live, reverse))
    }
    pub(crate) fn group_caption(&self, n: usize) -> (String, u32) {
        self.with_group_index(|index, live| {
            let rules = &self.groups.rules;
            let (mut text, color, key) = index.caption(self.show(), n, rules.numbers);
            if rules.preview
                && let Some(ch) = key
                && let Some(lower) = ch.to_lowercase().next()
                && index.target(lower, live, false) == Some(n)
                && !self.operator_uses_letter(lower)
            {
                text.push_str(&format!("  [{ch}]"));
            }
            (text, color)
        })
    }
}
