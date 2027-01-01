//! Transpose native FreeShow chord annotations without flattening the show
//! through a plain text editor or interpreting audience lyrics as markup.
mod controls;
mod model;
#[cfg(test)]
mod tests;

use crate::{Desk, Project, Show, V, json};
use anyhow::{Context as _, Result, ensure};
use gpui::{App, Context, Window};
use std::sync::Arc;

#[derive(Debug, PartialEq)]
pub(crate) struct Request {
    id: String,
    step: i8,
}

impl Request {
    pub(crate) fn parse(data: &V) -> Result<Self> {
        let step = match data["action"].as_str() {
            Some("transpose_show_up") => 1,
            Some("transpose_show_down") => -1,
            _ => anyhow::bail!("Unknown transposition"),
        };
        ensure!(
            data.as_object()
                .is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "action" | "id"))),
            "Specify an existing show ID"
        );
        let id = match data.get("id") {
            None => "active",
            Some(v) => v
                .as_str()
                .filter(|s| {
                    !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
                })
                .context("Invalid show ID")?,
        };
        Ok(Self {
            id: id.to_owned(),
            step,
        })
    }
}

// IDs address native project rows. An unresolved or repeated ID must never
// cause a fallback to the selected show.
fn locate(p: &Project, selected: usize, id: &str) -> Result<usize> {
    let index = if id == "active" {
        selected
    } else {
        p.shows
            .iter()
            .position(|s| s.key == id)
            .context("Show not found")?
    };
    let show = p.shows.get(index).context("Missing show")?;
    ensure!(
        !show.key.trim().is_empty() && p.shows.iter().filter(|s| s.key == show.key).count() == 1,
        "Ambiguous show reference"
    );
    let store = p.interchange_data.as_deref().unwrap_or(&V::Null);
    let slot = &store["entries"][&show.key];
    let entry = &slot["entry"];
    for v in [
        store,
        &store["manifest"],
        &store["manifest"]["project"],
        &store["entries"],
        slot,
        entry,
        &show.data,
    ] {
        ensure!(
            v.is_null() || model::writable(v),
            "Unlock the project and show before transposing"
        );
    }
    ensure!(
        entry["type"].is_null() || entry["type"] == "" || entry["type"] == "show",
        "Choose a show entry"
    );
    Ok(index)
}

pub(crate) fn transpose_show(show: &mut Show, step: i8) -> Result<usize> {
    let changes = model::Changes::plan(show, step)?;
    Ok(changes.apply(show))
}

pub(crate) fn summary(n: usize, step: i8) -> String {
    let chords = if n == 1 { "chord" } else { "chords" };
    let units = if step.unsigned_abs() == 1 {
        "semitone"
    } else {
        "semitones"
    };
    format!("Transposed {n} {chords} by {step:+} {units}")
}

impl Desk {
    // The existing Edit transaction applies the draft and the semitone
    // change to a private copy, then publishes both in one undo checkpoint.
    pub(crate) fn check_transpose_edit(&self, cx: &App) -> Result<()> {
        ensure!(
            !self.locked && self.page == "Edit",
            "Unlock output and open Edit first"
        );
        locate(self.project(), self.selection.show, "active")?;
        if self.editor.changed(self.show(), cx) {
            model::check_draft(self.show(), &self.editor.cue.id, self.editor.style.item)?;
        }
        Ok(())
    }

    pub(crate) fn api_transpose(
        &mut self,
        request: Request,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(!self.locked, "Output locked");
        ensure!(
            matches!(self.page, "Show" | "API") && self.popup.is_none() && !self.marks.active(),
            "Close the current tool or selection before transposing"
        );
        self.check_quick_edit(cx)?;
        self.check_scene_draft(cx)?;
        ensure!(
            !self.editor.changed(self.show(), cx),
            "Finish the current slide draft first"
        );
        let index = locate(self.project(), self.selection.show, &request.id)?;
        let source = &self.project().shows[index];
        let changes = model::Changes::plan(source, request.step)?;
        let mut next = (**source).clone();
        let n = changes.apply(&mut next);
        next.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
        next.compile()?;

        // The live stage must keep the take that the musicians are reading.
        // Do not run a cue, change selection, or reset the advance timer.
        self.checkpoint();
        self.macros.disarm();
        self.selection.project.shows[index] = Arc::new(next);
        if index == self.selection.show {
            self.reset_editor(w, cx);
        }
        if self.finder.active {
            self.find(w, cx);
        }
        self.writer.enqueue(self.project());
        self.status = summary(n, request.step);
        cx.notify();
        Ok(())
    }
}
