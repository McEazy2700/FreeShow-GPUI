use super::*;
use crate::{Cmd, Show, value};
use gpui::{ClickEvent, KeyDownEvent};
use std::sync::Weak;

#[derive(Clone, Debug)]
pub(crate) struct Token {
    index: usize,
    generation: u64,
    document: Weak<Show>,
}

#[derive(Clone, Debug)]
pub(crate) enum Action {
    Drop(Token, Token),
    Pick(Token, bool),
    Done,
    All,
    Duplicate,
    Confirm,
}

impl List {
    pub(crate) fn token(&self, index: usize, s: &Arc<Show>) -> Token {
        Token {
            index,
            generation: self.generation,
            document: Arc::downgrade(s),
        }
    }
    pub(crate) fn resolve(&self, p: &Project, t: &Token) -> Result<usize> {
        ensure!(
            t.generation == self.generation
                && p.shows
                    .get(t.index)
                    .is_some_and(|show| std::ptr::eq(t.document.as_ptr(), Arc::as_ptr(show))),
            "The order changed. Select the item again"
        );
        Ok(t.index)
    }
    pub(crate) fn clear_marks(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.marks.clear();
        self.anchor = None;
        self.confirm = false;
    }
    pub(crate) fn marked(&self, i: usize) -> bool {
        self.marks.contains(&i)
    }
    pub(crate) fn has_marks(&self) -> bool {
        !self.marks.is_empty()
    }
    fn pick(&mut self, i: usize, from: usize, extend: bool) {
        self.confirm = false;
        self.generation = self.generation.wrapping_add(1);
        if extend {
            let anchor = self.anchor.unwrap_or(from);
            let range = i.min(anchor)..=i.max(anchor);
            self.marks.extend(self.rows.iter().filter_map(|r| match r {
                Row::Show(j) if range.contains(j) => Some(*j),
                _ => None,
            }));
            self.anchor = Some(anchor);
        } else {
            if !self.marks.remove(&i) {
                self.marks.insert(i);
            }
            self.anchor = self.has_marks().then_some(i);
        }
    }
}

