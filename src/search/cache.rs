//! Search data lives only while a query is active. Keep lowercase cue text
//! for small shows, never hold the slide, assets or project alive.
use crate::Show;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Weak},
};

type Entry = (usize, Box<str>);
struct Record {
    show: Weak<Show>,
    rows: Box<[Entry]>,
    bytes: usize,
}
#[derive(Default)]
pub(super) struct Cache {
    by_address: HashMap<usize, Record>,
    used: usize,
}
const LIMIT: usize = 4 * 1024 * 1024;
fn key(s: &Arc<Show>) -> usize {
    Arc::as_ptr(s) as usize
}
impl Cache {
    #[cfg(test)]
    pub fn disabled() -> Self {
        Self {
            used: LIMIT,
            ..Self::default()
        }
    }
    pub fn refresh(&mut self, shows: &[Arc<Show>]) {
        if self.by_address.is_empty() {
            return;
        }
        let live: HashSet<_> = shows.iter().map(key).collect();
        self.by_address.retain(|k, v| {
            // Weak keeps the allocation's identity unique across revisions, even
            // when the previous snapshot is still reachable from Undo.
            if live.contains(k) && v.show.strong_count() > 0 {
                return true;
            }
            self.used -= v.bytes;
            false
        });
    }
    pub fn scan(&mut self, show: &Arc<Show>, mut inspect: impl FnMut(usize, &str)) {
        let id = key(show);
        if let Some(record) = self.by_address.get(&id) {
            for (i, line) in &record.rows {
                inspect(*i, line);
            }
            return;
        }
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        let mut bytes = std::mem::size_of::<Record>() + 128;
        for (i, c) in show.cues.iter().enumerate() {
            if !seen.insert(c.id.as_str()) {
                continue;
            }
            let line = format!("{} {} {}", c.group, c.text, c.notes).to_lowercase();
            inspect(i, &line);
            bytes = bytes.saturating_add(line.len() + std::mem::size_of::<Entry>() + 16);
            if bytes <= LIMIT - self.used {
                rows.push((i, line.into_boxed_str()));
            }
        }
        if bytes <= LIMIT - self.used {
            self.used += bytes;
            self.by_address.insert(
                id,
                Record {
                    show: Arc::downgrade(show),
                    rows: rows.into_boxed_slice(),
                    bytes,
                },
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{Arc, Cache, LIMIT, Show};
    #[test]
    fn oversized_cache_keeps_searching_and_eviction_releases_the_show() {
        let show = Arc::new(Show::new("One", &[("Intro", "Welcome")]));
        let mut cache = Cache {
            used: LIMIT,
            ..Default::default()
        };
        let mut found = 0;
        cache.scan(&show, |_, _| found += 1);
        assert_eq!(found, 1);
        assert!(cache.by_address.is_empty());
        cache.used = 0;
        cache.scan(&show, |_, _| {});
        assert!(cache.used > 0);
        let weak = Arc::downgrade(&show);
        drop(show);
        assert!(weak.upgrade().is_none());
        cache.refresh(&[]);
        assert_eq!(cache.used, 0);
    }
}
