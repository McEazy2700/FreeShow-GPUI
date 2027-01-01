//! Timer definitions live outside the show undo stack. Journal individual
//! edits only, so restoring one never overwrites later calendar changes.
use super::model::Target;
use super::{Desk, Library, TimerEdit, TimerForm, TimerSpec, label, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{App, Context, Window};
use std::collections::VecDeque;

const LIMIT: usize = 32;

#[derive(Clone, Debug)]
struct Change {
    before: TimerSpec,
    after: TimerSpec,
}

#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Change>,
    redo: VecDeque<Change>,
}
impl History {
    pub fn has(&self, redo: bool) -> bool {
        if redo {
            !self.redo.is_empty()
        } else {
            !self.undo.is_empty()
        }
    }
    pub fn push(&mut self, before: TimerSpec, after: TimerSpec) {
        if before == after {
            return;
        }
        self.redo.clear();
        if self.undo.len() >= LIMIT {
            self.undo.pop_front();
        }
        self.undo.push_back(Change { before, after });
    }
    pub fn forget(&mut self, id: &str) {
        self.undo.retain(|c| c.before.id != id);
        self.redo.clear();
    }
    pub fn calendar_changed(&mut self, library: &Library) {
        // A manual delete or feed refresh can remove a previously referenced
        // event. An orphaned entry must not block undo for every other timer.
        let missing = |t: &TimerSpec| matches!(&t.target,Target::Event(id) if !library.events.iter().any(|e|&e.id==id));
        let invalid = self
            .undo
            .iter()
            .chain(&self.redo)
            .filter(|c| missing(&c.before) || missing(&c.after))
            .map(|c| c.before.id.clone())
            .collect::<std::collections::HashSet<_>>();
        self.undo.retain(|c| !invalid.contains(&c.before.id));
        self.redo.retain(|c| !invalid.contains(&c.before.id));
    }
    fn next(&self, redo: bool) -> Result<Change> {
        if redo {
            self.redo.back().cloned()
        } else {
            self.undo.back().map(|c| Change {
                before: c.after.clone(),
                after: c.before.clone(),
            })
        }
        .context("No more timer edits")
    }
    fn advance(&mut self, redo: bool) {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(c) = from.pop_back() {
            to.push_back(c);
        }
    }
}

impl TimerForm {
    fn unchanged(&self, old: &TimerSpec, cx: &App) -> bool {
        &self.spec == old
            && value(&self.name, cx) == old.name
            && value(&self.start, cx) == label(old.start, true)
            && value(&self.end, cx) == label(old.end, true)
            && value(&self.clock, cx)
                == match &old.target {
                    Target::Clock(v) => v.as_str(),
                    _ => "12:00",
                }
            && value(&self.warn, cx) == old.warn.map(|n| n.to_string()).unwrap_or_default()
    }
}

impl Change {
    fn checked_index(&self, library: &Library) -> Result<usize> {
        ensure!(
            self.after.id == self.before.id,
            "Cannot reassign a timer ID"
        );
        if let Target::Event(id) = &self.after.target {
            ensure!(
                library.events.iter().any(|e| &e.id == id),
                "Timer event is unavailable"
            );
        }
        library
            .timers
            .iter()
            .position(|t| t == &self.before)
            .context("Timer definition has changed")
    }
}

impl Desk {
    pub(crate) fn api_edit_timer(
        &mut self,
        edit: TimerEdit,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            !self.locked && self.page != "Edit",
            "Unlock output and leave Edit first"
        );
        ensure!(
            self.planner.load_error.is_none(),
            "The local timer library could not be loaded"
        );
        let (before, after) = edit.propose(&self.planner.library)?;
        if before == after {
            return Ok(());
        }
        self.apply_timer_change(Change { before, after }, None, w, cx)
    }
    pub(crate) fn timer_history(
        &mut self,
        redo: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            !self.locked,
            "Unlock output before restoring timer definitions"
        );
        let change = self.planner.timer_history.next(redo)?;
        self.apply_timer_change(change, Some(redo), w, cx)
    }
    fn apply_timer_change(
        &mut self,
        c: Change,
        history: Option<bool>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let p = &mut self.planner;
        let index = c.checked_index(&p.library)?;
        let selected = p.timer_form.spec.id == c.before.id;
        ensure!(
            !selected || p.timer_form.unchanged(&c.before, cx),
            "Save the timer draft or reopen it first"
        );
        ensure!(
            p.confirmation.as_ref() != Some(&c.before.id),
            "Finish the pending timer deletion first"
        );
        // Planner::update writes a validated copy before touching the live
        // definition. Failed disk operations must leave undo and runs intact.
        p.update(|library| library.timers[index] = c.after.clone())?;
        if selected {
            p.timer_form = TimerForm::new(c.after.clone(), w, cx);
        }
        if std::mem::discriminant(&c.before.target) != std::mem::discriminant(&c.after.target) {
            p.running.remove(&c.before.id);
        }
        match history {
            None => p.timer_history.push(c.before, c.after),
            Some(redo) => p.timer_history.advance(redo),
        }
        p.refresh(&mut self.screen, p.tick());
        self.status = match history {
            None => "Timer updated by local API",
            Some(false) => "Timer edit undone",
            Some(true) => "Timer edit redone",
        }
        .into();
        self.refresh_values(false);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{History, LIMIT, Library, Target, TimerSpec};

    #[test]
    fn undo_redo_checks_identity_and_preserves_unrelated_definitions() {
        let mut history = History::default();
        let mut lib = Library::default();
        let original = lib.timers[0].clone();
        lib.timers[0].start = 60;
        history.push(original.clone(), lib.timers[0].clone());
        let other = TimerSpec {
            id: "other".into(),
            name: "Lunch".into(),
            ..Default::default()
        };
        lib.timers.insert(0, other.clone());
        let reverse = history.next(false).unwrap();
        let i = reverse.checked_index(&lib).unwrap();
        assert_eq!(i, 1);
        lib.timers[i] = reverse.after;
        history.advance(false);
        assert_eq!(lib.timers, [other.clone(), original.clone()]);
        assert!(history.has(true) && !history.has(false));
        let redo = history.next(true).unwrap();
        lib.timers[1].end = 10;
        assert!(redo.checked_index(&lib).is_err());
        assert!(history.has(true));
        lib.timers[1] = original;
        let i = redo.checked_index(&lib).unwrap();
        lib.timers[i] = redo.after;
        history.advance(true);
        assert_eq!(lib.timers[1].start, 60);
        assert_eq!(lib.timers[0], other);
        assert!(history.has(false) && !history.has(true));
        history.forget("default");
        assert!(history.next(false).is_err());
    }

    #[test]
    fn deleted_events_cannot_be_reattached_and_journal_is_bounded() {
        let mut history = History::default();
        let mut lib = Library::default();
        let mut before = TimerSpec::default();
        before.target = Target::Event("deleted".into());
        history.push(before, lib.timers[0].clone());
        assert!(history.next(false).unwrap().checked_index(&lib).is_err());
        history.calendar_changed(&lib);
        assert!(!history.has(false));
        for n in 1..=LIMIT + 3 {
            let old = lib.timers[0].clone();
            lib.timers[0].name = n.to_string();
            history.push(old, lib.timers[0].clone());
        }
        assert_eq!(history.undo.len(), LIMIT);
        history.advance(false);
        history.push(lib.timers[0].clone(), lib.timers[0].clone());
        assert!(history.has(true));
        history.push(TimerSpec::default(), lib.timers[0].clone());
        assert!(!history.has(true));
    }
}