impl Desk {
    pub(crate) fn project_click(
        &mut self,
        i: usize,
        e: &ClickEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut m = e.modifiers();
        if let ClickEvent::Mouse(event) = e {
            m.shift |= event.down.modifiers.shift;
            m.control |= event.down.modifiers.control;
            m.platform |= event.down.modifiers.platform;
        }
        if self.page == "Show" && (m.shift || m.control || m.platform) {
            if let Some(show) = self.project().shows.get(i) {
                self.handle(
                    Cmd::ProjectRows(Action::Pick(self.order.token(i, show), m.shift)),
                    w,
                    cx,
                );
            }
        } else {
            self.handle(Cmd::Select(i), w, cx);
        }
    }
    pub(crate) fn project_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.page != "Show"
            || !self.order.has_marks()
            || self.popup.is_some()
            || !self.menu.is_empty()
            || !self.focus.is_focused(w)
        {
            return;
        }
        let k = &e.keystroke;
        let m = k.modifiers;
        if m.alt {
            return;
        }
        let cmd = match k.key.as_str() {
            "escape" => Cmd::ProjectRows(Action::Done),
            "a" if m.control || m.platform => Cmd::ProjectRows(Action::All),
            "d" if m.control || m.platform => Cmd::ProjectRows(Action::Duplicate),
            "c" if m.control || m.platform => Cmd::Pool(crate::catalog::drawer::Action::Copy),
            "x" | "v" if m.control || m.platform => {
                w.prevent_default();
                cx.stop_propagation();
                self.status = "Finish selecting project items to use the slide clipboard".into();
                cx.notify();
                return;
            }
            "enter" | "return" => Cmd::Select(*self.order.marks.first().unwrap()),
            "up" => Cmd::Sort(-1),
            "down" => Cmd::Sort(1),
            "delete" => Cmd::Remove,
            _ => return,
        };
        w.prevent_default();
        cx.stop_propagation();
        if !e.is_held {
            self.handle(cmd, w, cx);
        }
    }
    pub(crate) fn row_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        match action {
            Action::Done => self.order.clear_marks(),
            Action::All => {
                self.order.clear_marks();
                self.order
                    .marks
                    .extend(self.order.rows.iter().filter_map(|r| match r {
                        Row::Show(i) => Some(*i),
                        _ => None,
                    }));
                self.order.anchor = self.order.marks.first().copied();
            }
            Action::Pick(token, extend) => {
                let i = self.order.resolve(self.project(), &token)?;
                self.marks = Default::default();
                self.order.pick(i, self.selection.show, extend);
            }
            Action::Drop(source, dest) => {
                let i = self.order.resolve(self.project(), &source)?;
                let to = self.order.resolve(self.project(), &dest)?;
                let multiple = self.order.marked(i);
                let selected = if multiple {
                    self.order.marks.iter().copied().collect()
                } else {
                    vec![i]
                };
                return self.edit_rows(&selected, Change::Move(to), multiple, w, cx);
            }
            Action::Duplicate => {
                ensure!(self.order.marks.len() == 1, "Select one item to duplicate");
                let index = *self.order.marks.first().unwrap();
                return self.edit_rows(&[index], Change::Duplicate, false, w, cx);
            }
            Action::Confirm => {
                ensure!(
                    self.order.confirm && self.order.has_marks(),
                    "Selection changed"
                );
                let selected = self.order.marks.iter().copied().collect::<Vec<_>>();
                return self.edit_rows(&selected, Change::Remove, true, w, cx);
            }
        }
        cx.notify();
        Ok(())
    }
    pub(crate) fn order_command(
        &mut self,
        change: Change,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let selected = if self.order.has_marks() {
            if matches!(change, Change::Remove) {
                self.order.confirm = true;
                cx.notify();
                return Ok(());
            }
            self.order.marks.iter().copied().collect()
        } else {
            vec![self.selection.show]
        };
        self.edit_rows(&selected, change, self.order.has_marks(), w, cx)
    }

    pub(crate) fn edit_rows(
        &mut self,
        selected: &[usize],
        change: Change,
        multiple: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(!self.locked, "Unlock output first");
        ensure!(!selected.is_empty(), "Select a project item");
        ensure!(
            self.page != "Timeline",
            "Close the timeline before changing project order"
        );
        self.check_quick_edit(cx)?;
        self.check_scene_draft(cx)?;
        ensure!(
            value(&self.order.name, cx)
                == self.project().section(self.selection.show).unwrap_or(""),
            "Save your section title before changing project order"
        );
        let dragged = matches!(change, Change::Move(_)) && !multiple;
        let current = if dragged {
            selected[0]
        } else {
            self.selection.show
        };
        let Some(edit) = model::prepare(self.project(), current, selected, change)? else {
            return Ok(());
        };
        let switching = edit.project.shows[edit.selected].key != self.show().key;
        let removed_live = self.screen.position.as_ref().is_some_and(|(key, _)| {
            self.project().shows.iter().any(|s| s.key == *key)
                && !edit.project.shows.iter().any(|s| s.key == *key)
        });
        self.checkpoint();
        self.macros.disarm();
        self.selection.project = edit.project;
        self.selection.show = edit.selected;
        self.order.refresh(&self.selection.project);
        self.order.reveal(&self.selection.project, edit.selected);
        if multiple && !edit.marks.is_empty() {
            let visible: HashSet<_> = self
                .order
                .rows
                .iter()
                .filter_map(|r| if let Row::Show(i) = r { Some(*i) } else { None })
                .collect();
            self.order.marks = edit
                .marks
                .into_iter()
                .filter(|i| visible.contains(i))
                .collect();
            self.order.anchor = self.order.marks.first().copied();
            if let Some(&i) = self.order.marks.first() {
                self.order.reveal(&self.selection.project, i);
            }
        }
        self.order.name = field(
            self.project().section(edit.selected).unwrap_or(""),
            "Section title",
            1,
            w,
            cx,
        );
        if switching || removed_live {
            self.screen.advance = None;
            self.advance_on_end = false;
        }
        if removed_live {
            self.screen.position = None;
        }
        if switching {
            self.selection.cue = 0;
            self.page = "Show";
            self.reset_editor(w, cx);
        }
        self.reveal();
        if self.finder.active {
            self.find(w, cx);
        }
        self.writer.enqueue(self.project());
        cx.notify();
        Ok(())
    }
}
