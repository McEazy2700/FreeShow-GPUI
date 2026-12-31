//! Private, transient selection of active layout occurrences. Never reuse
//! indices across recompilation, a project change or a presentation view change.
use crate::{
    Cmd, Desk, Show, V, id, json, string,
    views::{Mode, Rows},
};
use anyhow::{Result, ensure};
use gpui::{ClickEvent, Context, Window};
use std::sync::{Arc, Weak};

mod edit;
mod panel;
#[cfg(test)]
mod tests;

// Reuse all lock, expansion and option-remapping checks when a context
// command detaches a linked group from the other occurrences.
pub(crate) fn duplicate_group(source: &Show, selection: &[bool]) -> Result<Show> {
    Ok(edit::apply(source, selection, edit::Edit::Duplicate)?.show)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Pick(usize, bool),
    All,
    Done,
    Disabled(bool),
    Earlier,
    Later,
    Duplicate,
    Ask,
    Cancel,
    Confirm,
}

#[derive(Default)]
pub(crate) struct Marks {
    owner: Weak<Show>,
    mode: Mode,
    anchor: Option<usize>,
    flags: Vec<bool>,
    count: usize,
    confirm: bool,
}

impl Marks {
    fn for_show(show: &Arc<Show>, mode: Mode) -> Self {
        Self {
            owner: Arc::downgrade(show),
            mode,
            flags: vec![false; show.cues.len()],
            ..Self::default()
        }
    }
    fn matches(&self, show: &Arc<Show>, mode: Mode) -> bool {
        self.mode == mode && std::ptr::eq(self.owner.as_ptr(), Arc::as_ptr(show))
    }
    pub(crate) fn contains(&self, i: usize) -> bool {
        self.flags.get(i).copied().unwrap_or_default()
    }
    pub(crate) fn active(&self) -> bool {
        self.count > 0
    }
    fn set(&mut self, i: usize, value: bool) {
        if self.flags[i] != value {
            self.flags[i] = value;
            if value {
                self.count += 1;
            } else {
                self.count -= 1;
            }
        }
    }
    fn mark(&mut self, s: &Show, i: usize, value: bool) {
        self.set(i, value);
        let c = &s.cues[i];
        if !c.child {
            for j in i + 1..s.cues.len() {
                if s.cues[j].index != c.index {
                    break;
                }
                self.set(j, value);
            }
        } else if !value {
            // Never allow structural operations on a partly marked parent.
            self.set(s.cues.partition_point(|k| k.index < c.index), false);
        }
    }
    fn pick(&mut self, s: &Show, rows: &Rows, clicked: Option<usize>, extend: bool) -> Result<()> {
        self.confirm = false;
        if let Some(i) = clicked {
            let (row, col) = rows.locate(i);
            ensure!(
                rows.row(row).get(col) == Some(&i),
                "Slide is no longer visible"
            );
            if extend && let Some(anchor) = self.anchor {
                let range = anchor.min(i)..=anchor.max(i);
                for row in rows.locate(*range.start()).0..=rows.locate(*range.end()).0 {
                    for &j in rows.row(row) {
                        if range.contains(&j) {
                            self.mark(s, j, true);
                        }
                    }
                }
            } else {
                self.mark(s, i, !self.contains(i));
                self.anchor = Some(i);
            }
        } else {
            for row in 0..rows.len() {
                for &i in rows.row(row) {
                    self.mark(s, i, true);
                }
            }
            self.anchor = rows.row(0).first().copied();
            ensure!(self.active(), "No visible slides to select");
        }
        if !self.active() {
            *self = Self::default();
        }
        Ok(())
    }
}

impl Desk {
    pub(crate) fn sync_marks(&mut self) {
        if self.marks.active()
            && (self.page != "Show"
                || !self
                    .marks
                    .matches(&self.project().shows[self.selection.show], self.prefs.mode))
        {
            self.marks = Marks::default();
        }
    }
    pub(crate) fn grid_click(
        &mut self,
        i: usize,
        event: &ClickEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // GPUI reports release modifiers. Releasing Ctrl before the mouse
        // button must never turn a selection into a public take.
        let mut m = event.modifiers();
        if let ClickEvent::Mouse(mouse) = event {
            m.control |= mouse.down.modifiers.control;
            m.platform |= mouse.down.modifiers.platform;
            m.shift |= mouse.down.modifiers.shift;
        }
        // A modified click takes precedence over double-click and Shift-edit.
        if m.control || m.platform {
            self.handle(Cmd::Bulk(Action::Pick(i, m.shift)), w, cx);
        } else if m.shift || (event.click_count() == 2 && !self.marks.active()) {
            if i < self.show().cues.len() {
                self.selection.cue = i;
                self.handle(Cmd::Page("Edit"), w, cx);
            }
        } else if self.marks.active() {
            self.handle(Cmd::Bulk(Action::Pick(i, false)), w, cx);
        } else {
            self.handle(Cmd::Take(i), w, cx);
        }
    }

