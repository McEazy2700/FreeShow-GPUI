//! Authenticated project edits. None of these requests takes a cue, fires
//! occurrence actions or changes the selected show.
use super::command::text;
use crate::{Desk, Project, Show, V, json};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use std::sync::Arc;

mod model;
#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq)]
pub(super) struct Edit {
    show: String,
    op: Operation,
}

#[derive(Debug, PartialEq)]
enum Operation {
    Layout(String),
    Disable {
        layout: Option<String>,
        index: usize,
        value: Option<bool>,
    },
    Add(String),
    Move {
        from: usize,
        to: usize,
    },
}

pub(super) fn parse(data: &V) -> Result<Edit> {
    let action = text(data, "action")?;
    let allowed: &[&str] = match action {
        "change_layout" => &["layoutId"],
        "disable_slide" => &["layoutId", "index", "value"],
        "add_group" => &["groupId"],
        "rearrange_groups" => &["from", "to"],
        _ => anyhow::bail!("Unknown arrangement action"),
    };
    // A typo in a target field must never silently edit the active layout.
    ensure!(
        data.as_object()
            .context("Missing fields")?
            .keys()
            .all(|k| matches!(k.as_str(), "action" | "showId") || allowed.contains(&k.as_str())),
        "Unexpected arrangement field"
    );
    let show = if action == "disable_slide" && data.get("showId").is_none() {
        "active"
    } else {
        text(data, "showId")?
    };
    let position = |key: &str| -> Result<usize> {
        let n = data[key]
            .as_u64()
            .filter(|n| *n < 20_000)
            .context("Use a zero-based position")?;
        Ok(n as usize)
    };
    let op = match action {
        "change_layout" => Operation::Layout(text(data, "layoutId")?.into()),
        "add_group" => Operation::Add(text(data, "groupId")?.into()),
        "rearrange_groups" => Operation::Move {
            from: position("from")?,
            to: position("to")?,
        },
        "disable_slide" => Operation::Disable {
            layout: data
                .get("layoutId")
                .map(|_| text(data, "layoutId").map(str::to_owned))
                .transpose()?,
            index: position("index")?,
            value: match data.get("value") {
                None => None,
                Some(v) if v == true || v == "true" => Some(true),
                Some(v) if v == false || v == "false" => Some(false),
                Some(_) => anyhow::bail!("Expected a boolean value"),
            },
        },
        _ => unreachable!(),
    };
    Ok(Edit {
        show: show.into(),
        op,
    })
}

impl Desk {
    pub(super) fn api_arrangement(
        &mut self,
        edit: Edit,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(!self.locked, "Output locked");
        ensure!(
            matches!(self.page, "Show" | "API") && self.popup.is_none() && !self.marks.active(),
            "Close the current tool or selection before editing the layout"
        );
        self.check_quick_edit(cx)?;
        self.check_scene_draft(cx)?;
        ensure!(
            !self.editor.changed(self.show(), cx),
            "Finish the current slide draft first"
        );
        let index = model::locate(self.project(), self.selection.show, &edit.show)?;
        let old = self.project().shows[index].clone();
        let selected = index == self.selection.show;
        let live = self
            .screen
            .position
            .as_ref()
            .filter(|(key, _)| key == &old.key)
            .map(|(_, n)| *n);
        let affects_order =
            !matches!(&edit.op, Operation::Disable {layout:Some(id),..} if id != old.layout());
        ensure!(
            !affects_order
                || !(selected || live.is_some())
                || (self.screen.advance.is_none() && !self.advance_on_end),
            "Stop automatic slide advance before changing the layout"
        );
        let Some(next) = model::prepare(&old, &edit.op)? else {
            return Ok(());
        };
        let map = |n| model::remap(&old, &next, &edit.op, n);
        let private_position = selected.then(|| map(self.selection.cue).unwrap_or(0));
        let live_position = if let Some(n) = live {
            ensure!(
                self.screen
                    .current
                    .as_ref()
                    .zip(old.cues.get(n))
                    .is_some_and(|(a, b)| a.id == b.id),
                "Clear the previous output before editing this show"
            );
            Some(map(n).context("The new layout omits the live occurrence. Clear output first")?)
        } else {
            None
        };

        // No fallible operations past this point. Leave the entire live frame
        // and the stage's current take frozen, including dynamically resolved
        // content. Only the navigation cursor follows the moved occurrence.
        self.checkpoint();
        self.macros.disarm();
        self.selection.project.shows[index] = Arc::new(next);
        if let Some(n) = live_position {
            self.screen.position = Some((old.key.clone(), n));
        }
        if let Some(n) = private_position {
            self.selection.cue = n;
            self.reset_editor(w, cx);
            self.reveal();
        }
        if self.finder.active {
            self.find(w, cx);
        }
        self.writer.enqueue(self.project());
        cx.notify();
        Ok(())
    }
}
