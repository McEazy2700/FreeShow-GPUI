//! Only a reviewed, unchanged snapshot can be committed. Identity and
//! recurrence replacement use the same merge as the local ICS importer.
use super::{client::Link, ical, model::*};
use anyhow::{Result, ensure};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub(super) type Owned = Arc<HashMap<String, Event>>;
pub(super) struct Source {
    pub link: Arc<Link>,
    // Session-only provenance, never serialized. A UID in another
    // calendar is not enough to claim ownership of an existing event.
    pub owned: Owned,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Change {
    Add(usize),
    Update(usize, usize),
    Override(usize),
    Missing(usize),
}
pub(super) struct Review {
    pub link: Arc<Link>,
    pub before: Library,
    pub after: Library,
    pub changes: Vec<Change>,
    pub counts: [usize; 4],
    pub equal: usize,
    pub skipped: usize,
    pub cleanup: bool,
    pub page: usize,
    managed: HashSet<String>,
}
fn is_owned(previous: &Owned, e: &Event) -> bool {
    previous.get(&e.id).is_some_and(|prior| {
        prior == e
            && prior
                .source
                .as_ref()
                .zip(e.source.as_ref())
                .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    })
}
impl Review {
    pub fn new(
        link: Arc<Link>,
        before: Library,
        previous: Owned,
        events: Vec<Event>,
    ) -> Result<Self> {
        ensure!(
            !events.is_empty()
                && events
                    .iter()
                    .all(|e| e.action == Trigger::Notice && e.source.is_some()),
            "Only imported, inactive calendar events are accepted"
        );
        let received = events.len();
        let mut protect = events
            .iter()
            .filter_map(|e| Some(e.source.as_ref()?.uid.clone()))
            .collect::<HashSet<_>>();
        let (mut after, (added, updated)) = ical::checked_merge(&before, events)?;
        after
            .validate()
            .map_err(|_| anyhow::anyhow!("Invalid merged calendar. Nothing imported."))?;
        let mut changes = vec![];
        let mut managed = HashSet::new();
        let mut counts = [0; 4];
        let old = before
            .events
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.as_str(), i))
            .collect::<HashMap<_, _>>();
        for e in &before.events {
            if is_owned(&previous, e) {
                managed.insert(e.id.clone());
            } else if let Some(s) = &e.source {
                // Never remove only part of a missing series if one of its
                // occurrences has been edited or came from another import.
                protect.insert(s.uid.clone());
            }
        }
        let mut retained = HashSet::new();
        for (i, e) in after.events.iter_mut().enumerate() {
            retained.insert(e.id.clone());
            if let Some(&j) = old.get(e.id.as_str()) {
                let original = &before.events[j];
                if original != e {
                    ensure!(original.source.is_some(), "Local event conflict");
                    changes.push(Change::Update(j, i));
                    counts[1] += 1;
                } else {
                    // Keep source object identity for unchanged imports and
                    // unrelated feeds, including subsequent local updates.
                    e.source = original.source.clone();
                    if managed.contains(&e.id)
                        && e.source.as_ref().is_some_and(|s| !protect.contains(&s.uid))
                    {
                        changes.push(Change::Missing(j));
                        counts[3] += 1;
                    }
                }
            } else {
                managed.insert(e.id.clone());
                changes.push(Change::Add(i));
                counts[0] += 1;
            }
        }
        for (j, e) in before.events.iter().enumerate() {
            if !retained.contains(&e.id) {
                ensure!(
                    e.source.as_ref().is_some_and(|s| s.original.is_some()),
                    "Unexpected calendar removal"
                );
                changes.push(Change::Override(j));
                counts[2] += 1;
            }
        }
        let equal = updated.saturating_sub(counts[1]);
        Ok(Self {
            before,
            after,
            changes,
            counts,
            equal,
            skipped: received.saturating_sub(added + updated),
            link,
            page: 0,
            cleanup: false,
            managed,
        })
    }
    pub fn removed(&self) -> usize {
        self.counts[2] + if self.cleanup { self.counts[3] } else { 0 }
    }
    fn removals(&self) -> HashSet<&str> {
        self.changes
            .iter()
            .filter_map(|op| match *op {
                Change::Missing(j) if self.cleanup => Some(self.before.events[j].id.as_str()),
                Change::Override(j) => Some(self.before.events[j].id.as_str()),
                _ => None,
            })
            .collect()
    }
    pub fn verify(&self, current: &Library, extra: &[TimerSpec]) -> Result<()> {
        ensure!(
            self.before == *current,
            "Calendar changed during review. Download a fresh preview."
        );
        let gone = self.removals();
        ensure!(
            !current.timers.iter().chain(extra).any(
                |timer| matches!(&timer.target,Target::Event(key) if gone.contains(key.as_str()))
            ),
            "A timer counts down to a removed event. Keep missing events or change the timer first."
        );
        Ok(())
    }
    pub fn prepare(mut self) -> (Library, Source) {
        if self.cleanup {
            let gone = self
                .removals()
                .into_iter()
                .map(str::to_owned)
                .collect::<HashSet<_>>();
            self.after.events.retain(|e| !gone.contains(&e.id));
        }
        let owned = self
            .after
            .events
            .iter()
            .filter(|e| self.managed.contains(&e.id))
            .map(|e| (e.id.clone(), e.clone()))
            .collect();
        (
            self.after,
            Source {
                link: self.link,
                owned: Arc::new(owned),
            },
        )
    }
}
