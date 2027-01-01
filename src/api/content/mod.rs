//! Authenticated show edits. No content request can take a slide, insert
//! arbitrary JSON into the show, or resolve a supplied filename.
use crate::{Desk, Project, Show, V, json, quickedit::api as plain, templates::Library};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use std::sync::Arc;
mod document;
mod guard;
#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq)]
pub(super) struct Edit {
    expected: Option<u64>,
    request: Request,
}

#[derive(Debug, PartialEq)]
enum Request {
    Plain(String, String),
    Document(String, V),
    Template(String),
    Create {
        text: String,
        name: Option<String>,
        category: Option<String>,
        overwrite: bool,
    },
}

fn fields(value: &V, allowed: &[&str]) -> Result<()> {
    let obj = value.as_object().context("Expected a JSON object")?;
    ensure!(
        !obj.is_empty() && obj.keys().all(|k| allowed.contains(&k.as_str())),
        "Unsupported show field"
    );
    Ok(())
}
fn literal(s: &str, multiline: bool) -> Result<&str> {
    ensure!(
        !s.contains(['{', '}'])
            && s.chars()
                .all(|c| !c.is_control() || multiline && matches!(c, '\t' | '\r' | '\n')),
        "Use literal show text without dynamic fields"
    );
    Ok(s)
}
fn title(s: &str) -> Result<&str> {
    let name = literal(s, false)?.trim();
    ensure!(
        !name.is_empty() && name.len() <= 256,
        "Use a title of 1–256 bytes"
    );
    Ok(name)
}
fn identifier(v: &V) -> Result<String> {
    let id = v.as_str().context("Specify an existing ID")?;
    ensure!(
        !id.is_empty()
            && id.trim() == id
            && id.len() <= 256
            && !id.contains(['/', '\\'])
            && !id.chars().any(char::is_control),
        "Invalid ID"
    );
    Ok(id.to_owned())
}
pub(super) fn parse(data: &V) -> Result<Edit> {
    let expected = data
        .get("expectedRevision")
        .map(|v| v.as_u64().context("Use an integer project revision"))
        .transpose()?;
    let request = if expected.is_some() {
        let mut args = data.clone();
        args.as_object_mut()
            .context("Missing request")?
            .remove("expectedRevision");
        decode(&args)?
    } else {
        decode(data)?
    };
    Ok(Edit { expected, request })
}

fn decode(data: &V) -> Result<Request> {
    ensure!(
        serde_json::to_vec(data)?.len() <= 8192,
        "Content request exceeds 8 KiB"
    );
    let body = |key: &str| -> Result<String> {
        let value = literal(data[key].as_str().context("Specify text")?, true)?;
        ensure!(!value.trim().is_empty(), "Add some show text");
        Ok(value.to_owned())
    };
    Ok(match data["action"].as_str() {
        Some("set_plain_text") => {
            fields(data, &["action", "id", "value"])?;
            let key = data
                .get("id")
                .map(identifier)
                .transpose()?
                .unwrap_or_else(|| "active".into());
            Request::Plain(key, body("value")?)
        }
        Some("set_show") => {
            fields(data, &["action", "id", "value"])?;
            let key = identifier(&data["id"])?;
            let doc = if let Some(raw) = data["value"].as_str() {
                serde_json::from_str(raw)?
            } else {
                data["value"].clone()
            };
            fields(
                &doc,
                &["name", "meta", "category", "slides", "settings", "layouts"],
            )?;
            Request::Document(key, doc)
        }
        Some("set_template") => {
            fields(data, &["action", "id"])?;
            Request::Template(identifier(&data["id"])?)
        }
        Some("create_show") => {
            fields(data, &["action", "text", "name", "category", "overwrite"])?;
            let overwrite = match data.get("overwrite") {
                Some(v) => v.as_bool().context("Use a boolean overwrite flag")?,
                None => false,
            };
            let name = data
                .get("name")
                .map(|v| title(v.as_str().context("Specify a title")?).map(str::to_owned))
                .transpose()?;
            ensure!(
                !overwrite || name.is_some(),
                "Overwrite requires an exact title"
            );
            let category = match data.get("category") {
                Some(v) if v.is_null() || v == "" => Some(String::new()),
                Some(v) => Some(identifier(v)?),
                None => None,
            };
            Request::Create {
                text: body("text")?,
                name,
                category,
                overwrite,
            }
        }
        _ => anyhow::bail!("Unsupported content action"),
    })
}

fn category(p: &Project, show: &mut Show, key: &str) -> Result<()> {
    if key.is_empty() {
        show.data["category"] = V::Null;
    } else {
        let store = p.interchange_data.as_deref().unwrap_or(&V::Null);
        let row = &store["manifest"]["categories"][key];
        ensure!(
            key.len() <= 128
                && row.is_object()
                && row["archived"] != true
                && row["archive"] != true,
            "Choose an active category"
        );
        guard::unlocked(row)?;
        show.data["category"] = json!(key);
    }
    Ok(())
}

struct Change {
    index: usize,
    show: Show,
}

