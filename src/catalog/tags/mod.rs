//! A project's own FreeShow tag definitions and show.quickAccess.tags.
//! A library is a read-only search source here. Only local project copies
//! are ever changed, via the operator's project history.
mod panel;
#[cfg(test)]
mod tests;
use crate::{
    Context, Desk, Field, Project, Show, Window, field, sections,
    show::{color, id, string},
    value,
};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value as V, json};
use std::{collections::BTreeSet, sync::Arc};

const MAX_TAGS: usize = 2048;
const MAX_ASSIGNED: usize = 128;
const MAX_NAME: usize = 96;
const DEFAULT: &str = "#63bbff";

fn data(p: &Project) -> &V {
    p.interchange_data.as_deref().unwrap_or(&V::Null)
}
fn definitions(p: &Project) -> &V {
    &data(p)["manifest"]["tags"]["show"]
}
fn definitions_mut(p: &mut Project) -> Result<&mut serde_json::Map<String, V>> {
    let m = crate::organization::manifest(p)?;
    ensure!(
        m["tags"].is_null() || m["tags"].is_object(),
        "Invalid project tags"
    );
    if m["tags"]["show"].is_null() {
        m["tags"]["show"] = json!({});
    }
    m["tags"]["show"]
        .as_object_mut()
        .context("Invalid show tag definitions")
}
fn ids(show: &Show) -> impl Iterator<Item = &str> {
    show.data["quickAccess"]["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(V::as_str)
}
fn assigned(show: &Show, key: &str) -> bool {
    ids(show).any(|k| k == key)
}

pub(super) fn extend_search(show: &Show, table: &V, header: &mut String) {
    if !table.is_object() {
        return;
    }
    for key in ids(show).take(MAX_ASSIGNED) {
        let name = string(&table[key]["name"]);
        if name.is_empty() || name.len() > MAX_NAME {
            continue;
        }
        // Both ordinary words and #prefix queries work without changing
        // how existing searches for literal '#' in user text behave.
        header.push_str(" #");
        header.push_str(&name.to_lowercase());
    }
}
#[derive(Default)]
pub(crate) struct Scope {
    doc: Option<Arc<V>>,
    selected: BTreeSet<String>,
}
impl Scope {
    pub(crate) fn filtered(&self) -> bool {
        !self.selected.is_empty()
    }
    pub(crate) fn matches(&self, show: &Show) -> bool {
        self.selected.iter().all(|k| assigned(show, k))
    }
    pub(crate) fn extend(&self, show: &Show, header: &mut String) {
        if let Some(data) = &self.doc {
            extend_search(show, &data["manifest"]["tags"]["show"], header)
        }
    }
}
fn check_row(p: &Project, i: usize) -> Result<()> {
    let show = p.shows.get(i).context("Select a show")?;
    ensure!(
        !sections::locked(p, show),
        "This project, row or show is locked"
    );
    let entry = &data(p)["entries"][&show.key]["entry"];
    ensure!(
        entry.get("type").is_none_or(|v| v == "show" || v == ""),
        "Select a show instead of a media cue"
    );
    let quick = &show.data["quickAccess"];
    ensure!(
        quick.is_object() || quick.is_null(),
        "Invalid quick access data"
    );
    let tags = &quick["tags"];
    ensure!(
        tags.is_null()
            || tags
                .as_array()
                .is_some_and(|keys| keys.len() <= MAX_TAGS && keys.iter().all(V::is_string)),
        "Invalid show tag assignments"
    );
    Ok(())
}

fn set_assignment(p: &mut Project, i: usize, key: &str, on: bool) -> Result<()> {
    check_row(p, i)?;
    let show = Arc::make_mut(&mut p.shows[i]);
    let mut keys = ids(show)
        .filter(|k| *k != key)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if on {
        ensure!(keys.len() < MAX_ASSIGNED, "Use at most 128 tags per show");
        keys.push(key.to_owned());
    }
    show.data["quickAccess"]["tags"] = json!(keys);
    Ok(())
}
fn check_users(p: &Project, key: &str) -> Result<()> {
    for (i, show) in p.shows.iter().enumerate() {
        if assigned(show, key) {
            check_row(p, i)?;
        }
    }
    // Project imports preserve opaque or unused definitions. A global edit
    // cannot silently change or orphan a tag on those hidden definitions.
    let retained = &data(p)["manifest"]["shows"];
    ensure!(
        retained.is_null() || retained.is_object(),
        "Invalid retained project data"
    );
    for (_, s) in retained.as_object().into_iter().flatten() {
        ensure!(
            !s["quickAccess"]["tags"]
                .as_array()
                .is_some_and(|v| v.iter().any(|k| k == key)),
            "This tag is used by a retained show outside the service"
        );
    }
    Ok(())
}

enum Edit<'a> {
    Save(Option<&'a str>, &'a str, &'a str),
    Toggle(&'a str),
    Delete(&'a str),
}
fn prepare(project: &Project, i: usize, edit: Edit<'_>) -> Result<Project> {
    sections::writable(project)?;
    let mut p = project.clone();
    let table = definitions(project);
    let existing = |key: &str| -> Result<()> {
        ensure!(
            table[key].is_object() && table[key].get("locked").is_none_or(|v| v == false),
            "Missing or locked tag"
        );
        Ok(())
    };
    match edit {
        Edit::Toggle(key) => {
            existing(key)?;
            let show = project.shows.get(i).context("Select a show")?;
            set_assignment(&mut p, i, key, !assigned(show, key))?;
        }
        Edit::Save(prior, name, hex) => {
            let name = name.trim();
            ensure!(
                !name.is_empty() && name.len() <= MAX_NAME && !name.chars().any(char::is_control),
                "Use a tag name of 1–96 bytes without control characters"
            );
            let hex = hex.trim();
            let hex = hex.strip_prefix('#').unwrap_or(hex);
            ensure!(
                hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
                "Use a six-digit tag color such as #63bbff"
            );
            let hex = format!("#{}", hex.to_ascii_lowercase());
            let lower = name.to_lowercase();
            ensure!(
                !table
                    .as_object()
                    .into_iter()
                    .flatten()
                    .any(|(k, v)| Some(k.as_str()) != prior
                        && string(&v["name"]).trim().to_lowercase() == lower),
                "That tag name already exists"
            );
            let key = if let Some(key) = prior {
                existing(key)?;
                check_users(project, key)?;
                ensure!(
                    table[key]["name"] != name || table[key]["color"] != hex,
                    "Tag already up to date"
                );
                key.to_owned()
            } else {
                ensure!(
                    table.as_object().is_none_or(|m| m.len() < MAX_TAGS),
                    "Too many show tags"
                );
                let key = id();
                set_assignment(&mut p, i, &key, true)?;
                key
            };
            let tag = definitions_mut(&mut p)?
                .entry(key)
                .or_insert_with(|| json!({}));
            tag["name"] = json!(name);
            tag["color"] = json!(hex);
        }
        Edit::Delete(key) => {
            existing(key)?;
            check_users(project, key)?;
            for (i, s) in project.shows.iter().enumerate() {
                if assigned(s, key) {
                    set_assignment(&mut p, i, key, false)?;
                }
            }
            definitions_mut(&mut p)?.remove(key);
        }
    }
    Ok(p)
}

#[derive(Debug, Clone)]
pub(crate) enum Action {
    Open,
    Close,
    Edit(String),
    Cancel,
    Save,
    Toggle(String),
    Filter(String),
    Clear,
    Delete(String, bool),
    Palette,
}

#[derive(Default)]
pub(super) struct State {
    selected: BTreeSet<String>,
    panel: Option<Panel>,
}
struct Panel {
    revision: u64,
    show: String,
    name: Field,
    color: Field,
    edit: Option<String>,
    confirm: Option<String>,
    keys: Vec<String>,
}
impl Desk {
    pub(crate) fn show_tag_scope(&mut self) -> Scope {
        let p = &self.selection.project;
        let table = definitions(p);
        let selected = &mut self.catalog.tags.selected;
        selected.retain(|k| table[k].is_object());
        Scope {
            doc: p.interchange_data.clone(),
            selected: selected.clone(),
        }
    }
    pub(crate) fn close_show_tags(&mut self) {
        self.catalog.tags.panel = None;
    }
    pub(crate) fn clear_show_tags(&mut self) {
        self.catalog.tags = Default::default();
    }
    pub(crate) fn show_tags_open(&self) -> bool {
        !self.pool.active()
            && self
                .catalog
                .tags
                .panel
                .as_ref()
                .is_some_and(|v| v.show == self.show().key && v.revision == self.writer.revision())
    }
    fn start_show_tags(
        &mut self,
        edit: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let table = definitions(self.project());
        ensure!(
            table.is_null() || table.is_object(),
            "Invalid project tag table"
        );
        ensure!(
            table.as_object().is_none_or(|m| m.len() <= MAX_TAGS),
            "More than 2,048 show tags"
        );
        let mut keys = table
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, v)| k.len() <= 512 && v.is_object())
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        keys.sort_by_cached_key(|k| {
            string(&table[k]["name"])
                .chars()
                .take(MAX_NAME)
                .collect::<String>()
                .to_lowercase()
        });
        let definition = edit.as_ref().and_then(|k| table.get(k)).unwrap_or(&V::Null);
        ensure!(edit.is_none() || definition.is_object(), "Missing tag");
        ensure!(
            string(&definition["name"]).len() <= 4096 && string(&definition["color"]).len() <= 128,
            "Oversized tag data"
        );
        let name = field(string(&definition["name"]), "Tag name", 1, w, cx);
        let color = field(
            definition["color"].as_str().unwrap_or(DEFAULT),
            "#RRGGBB",
            1,
            w,
            cx,
        );
        self.catalog.tags.panel = Some(Panel {
            revision: self.writer.revision(),
            show: self.show().key.clone(),
            edit,
            confirm: None,
            name,
            color,
            keys,
        });
        Ok(())
    }
    pub(super) fn tag_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        ensure!(
            self.drawer == "Shows" && !self.pool.active(),
            "Open Shows in the project"
        );
        match a {
            Open => return self.start_show_tags(None, w, cx),
            Close => {
                self.close_show_tags();
                return Ok(());
            }
            _ => ensure!(self.show_tags_open(), "Show changed • open Tags again"),
        }
        let state = &mut self.catalog.tags;
        let panel = state.panel.as_mut().context("Open Tags")?;
        let confirm = panel.confirm.take();
        let name = value(&panel.name, cx);
        let hex = value(&panel.color, cx);
        let selected = panel.edit.clone();
        let edit = match &a {
            Edit(key) => return self.start_show_tags(Some(key.clone()), w, cx),
            Cancel => return self.start_show_tags(None, w, cx),
            Palette => {
                const SWATCHES: [&str; 7] = [
                    DEFAULT, "#49ddad", "#ffc85c", "#ff8175", "#fe80be", "#b997ff", "#ffffff",
                ];
                let n = SWATCHES
                    .iter()
                    .position(|v| v.eq_ignore_ascii_case(hex.trim()))
                    .map_or(0, |i| (i + 1) % SWATCHES.len());
                panel
                    .color
                    .update(cx, |f, cx| f.set_value(SWATCHES[n], w, cx));
                return Ok(());
            }
            Filter(key) => {
                ensure!(
                    definitions(&self.selection.project)[key].is_object(),
                    "Missing tag"
                );
                if !state.selected.remove(key) {
                    state.selected.insert(key.clone());
                }
                self.find(w, cx);
                return Ok(());
            }
            Clear => {
                state.selected.clear();
                self.find(w, cx);
                return Ok(());
            }
            Delete(key, false) => {
                panel.confirm = Some(key.clone());
                return Ok(());
            }
            Delete(key, true) => {
                ensure!(
                    confirm.as_ref() == Some(key),
                    "Review the tag before deleting it"
                );
                self::Edit::Delete(key)
            }
            Toggle(key) => self::Edit::Toggle(key),
            Save => self::Edit::Save(selected.as_deref(), &name, &hex),
            _ => unreachable!(),
        };
        self.project_switch_guard(cx)?;
        let project = prepare(self.project(), self.selection.show, edit)?;
        self.checkpoint();
        self.selection.project = project;
        self.writer.enqueue(self.project());
        self.find(w, cx);
        if matches!(a, Toggle(_)) {
            // Keep an in-progress tag name or color while assigning other
            // labels. The list of definitions did not change.
            if let Some(panel) = &mut self.catalog.tags.panel {
                panel.revision = self.writer.revision();
            }
        } else {
            self.start_show_tags(None, w, cx)?;
        }
        self.status = match a {
            Delete(_, _) => "Tag deleted from the project",
            Toggle(_) => "Show tags updated",
            _ if selected.is_some() => "Tag updated",
            _ => "Tag created and assigned",
        }
        .into();
        Ok(())
    }
}
