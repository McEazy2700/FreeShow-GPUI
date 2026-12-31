//! A remote may request a list only for one explicitly shared, immutable
//! layout. Revocation invalidates both downloads and queued slide presses.
use crate::show::Show;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, RwLock, Weak};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub index: usize,
    pub caption: String,
}
struct Shared {
    source: Weak<Show>,
    revision: u64,
    json: Arc<str>,
}
#[derive(Clone, Default)]
pub(super) struct Navigator(Arc<RwLock<Option<Shared>>>);
impl Navigator {
    pub(super) fn revision(&self) -> Option<u64> {
        self.0.read().ok()?.as_ref().map(|x| x.revision)
    }
    fn clear_if(&self, test: impl FnOnce(&Shared) -> bool) {
        if let Ok(mut state) = self.0.write()
            && state.as_ref().is_some_and(test)
        {
            *state = None;
        }
    }
    pub(super) fn fetch(&self, revision: u64) -> Option<Arc<str>> {
        self.0
            .read()
            .ok()?
            .as_ref()
            .filter(|s| s.revision == revision)?
            .json
            .clone()
            .into()
    }
    fn publish(&self, show: &Arc<Show>) -> Result<()> {
        ensure!(
            show.cues.len() <= 5000,
            "The remote can list up to 5,000 slides"
        );
        let rows: Vec<_> = show
            .cues
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.disabled)
            .map(|(index, c)| {
                let mut caption: String = c.group.chars().take(24).collect();
                if !c.text.is_empty() {
                    if !caption.is_empty() {
                        caption.push_str("  •  ");
                    }
                    caption.extend(c.text.chars().take(64));
                }
                caption = caption.split_whitespace().collect::<Vec<_>>().join(" ");
                Entry { index, caption }
            })
            .collect();
        ensure!(!rows.is_empty(), "No enabled slides to share");
        let json = serde_json::to_string(&rows)?;
        ensure!(
            json.len() <= 990_000,
            "The slide list is too large for the remote"
        );
        let mut state = self.0.write().map_err(|_| anyhow::anyhow!("Remote busy"))?;
        *state = Some(Shared {
            source: Arc::downgrade(show),
            revision: uuid::Uuid::new_v4().as_u64_pair().0,
            json: json.into(),
        });
        Ok(())
    }
}
impl super::Remote {
    pub fn sharing(&self) -> bool {
        self.navigator.revision().is_some()
    }
    pub fn toggle_list(&self, show: &Arc<Show>) -> Result<()> {
        if self.sharing() {
            self.navigator.clear_if(|_| true);
            Ok(())
        } else {
            self.navigator.publish(show)
        }
    }
    pub fn reconcile(&self, show: &Arc<Show>) {
        self.navigator
            .clear_if(|s| !std::ptr::eq(s.source.as_ptr(), Arc::as_ptr(show)));
    }
    pub fn permits(&self, revision: u64, index: usize, show: &Arc<Show>) -> bool {
        self.navigator.0.read().is_ok_and(|state| {
            state.as_ref().is_some_and(|s| {
                revision == s.revision
                    && std::ptr::eq(s.source.as_ptr(), Arc::as_ptr(show))
                    && show.cues.get(index).is_some_and(|c| !c.disabled)
            })
        })
    }
}
