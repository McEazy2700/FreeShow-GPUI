//! The saved project row, not the show document or the audience cue, owns
//! a played flag. Repeated references can therefore have different marks.
use super::{Arc, Desk, Project, Show, Target, V, json, model};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub(super) enum Change {
    Row(usize, Option<bool>),
    Clear,
}

fn flag(entry: &V, key: &str) -> Result<bool> {
    match entry.get(key) {
        Some(value) => value.as_bool().context("Invalid project flag"),
        None => Ok(false),
    }
}

fn status(store: &V, show: &Show) -> Result<(bool, bool)> {
    let slot = &store["entries"][&show.key];
    let entry = &slot["entry"];
    ensure!(
        (slot.is_null() || slot.is_object()) && (entry.is_null() || entry.is_object()),
        "Invalid project reference"
    );
    let locked = flag(entry, "locked")? || flag(&show.data, "locked")?;
    Ok((flag(entry, "played")?, locked))
}

// Prefix entries belong to sections and unsupported project items. They
// move with their visible row, or into the trailing list on row removal.
fn collect_hidden<'a>(
    items: &V,
    key: Option<&'a str>,
    sections_locked: bool,
    marked: &mut Vec<(Option<&'a str>, usize)>,
) -> Result<()> {
    if items.is_null() {
        return Ok(());
    }
    for (i, entry) in items
        .as_array()
        .context("Invalid project references")?
        .iter()
        .enumerate()
    {
        ensure!(entry.is_object(), "Invalid project reference");
        if flag(entry, "played")? {
            ensure!(
                !flag(entry, "locked")? && !(sections_locked && entry["type"] == "section"),
                "A played project item is locked"
            );
            marked.push((key, i));
        }
    }
    Ok(())
}

// Validate before cloning the metadata. An explicit set to the current
// value and clearing a project with no marks are true no-ops.
pub(super) fn prepare(project: &Project, change: Change) -> Result<Option<Arc<V>>> {
    let store = project.interchange_data.as_deref().unwrap_or(&V::Null);
    let manifest = &store["manifest"];
    let service = &manifest["project"];
    let entries = &store["entries"];
    ensure!(
        [store, manifest, service, entries]
            .into_iter()
            .all(|v| v.is_null() || v.is_object()),
        "Invalid project metadata"
    );
    ensure!(!flag(service, "locked")?, "Project is locked");

    let updated = match change {
        Change::Row(index, requested) => {
            let show = project.shows.get(index).context("Missing show")?;
            ensure!(
                !show.key.is_empty()
                    && project
                        .shows
                        .iter()
                        .filter(|item| item.key == show.key)
                        .count()
                        == 1,
                "Ambiguous project reference"
            );
            let (played, locked) = status(store, show)?;
            ensure!(!locked, "Project item is locked");
            let next = requested.unwrap_or(!played);
            if next == played {
                return Ok(None);
            }
            let mut updated = store.clone();
            let entry = &mut updated["entries"][&show.key]["entry"];
            if entry.is_null() {
                *entry =
                    json!({"id":show.key,"type":"show","name":show.name(),"layout":show.layout()});
            }
            entry["played"] = json!(next);
            updated
        }
        Change::Clear => {
            let mut marked = Vec::new();
            let mut seen = HashSet::new();
            for show in &project.shows {
                ensure!(
                    !show.key.is_empty() && seen.insert(&show.key),
                    "Ambiguous project reference"
                );
                let (played, locked) = status(store, show)?;
                if played {
                    ensure!(!locked, "A played project item is locked");
                    marked.push(&show.key);
                }
            }
            let mut hidden = Vec::new();
            let sections_locked = flag(service, "sectionsLocked")?;
            if let Some(entries) = entries.as_object() {
                for (key, slot) in entries {
                    collect_hidden(&slot["before"], Some(key), sections_locked, &mut hidden)?;
                }
            }
            collect_hidden(&store["after"], None, sections_locked, &mut hidden)?;
            if marked.is_empty() && hidden.is_empty() {
                return Ok(None);
            }
            let mut updated = store.clone();
            for key in marked {
                updated["entries"][key]["entry"]["played"] = json!(false);
            }
            for (key, i) in hidden {
                let items = match key {
                    Some(key) => &mut updated["entries"][key]["before"],
                    None => &mut updated["after"],
                };
                items[i]["played"] = json!(false);
            }
            updated
        }
    };
    Ok(Some(Arc::new(updated)))
}

impl Desk {
    pub(crate) fn mark_active_as_played(
        &mut self,
        value: Option<bool>,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.apply_played(Change::Row(self.selection.show, value), cx)
    }
    pub(crate) fn unmark_all_as_played(
        &mut self,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.apply_played(Change::Clear, cx)
    }
    fn apply_played(&mut self, change: Change, cx: &mut Context<Self>) -> Result<()> {
        ensure!(!self.locked, "Output locked");
        ensure!(self.page != "Edit", "Editor active");
        self.check_quick_edit(cx)?;
        self.check_scene_draft(cx)?;
        let Some(updated) = prepare(self.project(), change)? else {
            return Ok(());
        };
        self.checkpoint();
        self.selection.project.interchange_data = Some(updated);
        // A remote mark can arrive while a context menu is visible. Keep
        // the toggle label accurate without disturbing an ongoing rename.
        let project = &self.selection.project;
        if let Some(popup) = self.popup.as_mut()
            && let Target::Show(i) = popup.target
            && !popup.confirm
            && popup.rename.is_none()
            && i < project.shows.len()
        {
            popup.choices = model::project_choices(project, i);
        }
        // Avoid changed(), which stops timers, clears the timeline and
        // replaces editor state. Metadata alone needs no new render target.
        self.writer.enqueue(self.project());
        cx.notify();
        Ok(())
    }
}
