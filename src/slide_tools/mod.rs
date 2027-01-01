//! Explicit operator tools. Avoid the file importer and the structured slide
//! clipboard here. A paste into a *new show* is plain text, never a document.
use crate::{Desk, Show, V, id, json, organization, sections};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use std::{collections::HashSet, sync::Arc};

mod halves;
mod split;
#[cfg(test)]
mod tests;

fn clipboard(text: &str, existing: &[Arc<Show>], category: Option<&str>) -> Result<Show> {
    ensure!(
        text.len() <= 256 * 1024,
        "Use File → Import for text larger than 256 KiB"
    );
    ensure!(
        !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t')
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
        "Clipboard contains hidden controls"
    );
    let normalized = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace(['\r', '\u{2028}'], "\n")
        .replace('\u{2029}', "\n\n");
    ensure!(
        normalized.lines().take(2049).count() <= 2048,
        "Import at most 2048 text lines at once"
    );
    let mut pages: Vec<String> = vec![];
    let mut lines = Vec::new();
    for line in normalized.split('\n').chain(std::iter::once("")) {
        ensure!(line.len() <= 16 * 1024, "Clipboard line exceeds 16 KiB");
        if !line.trim().is_empty() {
            lines.push(line)
        } else if !lines.is_empty() {
            ensure!(pages.len() < 512, "Import at most 512 slides at once");
            pages.push(lines.join("\n"));
            lines.clear();
        }
    }
    let first = pages
        .first()
        .context("Copy text to the clipboard first")?
        .lines()
        .next()
        .unwrap_or("")
        .trim();
    // Avoid using paths, URLs, markup and field expressions as filenames.
    let base = if first.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*', '{', '}']) {
        "Clipboard".to_owned()
    } else {
        first
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(64)
            .collect()
    };
    let taken: HashSet<_> = existing.iter().map(|s| s.name().to_lowercase()).collect();
    let mut name = base.clone();
    for n in 2.. {
        if !taken.contains(&name.to_lowercase()) {
            break;
        }
        name = format!("{base} ({n})");
    }
    let pages = pages
        .iter()
        .map(|page| ("Verse", page.as_str()))
        .collect::<Vec<_>>();
    let mut show = Show::new(&name, &pages);
    if let Some(k) = category {
        show.data["category"] = json!(k)
    }
    for c in &show.cues {
        if c.text.contains('{') {
            show.data["slides"][&c.id]["items"][0]["gpuiLiteral"] = json!(true);
        }
    }
    Ok(show)
}

impl Desk {
    fn slide_tool_guard(&self, cx: &Context<Self>) -> Result<()> {
        ensure!(!self.locked, "Unlock output first");
        self.check_quick_edit(cx)?;
        self.check_scene_draft(cx)?;
        sections::writable(self.project())?;
        if let Some(data) = self.project().interchange_data.as_deref() {
            ensure!(
                data["manifest"]["project"]["readOnly"] != true,
                "This project is read-only"
            );
        }
        ensure!(
            !self.order.has_marks(),
            "Finish selecting project items first"
        );
        ensure!(
            self.page != "Edit" || !self.editor.changed(self.show(), cx),
            "Apply the slide edit first"
        );
        Ok(())
    }
    pub(crate) fn import_from_clipboard(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.slide_tool_guard(cx)?;
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .context("Copy plain text first")?;
        self.import_clipboard_text(&text, w, cx)
    }
    fn import_clipboard_text(
        &mut self,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.slide_tool_guard(cx)?;
        let category = match &self.organization.filter {
            organization::Filter::Category(k)
                if !self.organization.filter.label(self.project()).is_empty() =>
            {
                Some(k.as_str())
            }
            _ => None,
        };
        let show = clipboard(text, &self.project().shows, category)?;
        let n = show.cues.len();
        self.checkpoint();
        self.selection.show = self.project().shows.len();
        self.selection.project.shows.push(Arc::new(show));
        self.selection.cue = 0;
        self.page = "Show";
        self.drawer = "";
        self.marks = Default::default();
        self.changed(w, cx);
        self.status = format!("Imported {n} clipboard slide(s) into a new show");
        Ok(())
    }
    pub(crate) fn split_slide(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.slide_tool_guard(cx)?;
        ensure!(self.page == "Show", "Open Show to cut slides in half");
        ensure!(
            !sections::locked(self.project(), self.show()),
            "This project entry is locked"
        );
        if let Some(data) = self.project().interchange_data.as_deref() {
            ensure!(
                data["entries"][&self.show().key]["entry"]["readOnly"] != true,
                "This project entry is read-only"
            );
        }
        self.sync_marks();
        let selected = if self.marks.active() {
            (0..self.show().cues.len())
                .filter(|i| self.marks.contains(*i))
                .collect()
        } else {
            vec![self.selection.cue]
        };
        let (next, count) = split::apply(self.show(), &selected)?;
        // Refind the first half by occurrence within the parent group.
        let cue = self.cue();
        let number = self.show().cues[..self.selection.cue]
            .iter()
            .filter(|c| c.id == cue.id && c.index == cue.index)
            .count();
        let selected = next
            .cues
            .iter()
            .enumerate()
            .filter(|(_, c)| c.id == cue.id && c.index == cue.index)
            .nth(number)
            .map(|(i, _)| i)
            .context("Split slide no longer available")?;
        self.checkpoint();
        self.selection.project.shows[self.selection.show] = Arc::new(next);
        self.selection.cue = selected;
        self.marks = Default::default();
        self.changed(w, cx);
        self.status = format!("Cut {count} slide(s) in half");
        Ok(())
    }
}