fn prepare(
    p: &Project,
    selected: usize,
    request: Request,
    library: &Library,
) -> Result<Option<Change>> {
    guard::project(p)?;
    // Creation is an append to the current project. An explicit overwrite
    // is an edit of one uniquely identified existing row, never a deletion.
    let index = match &request {
        Request::Plain(key, _) | Request::Document(key, _) => guard::locate(p, selected, key)?,
        Request::Template(_) => guard::locate(p, selected, "active")?,
        Request::Create {
            overwrite, name, ..
        } => {
            let mut matches = p
                .shows
                .iter()
                .enumerate()
                .filter(|(_, s)| Some(s.name()) == name.as_deref());
            if *overwrite && let Some((i, _)) = matches.next() {
                ensure!(matches.next().is_none(), "Multiple shows have this title");
                guard::locate(p, i, "active")?
            } else {
                p.shows.len()
            }
        }
    };
    let old = p.shows.get(index).map(Arc::as_ref);
    if let Some(s) = old {
        guard::show(s)?;
    } else {
        ensure!(
            p.shows.len() < 512,
            "Project has reached the API show limit"
        );
    }
    let mut next = match request {
        Request::Create {
            text,
            name,
            category: label,
            ..
        } => {
            let mut candidate = if let Some(s) = old {
                plain::edit(s, &text, true)?
            } else {
                let mut created = plain::create(name.as_deref().unwrap_or(""), &text)?;
                ensure!(
                    !p.shows.iter().any(|s| s.key == created.key),
                    "Show ID collision"
                );
                let initial = title(created.name())?.to_owned();
                let mut name = initial.clone();
                let mut n = 2;
                while p.shows.iter().any(|s| s.name() == name) {
                    name = format!("{initial} ({n})");
                    n += 1;
                }
                created.data["name"] = json!(title(&name)?);
                created
            };
            if let Some(id) = label {
                category(p, &mut candidate, &id)?;
            }
            candidate
        }
        Request::Plain(_, text) => plain::edit(old.context("Missing show")?, &text, false)?,
        Request::Document(_, doc) => document::edit(p, index, &doc)?,
        Request::Template(id) => library.apply_api_template(&id, old.context("Missing show")?)?,
    };
    guard::budget(&next)?;
    if let Some(s) = old {
        // Templates may set modified even for an identical reapplication.
        if next.data.get("timestamps") != s.data.get("timestamps") {
            if let Some(value) = s.data.get("timestamps") {
                next.data["timestamps"] = value.clone();
            } else if let Some(map) = next.data.as_object_mut() {
                map.remove("timestamps");
            }
        }
        if next.data == s.data {
            return Ok(None);
        }
        guard::changed(s, &next)?;
    }
    next.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
    next.compile()?;
    ensure!(next.cues.len() <= 512, "Show exceeds the API slide limit");
    if let Some(s) = old {
        ensure!(
            next.layout() == s.layout()
                && next.cues.len() >= s.cues.len()
                && s.cues
                    .iter()
                    .zip(&next.cues)
                    .all(|(a, b)| a.id == b.id && a.index == b.index && a.child == b.child),
            "The operation would change existing slide references"
        );
    }
    Ok(Some(Change { index, show: next }))
}

impl Desk {
    pub(super) fn api_content(
        &mut self,
        edit: Edit,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            !self.locked
                && matches!(self.page, "Show" | "API")
                && self.popup.is_none()
                && !self.marks.active(),
            "Unlock output and close open tools or selections before editing shows"
        );
        ensure!(
            edit.expected.is_none_or(|n| n == self.writer.revision()),
            "Project changed. Refresh first"
        );
        let request = edit.request;
        self.check_quick_edit(cx)?;
        self.check_scene_draft(cx)?;
        ensure!(
            !self.editor.changed(self.show(), cx),
            "Finish the slide draft first"
        );
        let Some(Change { index, show }) = prepare(
            self.project(),
            self.selection.show,
            request,
            &self.templates,
        )?
        else {
            return Ok(());
        };
        let selected = index == self.selection.show;
        let live = self
            .screen
            .position
            .as_ref()
            .is_some_and(|(id, _)| id == &show.key);
        ensure!(
            !(live || selected) || self.screen.advance.is_none() && !self.advance_on_end,
            "Stop automatic slide advance before editing"
        );
        if live {
            let n = self.screen.position.as_ref().context("Missing live cue")?.1;
            ensure!(
                self.screen
                    .current
                    .as_ref()
                    .zip(show.cues.get(n))
                    .is_some_and(|(a, b)| a.id == b.id),
                "Clear the previous output before editing this show"
            );
        }

        // Publish only after validation and compilation. Existing live
        // frames, the stage snapshot, and the selected occurrence stay put.
        self.import_target.invalidate();
        self.checkpoint();
        self.macros.disarm();
        let inserted = index == self.project().shows.len();
        if inserted {
            self.selection.project.shows.push(Arc::new(show));
        } else {
            self.selection.project.shows[index] = Arc::new(show);
        }
        self.order.refresh(&self.selection.project);
        if selected {
            self.reset_editor(w, cx);
            self.reveal();
        }
        if self.finder.active {
            self.find(w, cx);
        }
        self.writer.enqueue(self.project());
        self.status = if inserted {
            "API • Added show"
        } else {
            "API • Updated show"
        }
        .into();
        cx.notify();
        Ok(())
    }
}
