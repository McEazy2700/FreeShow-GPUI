//! Native whole-show editing. Drafts survive page changes. A review compiles
//! a complete candidate on a worker and Apply records one undo checkpoint.
#[path = "../api/content/plain.rs"]
pub(crate) mod api;
mod merge;
mod panel;
mod syntax;
#[cfg(test)]
mod tests;
use crate::{
    Cmd, Context, Desk, Field, Layer, Show, Window, chords, field,
    show::{id, string},
    value,
};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value as V, json};
use std::sync::Arc;
use syntax::Document;

#[derive(Clone, Debug)]
pub(crate) enum Action {
    Open(bool),
    Discard,
    ConfirmDiscard,
    Back,
    Review,
    Apply(bool),
    Page(usize),
    Insert(String),
    Replace,
    Transpose(i8),
    Zoom(i8),
    FocusBox(usize),
}
pub(crate) struct Draft {
    source: Option<Arc<Show>>,
    original: String,
    body: Field,
    title: Field,
    find: Field,
    replace: Field,
    zoom: i8,
    boxes: usize,
    mode: Option<(usize, Document)>,
    busy: bool,
    discard: bool,
    preview: Option<merge::Review>,
    page: usize,
}
impl Document {
    fn project_box(&self, n: usize) -> Self {
        let mut out = Self {
            groups: self.groups.clone(),
            ..Default::default()
        };
        for p in out.groups.iter_mut().flat_map(|g| &mut g.pages) {
            p.boxes = p.boxes.get(n - 1).cloned().into_iter().collect();
            p.notes = None;
        }
        out
    }
    fn update_box(&mut self, n: usize, after: Self) -> Result<()> {
        ensure!(
            self.groups.len() == after.groups.len(),
            "Switch to All boxes before changing the slide order"
        );
        for (old, new) in self.groups.iter().zip(&after.groups) {
            ensure!(
                old.label == new.label && old.pages.len() == new.pages.len(),
                "Switch to All boxes before changing the groups"
            );
            for (p, next) in old.pages.iter().zip(&new.pages) {
                ensure!(
                    next.notes.is_none() && next.boxes.len() == usize::from(p.boxes.len() >= n),
                    "Keep [#0] on slides without this box. Use All boxes to add items or notes"
                );
            }
        }
        for (old, new) in self.groups.iter_mut().zip(after.groups) {
            for (p, next) in old.pages.iter_mut().zip(new.pages) {
                if let Some(b) = next.boxes.into_iter().next() {
                    p.boxes[n - 1] = b;
                }
            }
        }
        Ok(())
    }
}
fn replace_all(s: &str, from: &str, to: &str) -> Result<String> {
    ensure!(!from.is_empty(), "Enter text to find");
    let count = s.matches(from).count();
    ensure!(count > 0, "No matches");
    ensure!(
        s.len()
            .saturating_add(count.saturating_mul(to.len().saturating_sub(from.len())))
            <= syntax::MAX_TEXT,
        "Replacement exceeds 2 MiB"
    );
    Ok(s.replace(from, to))
}
impl Draft {
    fn dirty(&self, cx: &gpui::App) -> bool {
        self.busy
            || self.mode.is_some()
            || self.body.read(cx).value().as_str() != self.original
            || self.title.read(cx).value().as_str() != self.source.as_ref().map_or("", |s| s.name())
    }
    fn switch_box(&mut self, next: usize, w: &mut Window, cx: &mut Context<Desk>) -> Result<()> {
        if self.mode.is_none() && next == 0 {
            return Ok(());
        }
        ensure!(
            self.source.is_some() && next <= self.boxes,
            "Choose an existing text box"
        );
        let raw = value(&self.body, cx);
        let parsed = syntax::parse(&raw, false)?;
        let full = if let Some((n, doc)) = &self.mode {
            let mut updated = doc.clone();
            updated.update_box(*n, parsed)?;
            updated
        } else {
            parsed
        };
        let text = if next == 0 {
            let text = full.encode()?;
            self.mode = None;
            text
        } else {
            let reduced = full.project_box(next).encode()?;
            self.mode = Some((next, full));
            reduced
        };
        self.body.update(cx, |f, cx| f.set_value(text, w, cx));
        Ok(())
    }
}
impl Desk {
    pub(crate) fn check_quick_edit(&self, cx: &gpui::App) -> Result<()> {
        ensure!(
            !self.quick.as_ref().is_some_and(|d| d.dirty(cx)),
            "Open Quick edit and apply or discard your draft before closing"
        );
        Ok(())
    }
    pub(crate) fn quick_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        if let Open(new) = a {
            if !self.quick.as_ref().is_some_and(|d| d.dirty(cx)) {
                let source = (!new).then(|| self.project().shows[self.selection.show].clone());
                let mut original = String::new();
                let mut boxes = 1;
                if let Some(s) = &source {
                    merge::ensure_editable(s)?;
                    let doc = Document::existing(s)?;
                    boxes = doc
                        .groups
                        .iter()
                        .flat_map(|g| &g.pages)
                        .map(|p| p.boxes.len())
                        .max()
                        .unwrap_or(1);
                    original = doc.encode()?;
                }
                let title = field(
                    source.as_ref().map_or("", |s| s.name()),
                    "Show title",
                    1,
                    w,
                    cx,
                );
                let body = field(
                    &original,
                    "[Intro]\nWelcome\n\n[Verse]\nFirst page\n\nNext page",
                    14,
                    w,
                    cx,
                );
                self.quick = Some(Draft {
                    source,
                    original,
                    title,
                    body,
                    boxes,
                    mode: None,
                    find: field("", "Find", 1, w, cx),
                    replace: field("", "Replace with", 1, w, cx),
                    zoom: 16,
                    preview: None,
                    discard: false,
                    busy: false,
                    page: 0,
                });
            } else {
                self.status = "Resumed your unfinished quick edit".into();
            }
            self.page = "Quick";
            self.drawer = "";
            self.quick
                .as_ref()
                .unwrap()
                .body
                .update(cx, |f, cx| f.focus(w, cx));
            return Ok(());
        }
        let draft = self.quick.as_mut().context("Open Quick edit first")?;
        ensure!(!draft.busy, "Building preview");
        match a {
            Open(_) => unreachable!(),
            Discard if draft.dirty(cx) => draft.discard = true,
            ConfirmDiscard | Discard => {
                self.quick = None;
                self.page = "Show";
            }
            Back => {
                draft.preview = None;
                draft.discard = false;
            }
            Zoom(step) => draft.zoom = (draft.zoom + step).clamp(12, 30),
            Page(n) => draft.page = n,
            FocusBox(n) => draft.switch_box(n, w, cx)?,
            Insert(label) => {
                let prefix = if value(&draft.body, cx).is_empty() {
                    ""
                } else {
                    "\n\n"
                };
                draft.body.update(cx, |f, cx| {
                    f.insert(format!("{prefix}[{label}]\n"), w, cx);
                    f.focus(w, cx);
                });
            }
            Replace | Transpose(_) => {
                let raw = value(&draft.body, cx);
                let text = if let Transpose(step) = a {
                    let mut doc = syntax::parse(&raw, draft.source.is_none())?;
                    for b in doc
                        .groups
                        .iter_mut()
                        .flat_map(|g| &mut g.pages)
                        .flat_map(|p| &mut p.boxes)
                    {
                        b.raw = chords::transpose_text(&b.raw, step);
                    }
                    doc.encode()?
                } else {
                    replace_all(&raw, &value(&draft.find, cx), &value(&draft.replace, cx))?
                };
                draft.body.update(cx, |f, cx| {
                    f.set_value(text, w, cx);
                    f.focus(w, cx);
                });
            }
            Review => {
                draft.switch_box(0, w, cx)?;
                let raw = value(&draft.body, cx);
                let title = value(&draft.title, cx);
                let groups = self.groups.rules.localized();
                let source = draft.source.clone();
                draft.busy = true;
                draft.page = 0;
                let job = cx.background_executor().spawn(async move {
                    let mut review = merge::review(source.as_deref(), &title, &raw)?;
                    groups.bind_new(&mut review.show, source.as_deref())?;
                    Ok::<_, anyhow::Error>(review)
                });
                cx.spawn_in(w, async move |this, cx| {
                    let result = job.await;
                    let _ = this.update_in(cx, |d, _, cx| {
                        if let Some(draft) = d.quick.as_mut() {
                            draft.busy = false;
                            match result {
                                Err(e) => d.status = format!("Quick edit • {e:#}"),
                                Ok(review) => draft.preview = Some(review),
                            }
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Apply(copy) => {
                let index = if let Some(ref source) = draft.source
                    && !copy
                {
                    Some(self.selection.project.shows.iter().position(|s|Arc::ptr_eq(source,s)).context("Source changed. Keep the current show and save this draft as a copy")?)
                } else {
                    None
                };
                let mut preview = draft
                    .preview
                    .take()
                    .context("Review slides before applying")?;
                let unchanged = index.is_some()
                    && draft
                        .source
                        .as_ref()
                        .is_some_and(|s| s.data == preview.show.data);
                if index.is_none() {
                    preview.show.key = id();
                }
                self.quick = None;
                self.page = "Show";
                self.drawer = "";
                if !unchanged {
                    self.checkpoint();
                    let shows = &mut self.selection.project.shows;
                    self.selection.show = match index {
                        Some(i) => {
                            shows[i] = Arc::new(preview.show);
                            i
                        }
                        None => {
                            shows.push(Arc::new(preview.show));
                            shows.len() - 1
                        }
                    };
                    self.selection.cue = 0;
                    self.changed(w, cx);
                    self.status = "Applied quick edit • Undo restores the previous project".into();
                } else {
                    self.status = "No changes".into();
                }
            }
        }
        Ok(())
    }
}
