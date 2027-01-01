//! Native secondary-click menus. Keep a separate weak target until the
//! operator explicitly invokes an action. Opening a menu is never a take.
use crate::{
    Cmd, Desk, Field, Project, Show, V, clip, field, json, multiselect, organization, string, value,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, KeyDownEvent, MouseDownEvent, Pixels, Point, ScrollHandle, Window};
use model::{Action, Choices};
use std::sync::{Arc, Weak};
mod marks;
mod model;
mod panel;
#[cfg(test)]
mod tests;
pub(crate) use model::played;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Show(usize),
    Slide(usize),
}

pub(crate) struct Popup {
    owner: Weak<Show>,
    show: usize,
    page: &'static str,
    target: Target,
    position: Point<Pixels>,
    choices: Choices,
    title: String,
    cursor: Option<usize>,
    scroll: ScrollHandle,
    rename: Option<Field>,
    confirm: bool,
}
impl Popup {
    fn valid(&self, d: &Desk) -> bool {
        self.page == d.page
            && d.project()
                .shows
                .get(self.show)
                .is_some_and(|s| std::ptr::eq(self.owner.as_ptr(), Arc::as_ptr(s)))
            && (!matches!(self.target, Target::Slide(_)) || d.selection.show == self.show)
    }
    fn replace(&mut self, choices: Choices) {
        self.cursor = None;
        self.scroll = ScrollHandle::new();
        self.choices = choices;
    }
}

impl Desk {
    pub(crate) fn sync_context(&mut self) {
        if self
            .popup
            .as_ref()
            .is_some_and(|popup| !popup.valid(self) || !self.menu.is_empty())
        {
            self.popup = None;
        }
    }

