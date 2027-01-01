//! Only a pointer-selected canvas owns these keys. A text field or toolbar
//! button cannot accidentally turn Delete into an item or slide deletion.
use super::{Group, Rect, enclosing};
use crate::{Cmd, Cue, Desk, Editor, Show, V, string};
use anyhow::{Result, ensure};
use gpui::{Context, KeyDownEvent, Window};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(crate) fn writable(v: &V) -> bool {
    v["locked"] != true && v["readOnly"] != true
}

pub(crate) fn validate(show: &Show, cue: &Cue) -> Result<()> {
    show.ensure_slide_editable(cue)?;
    let layout = &show.data["layouts"][show.layout()];
    let entry = &layout["slides"][cue.index];
    let parent = &show.data["slides"][string(&entry["id"])];
    let slide = &show.data["slides"][&cue.id];
    // Resolve directly through the active occurrence, including legacy
    // [child_id, ...] tuples. Do not scan a long rundown on every key repeat.
    let linked = if cue.child {
        parent["children"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|v| v.as_str().or_else(|| v[0].as_str()) == Some(cue.id.as_str()))
    } else {
        string(&entry["id"]) == cue.id
    };
    ensure!(
        slide.is_object() && parent.is_object() && linked,
        "Slide no longer available"
    );
    ensure!(
        [&show.data, layout, entry, parent, show.options(cue), slide]
            .into_iter()
            .all(writable),
        "This slide, group or layout is read-only"
    );
    Ok(())
}

// Item editors mutate a temporary clone. Protected source objects must survive
// in their original relative order even when siblings are removed or reordered.
pub(crate) fn protected_intact(before: &Show, after: &Show, cue: &Cue) -> Result<()> {
    if before.data["slides"][&cue.id]["items"] == after.data["slides"][&cue.id]["items"] {
        return Ok(());
    }
    // Repeats share the same source. An unlocked occurrence must not bypass
    // a protected sibling on the active layout by editing their common items.
    for occurrence in before
        .cues
        .iter()
        .filter(|c| c.id == cue.id && c.index != cue.index)
    {
        validate(before, occurrence)?;
    }
    let mut next = after.data["slides"][&cue.id]["items"]
        .as_array()
        .into_iter()
        .flatten();
    for old in before.data["slides"][&cue.id]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| !writable(v))
    {
        ensure!(
            next.any(|item| item == old),
            "This item is locked or read-only"
        );
    }
    Ok(())
}

