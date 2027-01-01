//! Native Edit layer shelf. The editor uses immutable Show snapshots so that
//! a pending drag can be rejected when the selected show or occurrence changes.
mod order;
#[cfg(test)]
mod tests;
mod view;

use crate::{
    Desk, Editor, Show, json,
    position::{protected_intact, validate},
};
use anyhow::{Result, ensure};
use gpui::{Context, FocusHandle, ScrollHandle, ScrollStrategy, UniformListScrollHandle, Window};
use order::{DropAt, Order, editable, source};
use std::{
    collections::BTreeSet,
    sync::{Arc, Weak},
};

#[derive(Default)]
pub(crate) struct Shelf {
    pub(crate) open: bool,
    pub(crate) body_scroll: ScrollHandle,
    scroll: UniformListScrollHandle,
}

#[derive(Clone)]
struct Moving {
    document: Weak<Show>,
    editor: FocusHandle,
    cue: usize,
    primary: usize,
    selection: Arc<BTreeSet<usize>>,
    name: String,
}

impl Desk {
    fn layer_selected(&self, id: usize) -> bool {
        let group = &self.editor.position;
        !group.hidden
            && if group.active() {
                group.ids.contains(&id)
            } else {
                self.editor.style.item == id
            }
    }

    fn layer_selection(&self) -> BTreeSet<usize> {
        if self.editor.position.hidden {
            BTreeSet::new()
        } else if self.editor.position.active() {
            self.editor.position.ids.clone()
        } else {
            BTreeSet::from([self.editor.style.item])
        }
    }

    fn layer_drag(&self, primary: usize, selection: &Arc<BTreeSet<usize>>, name: String) -> Moving {
        Moving {
            document: Arc::downgrade(&self.project().shows[self.selection.show]),
            editor: self.editor.canvas_focus.clone(),
            cue: self.selection.cue,
            primary,
            selection: if selection.contains(&primary) {
                selection.clone()
            } else {
                Arc::new(BTreeSet::from([primary]))
            },
            name,
        }
    }

    fn move_layers(
        &mut self,
        moving: &Moving,
        at: DropAt,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.page == "Edit"
                && self.layer_shelf.open
                && moving.cue == self.selection.cue
                && moving.editor == self.editor.canvas_focus
                && moving
                    .document
                    .ptr_eq(&Arc::downgrade(&self.project().shows[self.selection.show])),
            "Slide changed during drag"
        );
        let Some(plan) = Order::plan(
            self.show(),
            self.cue(),
            &moving.selection,
            moving.primary,
            at,
        )?
        else {
            return Ok(());
        };
        // Validate both edits before changing either history stack. The
        // operator can undo the reorder without losing an earlier text edit.
        let mut next = self.show().clone();
        let pending = if self.editor.changed(self.show(), cx) {
            self.editor.commit(&mut next, cx)?;
            protected_intact(self.show(), &next, self.cue())?;
            next.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
            next.compile()?;
            Some(Arc::new(next.clone()))
        } else {
            None
        };
        plan.apply(&mut next, self.cue())?;
        protected_intact(self.show(), &next, self.cue())?;
        next.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
        next.compile()?;
        let layer = next.cues[self.selection.cue]
            .layers
            .iter()
            .find(|l| l.item == plan.primary)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Moved item is no longer visible"))?;
        if let Some(previous) = pending {
            self.checkpoint();
            self.selection.project.shows[self.selection.show] = previous;
        }
        self.checkpoint();
        self.selection.project.shows[self.selection.show] = Arc::new(next);
        self.changed(w, cx);
        let text = (layer.editable && layer.image.is_none()) || crate::table::is_layer(&layer);
        if text && self.editor.style.item != plan.primary {
            self.editor = Editor::at_layer(self.show(), self.cue(), layer, w, cx);
        }
        if !text || plan.selected.len() > 1 {
            self.editor.position.ids = plan.selected;
        }
        self.layer_reveal(plan.primary);
        w.focus(&self.editor.canvas_focus);
        self.status = "Layer order updated".into();
        Ok(())
    }

    pub(super) fn layer_reveal(&self, id: usize) {
        let n = source(self.show(), self.cue()).len();
        if id < n {
            self.layer_shelf
                .scroll
                .scroll_to_item(n - 1 - id, ScrollStrategy::Center);
        }
    }

    pub(super) fn focus_layer_text(
        &mut self,
        id: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool> {
        if let Some(l) = self.editor.cue.layers.iter().find(|l| l.item == id) {
            if !(l.editable && l.image.is_none() || crate::table::is_layer(l)) {
                return Ok(false);
            }
            self.select_layer(id, false, w, cx)?;
        } else if id == self.editor.style.item && self.editor.style.editable {
            validate(self.show(), self.cue())?;
            self.editor.position.clear_selection();
        } else {
            return Ok(false);
        }
        if self.layer_shelf.open {
            self.layer_reveal(id);
        }
        self.editor.body.update(cx, |f, cx| f.focus(w, cx));
        // The native field is the fourth child after title, canvas and tools.
        self.layer_shelf.body_scroll.scroll_to_item(3);
        Ok(true)
    }

    fn select_layer(
        &mut self,
        id: usize,
        toggle: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(self.page == "Edit", "Open Edit first");
        validate(self.show(), self.cue())?;
        ensure!(
            source(self.show(), self.cue())
                .get(id)
                .is_some_and(|v| editable(v, self.cue(), id)),
            "Layer is hidden, unsupported or protected"
        );
        self.editor.finish_gesture(true);
        self.editor.position.discard_pending = false;
        if toggle {
            self.pick_item(id, true, w, cx)?;
            if self.editor.position.hidden {
                self.clear_canvas(w);
                return Ok(());
            }
        } else {
            self.single_item(id, w, cx)?;
        }
        self.editor.position.hidden = false;
        w.focus(&self.editor.canvas_focus);
        Ok(())
    }
}
