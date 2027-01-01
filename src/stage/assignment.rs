//! A stage can follow the operator's active design, use the built-in layout,
//! or stay pinned to one saved design independently of the other windows.
use super::{Cache, Designer, Desk, Kind, Layout, Snapshot};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Target {
    Follow,
    Builtin,
    Saved(String),
}
impl Target {
    pub(crate) fn validate(&self) -> Result<()> {
        if let Self::Saved(key) = self {
            ensure!(
                key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()),
                "Invalid stage layout reference"
            );
        }
        Ok(())
    }
}
impl Designer {
    pub(crate) fn follows_peer(&self) -> bool {
        self.link.followed().is_some()
    }
    pub(crate) fn choices(&self) -> impl Iterator<Item = (&str, &str)> {
        self.book
            .keys
            .iter()
            .zip(&self.book.layouts)
            .map(|(key, l)| (key.as_str(), l.name.as_str()))
    }
    pub(crate) fn available(&self, target: &Target) -> bool {
        match target {
            Target::Saved(key) => self.book.pinned(key).is_some(),
            _ => true,
        }
    }
    pub(crate) fn ensure_saved(&self, target: &Target) -> Result<()> {
        ensure!(
            self.available(target),
            "Stage layout unavailable. Choose a saved layout."
        );
        if matches!(target, Target::Saved(_)) {
            // Persist local IDs assigned to older books before referencing
            // them in displays.json. A failed write leaves routing untouched.
            if let Some(e) = &self.error {
                anyhow::bail!(e.clone());
            }
            self.book.write(&super::path())?;
        }
        Ok(())
    }
    fn layout(&self, target: &Target) -> Option<&Arc<Layout>> {
        match target {
            Target::Follow => self.book.active.and_then(|i| self.book.layouts.get(i)),
            Target::Builtin => None,
            Target::Saved(key) => self.book.pinned(key),
        }
    }
    pub(crate) fn uses_motion(&self, target: &Target) -> bool {
        if *target == Target::Follow {
            self.has_output()
        } else {
            self.layout(target).is_some_and(|l| l.has_output())
        }
    }
    pub(crate) fn pinned_timer(&self, target: &Target, id: Option<&str>) -> bool {
        matches!(target, Target::Saved(_))
            && self.layout(target).is_some_and(|l| {
                l.items.iter().any(|i| {
                    i.kind == Kind::Timer
                        && i.visible
                        && (id.is_none() || i.timer.is_none() || i.timer.as_deref() == id)
                })
            })
    }
}
impl Desk {
    pub(crate) fn stage_assignment(&self, target: &Target, cache: Cache) -> Option<Snapshot> {
        let layout = self.designer.layout(target)?;
        Some(self.stage_for(layout.clone(), cache))
    }
}