pub(crate) fn remove(show: &mut Show, cue: &Cue, ids: &BTreeSet<usize>) -> Result<()> {
    validate(show, cue)?;
    ensure!(!ids.is_empty(), "Select an item");
    let items = show.data["slides"][&cue.id]["items"]
        .as_array_mut()
        .ok_or_else(|| anyhow::anyhow!("Missing slide items"))?;
    for &id in ids {
        ensure!(
            items.get(id).is_some_and(|v| v.is_object() && writable(v))
                && cue.layers.iter().any(|l| l.item == id),
            "Item is locked, read-only or missing"
        );
    }
    let mut i = 0;
    items.retain(|_| {
        let keep = !ids.contains(&i);
        i += 1;
        keep
    });
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Positions {
    pub(super) moved: BTreeMap<usize, Rect>,
    pub(super) turns: BTreeMap<usize, crate::rotation::Rotation>,
}

#[derive(Default)]
pub(super) struct History {
    past: VecDeque<Positions>,
    future: Vec<Positions>,
}

impl Group {
    pub(super) fn snapshot(&self) -> Positions {
        Positions {
            moved: self.moved.clone(),
            turns: self.turns.clone(),
        }
    }
    pub(super) fn replace(&mut self, snapshot: Positions) -> Positions {
        Positions {
            moved: std::mem::replace(&mut self.moved, snapshot.moved),
            turns: std::mem::replace(&mut self.turns, snapshot.turns),
        }
    }
    pub(super) fn checkpoint(&mut self) {
        self.record(self.snapshot());
    }
    pub(super) fn checkpoint_key(&mut self, repeat: bool) {
        if !repeat || self.history.past.is_empty() || !self.history.future.is_empty() {
            self.checkpoint()
        }
    }
    pub(super) fn record(&mut self, previous: Positions) {
        if self.history.past.len() >= 64 {
            self.history.past.pop_front();
        }
        self.history.past.push_back(previous);
        self.history.future.clear();
    }
    pub(super) fn restore(&mut self, redo: bool) -> bool {
        if redo {
            let Some(next) = self.history.future.pop() else {
                return false;
            };
            let previous = self.replace(next);
            self.history.past.push_back(previous);
        } else {
            let Some(prev) = self.history.past.pop_back() else {
                return false;
            };
            let current = self.replace(prev);
            self.history.future.push(current);
        }
        true
    }
    pub(crate) fn moving_new_box(&self, item: usize, cue: &Cue) -> bool {
        self.moved.contains_key(&item) && !cue.layers.iter().any(|l| l.item == item)
    }
}

pub(super) fn nudge(rects: &mut [(usize, Rect)], axis: usize, step: f32) -> Result<bool> {
    let bounds = enclosing(rects.iter().map(|(_, r)| *r))
        .ok_or_else(|| anyhow::anyhow!("Select an item"))?;
    let edge = if axis == 0 { super::W } else { super::H };
    // Only move on the requested axis. Oversized or already clipped groups
    // may move back into view without being teleported to a different edge.
    let delta = if step > 0. {
        step.min((edge - bounds[axis] - bounds[axis + 2]).max(0.))
    } else {
        step.max(-bounds[axis].max(0.))
    };
    for (_, r) in rects {
        r[axis] += delta;
    }
    Ok(delta != 0.)
}

impl Editor {
    pub(crate) fn check_targets(&self, show: &Show) -> Result<()> {
        validate(show, &self.cue)?;
        let items = &show.data["slides"][&self.cue.id]["items"];
        for &id in &self.position.ids {
            ensure!(
                items[id].is_object() && writable(&items[id]),
                "This item is locked or missing"
            );
        }
        if !self.position.active() {
            ensure!(
                writable(&items[self.style.item]),
                "This item is locked or read-only"
            );
        }
        Ok(())
    }
}

impl Desk {
    pub(crate) fn discard_canvas(
        &mut self,
        cmd: &Cmd,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pending = std::mem::take(&mut self.editor.position.discard_pending);
        match cmd {
            Cmd::Position("discard") if self.page == "Edit" => {
                self.editor.position.discard_pending = self.editor.changed(self.show(), cx);
            }
            Cmd::Position("confirm-discard") if pending && self.page == "Edit" => {
                self.reset_editor(w, cx);
                self.status = "Draft discarded".into();
            }
            Cmd::Position("keep" | "discard" | "confirm-discard") => {}
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(crate) fn canvas_history(&mut self, redo: bool, cx: &mut Context<Self>) -> Result<bool> {
        if self.page != "Edit" {
            return Ok(false);
        }
        if self.editor.finish_gesture(true) {
            cx.notify();
            return Ok(true);
        }
        if self.editor.position.restore(redo) {
            cx.notify();
            return Ok(true);
        }
        // A native input owns its own undo chain. A toolbar action must
        // never replace a dirty editor with the preceding project snapshot.
        ensure!(
            !self.editor.changed(self.show(), cx),
            "Apply your edits before changing project history"
        );
        Ok(false)
    }

    pub(super) fn clear_canvas(&mut self, w: &mut Window) {
        self.editor.finish_gesture(true);
        self.editor.position.clear_selection();
        self.editor.position.hidden = true;
        self.editor.position.discard_pending = false;
        w.focus(&self.focus);
    }

    pub(crate) fn canvas_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.page != "Edit" || !self.editor.canvas_focus.is_focused(w) {
            return false;
        }
        let key = &event.keystroke;
        let m = key.modifiers;
        let primary = m.control || m.platform;
        let k = key.key.as_str();
        let step = if primary { 10. } else { 1. };
        let arrow = match k {
            "left" => Some((0, -step)),
            "right" => Some((0, step)),
            "up" => Some((1, -step)),
            "down" => Some((1, step)),
            _ => None,
        };
        if m.alt && !primary && matches!(k, "right" | "left") {
            let delta = if m.shift { 15. } else { 1. };
            let result = self.turn_selection(
                None,
                if k == "left" { -delta } else { delta },
                event.is_held,
            );
            self.status = result.err().map(|e| e.to_string()).unwrap_or_default();
        } else if !m.alt
            && !m.shift
            && let Some((axis, amount)) = arrow
        {
            let moved = self.move_canvas(axis, amount, event.is_held);
            self.status = moved.err().map(|e| e.to_string()).unwrap_or_default();
        } else if !event.is_held && !m.alt && !m.shift && !primary && k == "escape" {
            self.clear_canvas(w);
        } else if !event.is_held
            && !m.alt
            && !m.shift
            && !primary
            && matches!(k, "delete" | "backspace")
        {
            let e = &self.editor;
            let ids = if e.position.active() {
                e.position.ids.clone()
            } else {
                BTreeSet::from([e.style.item])
            };
            self.handle(Cmd::RemoveCanvas(ids), w, cx);
        } else {
            return false;
        }
        cx.notify();
        true
    }

    fn move_canvas(&mut self, axis: usize, step: f32, repeat: bool) -> Result<()> {
        self.editor.check_targets(self.show())?;
        ensure!(self.editor.drag.is_none(), "Finish dragging first");
        let mut rects = self.editor.group_rects();
        if nudge(&mut rects, axis, step)? {
            let g = &mut self.editor.position;
            if !repeat || g.history.past.is_empty() || !g.history.future.is_empty() {
                g.checkpoint();
            }
            g.moved.extend(rects);
        }
        Ok(())
    }
}
