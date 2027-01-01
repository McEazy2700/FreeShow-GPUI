//! The UI counts from the front, but the .show array paints back to front.
//! Always use raw indices, not item IDs (optional, sometimes duplicated), or
//! the filtered positions in Cue::layers (hidden items are omitted there).
use crate::{
    Cue, Show, V,
    position::{validate, writable},
};
use anyhow::{Result, ensure};
use std::collections::BTreeSet;

pub(super) fn source<'a>(s: &'a Show, cue: &Cue) -> &'a [V] {
    s.data["slides"][&cue.id]["items"]
        .as_array()
        .map_or(&[], Vec::as_slice)
}

pub(super) fn editable(item: &V, cue: &Cue, id: usize) -> bool {
    item.is_object() && writable(item) && cue.layers.binary_search_by_key(&id, |l| l.item).is_ok()
}

#[derive(Clone, Copy)]
pub(super) enum DropAt {
    Gap(usize),
    Front,
    Back,
    Forward,
    Backward,
}

#[derive(Debug)]
pub(super) struct Order {
    len: usize,
    slots: Vec<usize>,
    sources: Vec<usize>,
    pub(super) selected: BTreeSet<usize>,
    pub(super) primary: usize,
}

impl Order {
    pub(super) fn plan(
        show: &Show,
        cue: &Cue,
        ids: &BTreeSet<usize>,
        primary: usize,
        at: DropAt,
    ) -> Result<Option<Self>> {
        validate(show, cue)?;
        let items = source(show, cue);
        let slots = cue
            .layers
            .iter()
            .map(|l| l.item)
            .filter(|&i| items.get(i).is_some_and(|v| v.is_object() && writable(v)))
            .collect::<Vec<_>>();
        ensure!(slots.windows(2).all(|p| p[0] < p[1]), "Invalid layer order");
        ensure!(
            ids.contains(&primary) && ids.iter().all(|id| slots.binary_search(id).is_ok()),
            "Choose visible, unlocked layers"
        );
        let len = items.len();
        let mut sources = slots
            .iter()
            .copied()
            .filter(|i| !ids.contains(i))
            .collect::<Vec<_>>();
        // A gap is an insertion boundary in the original source. A drop on
        // either half of a row has an unambiguous before/after destination.
        let gap = match at {
            DropAt::Gap(gap) => gap,
            DropAt::Front => len,
            DropAt::Back => 0,
            DropAt::Forward => {
                let last = *ids.last().expect("contains primary");
                let Some(&neighbor) = sources.iter().find(|&&n| n > last) else {
                    return Ok(None);
                };
                neighbor + 1
            }
            DropAt::Backward => {
                let first = *ids.first().expect("contains primary");
                let Some(&neighbor) = sources.iter().rev().find(|&&n| n < first) else {
                    return Ok(None);
                };
                neighbor
            }
        };
        ensure!(gap <= len, "Drop target no longer available");
        let start = sources.partition_point(|&i| i < gap);
        sources.splice(start..start, ids.iter().copied());
        if slots == sources {
            return Ok(None);
        }
        let selected = slots[start..start + ids.len()].iter().copied().collect();
        let primary = slots[start + ids.range(..primary).count()];
        Ok(Some(Self {
            len,
            slots,
            sources,
            selected,
            primary,
        }))
    }

    pub(super) fn apply(&self, show: &mut Show, cue: &Cue) -> Result<()> {
        let current = source(show, cue);
        ensure!(
            current.len() == self.len,
            "Apply the new item before rearranging layers"
        );
        ensure!(
            self.slots.iter().all(|&id| editable(&current[id], cue, id)),
            "The selected layers have changed"
        );
        let items = show.data["slides"][&cue.id]["items"]
            .as_array_mut()
            .ok_or_else(|| anyhow::anyhow!("Missing items"))?;
        // Never recreate an Item from its rendered Layer. Move the original
        // values so actions, bindings and unsupported fields stay intact.
        let values = self
            .sources
            .iter()
            .map(|&i| items[i].take())
            .collect::<Vec<_>>();
        for (&i, value) in self.slots.iter().zip(values) {
            items[i] = value;
        }
        Ok(())
    }
}