    // The menu, key bindings and toolbar must all target the same slides.
    pub(crate) fn marked_command(&self, cmd: Cmd) -> Result<Cmd> {
        if !self.marks.active() || self.page != "Show" {
            return Ok(cmd);
        }
        Ok(Cmd::Bulk(match cmd {
            Cmd::Duplicate => Action::Duplicate,
            Cmd::Delete => Action::Ask,
            Cmd::Shift(dir) => {
                if dir < 0 {
                    Action::Earlier
                } else {
                    Action::Later
                }
            }
            Cmd::ToggleDisabled => Action::Disabled(self.any_enabled()),
            Cmd::CopySlide
            | Cmd::CutSlide
            | Cmd::PasteSlide
            | Cmd::Reorder(_, _)
            | Cmd::ToggleEnd => anyhow::bail!("Finish selecting slides before using this command"),
            _ => return Ok(cmd),
        }))
    }
    pub(crate) fn any_enabled(&self) -> bool {
        self.show()
            .cues
            .iter()
            .enumerate()
            .any(|(i, c)| self.marks.contains(i) && !c.disabled)
    }

    pub(crate) fn bulk_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        use edit::Edit;
        ensure!(self.page == "Show", "Open Show to select slides");
        let show = self.project().shows[self.selection.show].clone();
        if let Pick(_, _) | All = action {
            if !self.marks.matches(&show, self.prefs.mode) {
                self.marks = Marks::for_show(&show, self.prefs.mode);
            }
            let (index, extend) = if let Pick(i, range) = action {
                (Some(i), range)
            } else {
                (None, false)
            };
            return self.marks.pick(&show, &self.rows, index, extend);
        }
        ensure!(
            self.marks.active() && self.marks.matches(&show, self.prefs.mode),
            "Select slides first"
        );
        let edit = match action {
            Pick(_, _) | All => unreachable!(),
            Done => {
                self.marks = Marks::default();
                return Ok(());
            }
            Ask | Cancel => {
                self.marks.confirm = matches!(action, Ask);
                return Ok(());
            }
            Confirm => {
                ensure!(self.marks.confirm, "Confirm the removal first");
                Edit::Delete
            }
            Earlier => Edit::Earlier,
            Later => Edit::Later,
            Disabled(value) => Edit::Disabled(value),
            Duplicate => Edit::Duplicate,
        };
        self.marks.confirm = false;
        let change = edit::apply(&show, &self.marks.flags, edit)?;
        let updated = Arc::new(change.show);
        let mut next_marks = Marks::for_show(&updated, self.prefs.mode);
        if matches!(self.prefs.mode, Mode::Grid | Mode::Grouped | Mode::Groups)
            || !matches!(edit, Edit::Disabled(true))
        {
            next_marks.count = change.selection.iter().filter(|m| **m).count();
            next_marks.anchor = change.selection.iter().position(|v| *v);
            next_marks.flags = change.selection;
        }
        let live = self
            .screen
            .position
            .as_ref()
            .filter(|(key, _)| key == &show.key)
            .map(|(_, pos)| change.remap.get(*pos).copied().flatten());
        self.checkpoint();
        self.selection.project.shows[self.selection.show] = updated;
        if let Some(pos) = change.remap[self.selection.cue] {
            self.selection.cue = pos;
        }
        self.changed(w, cx);
        // changed() normally uses nearest matching slide id. Repeats can have
        // different media, timings and notes. Keep the exact occurrence here.
        if let Some(pos) = live {
            self.screen.position = pos.map(|n| (show.key.clone(), n));
        }
        self.marks = next_marks;
        if let Some(anchor) = self.marks.anchor {
            self.grid
                .scroll_to_item(self.rows.locate(anchor).0, gpui::ScrollStrategy::Center);
        }
        Ok(())
    }
}