    pub(crate) fn open_context(
        &mut self,
        target: Target,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        w.prevent_default();
        if self.page == "Edit" || self.page == "Shortcuts" {
            return;
        }
        let project = self.project();
        let show = match target {
            Target::Show(i) => i,
            Target::Slide(_) => self.selection.show,
        };
        let Some(s) = project.shows.get(show) else {
            return;
        };
        let (title, choices) = match target {
            Target::Show(i) => (s.name().to_owned(), model::project_choices(project, i)),
            Target::Slide(n) => {
                if self.page != "Show" || n >= s.cues.len() {
                    return;
                }
                let title = if self.marks.contains(n) {
                    let count = (0..s.cues.len())
                        .filter(|&i| self.marks.contains(i))
                        .count();
                    format!("{count} selected")
                } else {
                    format!("{}   {}", n + 1, s.cues[n].group)
                };
                (title, model::slide_choices(project, show, n, &self.marks))
            }
        };
        let popup = Popup {
            owner: Arc::downgrade(s),
            show,
            page: self.page,
            target,
            position: e.position,
            choices,
            title,
            cursor: None,
            scroll: ScrollHandle::new(),
            rename: None,
            confirm: false,
        };
        self.menu = "";
        self.popup = Some(popup);
        w.focus(&self.focus);
        cx.notify();
    }
    pub(crate) fn context_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(popup) = self.popup.as_mut() else {
            return;
        };
        let key = event.keystroke.key.as_str();
        if popup.rename.is_some() && !matches!(key, "escape" | "enter" | "return") {
            // Text input must keep its own editing commands.
            return;
        }
        w.prevent_default();
        cx.stop_propagation();
        let action = match key {
            "up" | "down" => {
                popup.cursor = popup.choices.step(popup.cursor, key == "up");
                if let Some(i) = popup.cursor {
                    popup.scroll.scroll_to_item(i + 1);
                }
                cx.notify();
                return;
            }
            _ if event.is_held => return,
            "escape" => Action::Cancel,
            "enter" | "return" if popup.rename.is_some() => Action::Apply,
            "enter" | "return" => {
                let Some(i) = popup.cursor else {
                    return;
                };
                popup.choices.0[i].action
            }
            _ => return,
        };
        self.context_action(action, w, cx);
    }

    fn context_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        use Action::*;
        let Some(mut popup) = self.popup.take() else {
            return;
        };
        w.focus(&self.focus);
        cx.notify();
        if action == Cancel || !popup.valid(self) {
            return;
        }
        if !popup.choices.find(action) {
            self.popup = Some(popup);
            return;
        }
        match action {
            Rename => {
                popup.replace(Choices::rename());
                let input = field(&popup.title, "Show title", 1, w, cx);
                input.update(cx, |input, cx| input.focus(w, cx));
                popup.rename = Some(input);
                self.popup = Some(popup);
                return;
            }
            Remove => {
                popup.replace(Choices::confirm(matches!(popup.target, Target::Slide(_))));
                popup.confirm = true;
                self.popup = Some(popup);
                return;
            }
            _ => {}
        }
        self.status.clear();
        let result = match popup.target {
            Target::Show(i) => self.context_show(i, action, popup.rename.as_ref(), w, cx),
            Target::Slide(n) => self.context_slide(n, action, w, cx),
        };
        if let Err(error) = result {
            self.status = error.to_string();
            if let Some(input) = &popup.rename
                && popup.valid(self)
            {
                input.update(cx, |input, cx| input.focus(w, cx));
                self.popup = Some(popup);
            }
        }
        self.sync(cx);
    }

    fn context_show(
        &mut self,
        i: usize,
        action: Action,
        rename: Option<&Field>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        let requested = match action {
            Apply => Rename,
            Confirm => Remove,
            _ => action,
        };
        ensure!(
            model::project_choices(self.project(), i).find(requested),
            "This project item cannot be changed"
        );
        self.check_quick_edit(cx)?;
        self.check_scene_draft(cx)?;
        if action == Open {
            return self.execute(Cmd::Select(i), w, cx);
        }
        let mut changed = self.project().clone();
        let current = self.selection.show;
        let mut next = current;
        match action {
            Confirm => {
                changed.detach_show(i)?;
                next = if current > i {
                    current - 1
                } else {
                    current.min(changed.shows.len() - 1)
                };
            }
            Earlier | Later => {
                let j = if action == Earlier { i - 1 } else { i + 1 };
                changed.shows.swap(i, j);
                next = if current == i {
                    j
                } else if current == j {
                    i
                } else {
                    current
                };
            }
            Apply | Favorite | Private | Played => {
                let name = rename.map(|f| value(f, cx)).unwrap_or_default();
                model::update_metadata(&mut changed, i, requested, &name)?;
            }
            _ => anyhow::bail!("Unsupported project command"),
        }
        self.checkpoint();
        self.selection.project = changed;
        self.selection.show = next;
        if matches!(action, Earlier | Later | Confirm) {
            if action == Confirm && current == i {
                self.selection.cue = 0;
            }
            self.changed(w, cx);
        } else {
            // A metadata flag should not reset a running cue or advance timer.
            if current == i && action == Apply {
                self.reset_editor(w, cx);
            }
            if self.finder.active {
                self.find(w, cx);
            }
            self.writer.enqueue(self.project());
        }
        Ok(())
    }

    fn context_slide(
        &mut self,
        n: usize,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        use multiselect::Action as B;
        let s = self.show();
        let requested = if action == Confirm { Remove } else { action };
        ensure!(
            self.page == "Show"
                && n < s.cues.len()
                && model::slide_choices(self.project(), self.selection.show, n, &self.marks)
                    .find(requested),
            "Slide or group is locked or unavailable"
        );
        match action {
            Edit | Notes => {
                self.marks = Default::default();
                self.selection.cue = n;
                if action == Edit {
                    return self.execute(Cmd::Page("Edit"), w, cx);
                }
                self.tool = "Notes";
                self.reset_editor(w, cx);
            }
            Copy => {
                let slide = clip::Slide::from_cue(s, &s.cues[n]);
                cx.write_to_clipboard(slide.item());
                self.copied = Some(slide);
                self.status = "Slide copied".into();
            }
            Select => self.bulk_action(B::Pick(n, false), w, cx)?,
            Clear => self.bulk_action(B::Done, w, cx)?,
            All => self.bulk_action(B::All, w, cx)?,
            Unique => {
                let detached = unique_group(s, n)?;
                let position = self.screen.position.clone();
                self.checkpoint();
                self.selection.project.shows[self.selection.show] = Arc::new(detached);
                self.changed(w, cx);
                self.screen.position = position;
            }
            Duplicate | Earlier | Later | Enable | Disable | Confirm => {
                let op = match action {
                    Duplicate => B::Duplicate,
                    Earlier => B::Earlier,
                    Later => B::Later,
                    Enable => B::Disabled(false),
                    Disable => B::Disabled(true),
                    _ => B::Confirm,
                };
                let implicit = !self.marks.contains(n);
                let old = implicit.then(|| std::mem::take(&mut self.marks));
                let result = (|| -> Result<()> {
                    if implicit {
                        self.bulk_action(B::Pick(n, false), w, cx)?;
                    }
                    if action == Confirm {
                        self.bulk_action(B::Ask, w, cx)?;
                    }
                    self.bulk_action(op, w, cx)
                })();
                if let Some(old) = old {
                    self.marks = if result.is_err() {
                        old
                    } else {
                        Default::default()
                    };
                }
                result?;
            }
            _ => anyhow::bail!("Unsupported slide command"),
        }
        Ok(())
    }
}

fn unique_group(s: &Show, n: usize) -> Result<Show> {
    let mut selected = vec![false; s.cues.len()];
    selected[model::group(s, n)].fill(true);
    let mut next = multiselect::duplicate_group(s, &selected)?;
    next.order().remove(s.cues[n].index);
    next.compile()?;
    Ok(next)
}
