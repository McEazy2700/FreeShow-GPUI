use super::{Operation, Project, Show, V, json};
use anyhow::{Context as _, Result, ensure};
use std::collections::HashSet;
mod advance;

fn unlocked(value: &V) -> Result<()> {
    ensure!(
        value.is_object() || value.is_null(),
        "Malformed project data"
    );
    ensure!(
        value.get("locked").is_none_or(|v| v == false),
        "Show, layout or affected content is locked"
    );
    Ok(())
}

pub(super) fn locate(project: &Project, selected: usize, key: &str) -> Result<usize> {
    let index = if key == "active" {
        selected
    } else {
        project
            .shows
            .iter()
            .position(|s| s.key == key)
            .context("Unknown show")?
    };
    let show = project.shows.get(index).context("Missing show")?;
    ensure!(
        !show.key.is_empty() && project.shows.iter().filter(|s| s.key == show.key).count() == 1,
        "Ambiguous show reference"
    );
    let store = project.interchange_data.as_deref().unwrap_or(&V::Null);
    let slot = &store["entries"][&show.key];
    let entry = &slot["entry"];
    for v in [
        store,
        &store["manifest"],
        &store["manifest"]["project"],
        &store["entries"],
        slot,
        entry,
    ] {
        unlocked(v)?;
    }
    ensure!(
        entry["type"].is_null() || entry["type"] == "" || entry["type"] == "show",
        "Only show entries support layouts"
    );
    Ok(index)
}

fn rows<'a>(show: &'a Show, layout: &str) -> Result<&'a [V]> {
    let arrangement = &show.data["layouts"][layout];
    unlocked(arrangement)?;
    let rows = arrangement["slides"].as_array().context("Missing layout")?;
    ensure!(
        !rows.is_empty() && rows.len() <= 20_000,
        "Invalid layout length"
    );
    Ok(rows)
}

fn slide_unlocked(slide: &V) -> Result<()> {
    unlocked(slide)?;
    if !slide["items"].is_null() {
        for item in slide["items"].as_array().context("Invalid slide items")? {
            unlocked(item)?;
        }
    }
    Ok(())
}

fn child_id(child: &V) -> Result<&str> {
    child
        .as_str()
        .or_else(|| child[0].as_str())
        .context("Malformed child reference")
}

fn editable(show: &Show, row: &V, only_child: Option<&str>) -> Result<()> {
    unlocked(row)?;
    let root = &show.data["slides"][row["id"].as_str().context("Missing group")?];
    slide_unlocked(root)?;
    for link in root["children"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        let id = child_id(link)?;
        if only_child.is_none_or(|s| s == id) {
            if link[1].is_object() {
                unlocked(&link[1])?;
            }
            unlocked(&row["children"][id])?;
            slide_unlocked(&show.data["slides"][id])?;
        }
    }
    Ok(())
}

// The normal compiler tolerates some legacy data for display. Never address
// a flattened edit through an ambiguous or silently skipped child reference.
fn validate(show: &Show, layout: &str) -> Result<()> {
    let mut total = 0;
    let mut seen = HashSet::new();
    for row in rows(show, layout)? {
        let root_id = row["id"].as_str().context("Missing group reference")?;
        let root = &show.data["slides"][root_id];
        ensure!(
            root.is_object() && (root["children"].is_null() || root["children"].is_array()),
            "Missing or invalid group"
        );
        ensure!(
            row["children"].is_null() || row["children"].is_object(),
            "Invalid child options"
        );
        ensure!(
            row.get("disabled").is_none_or(V::is_boolean),
            "Invalid group state"
        );
        let children = root["children"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        total += 1 + children.len();
        ensure!(total <= 20_000, "Too many slides");
        seen.clear();
        for child in children {
            let id = child_id(child)?;
            ensure!(
                id != root_id && seen.insert(id),
                "Ambiguous child reference"
            );
            let slide = &show.data["slides"][id];
            ensure!(
                slide.is_object()
                    && (slide["children"].is_null()
                        || slide["children"].as_array().is_some_and(Vec::is_empty)),
                "Missing or nested child slide"
            );
            let opts = &row["children"][id];
            ensure!(
                (opts.is_null() || opts.is_object())
                    && opts.get("disabled").is_none_or(V::is_boolean),
                "Invalid child state"
            );
        }
    }
    Ok(())
}

pub(super) fn prepare(old: &Show, op: &Operation) -> Result<Option<Show>> {
    unlocked(&old.data)?;
    ensure!(
        old.data["settings"].is_object()
            && (old.data["timestamps"].is_object() || old.data["timestamps"].is_null()),
        "Invalid show metadata"
    );
    let active = old.layout();
    validate(old, active)?;
    let order = rows(old, active)?;
    let mut next = match op {
        Operation::Advance {
            seconds,
            expected_layout,
        } => {
            ensure!(
                expected_layout.as_deref().is_none_or(|id| id == active),
                "Active layout changed"
            );
            return advance::apply(old, order, *seconds);
        }
        Operation::Layout(id) => {
            if id == active {
                return Ok(None);
            }
            validate(old, id)?;
            let mut next = old.clone();
            next.data["settings"]["activeLayout"] = json!(id);
            next
        }
        Operation::Move { from, to } => {
            let affected = order
                .get((*from).min(*to)..=(*from).max(*to))
                .context("Missing group position")?;
            for row in affected {
                editable(old, row, None)?;
            }
            if from == to {
                return Ok(None);
            }
            let mut next = old.clone();
            let moved = next.order().remove(*from);
            next.order().insert(*to, moved);
            next
        }
        Operation::Add(group) => {
            // A link must name a real parent in this show, not a child,
            // an arbitrary global group, or a slide from a locked layout.
            let layouts = old.data["layouts"].as_object().context("Missing layouts")?;
            let (layout, row) =
                std::iter::once((active, order))
                    .chain(layouts.iter().filter_map(|(k, v)| {
                        Some((k.as_str(), v["slides"].as_array()?.as_slice()))
                    }))
                    .find_map(|(id, items)| {
                        items
                            .iter()
                            .find(|row| row["id"] == group.as_str())
                            .map(|r| (id, r))
                    })
                    .context("Unknown parent group")?;
            if layout != active {
                validate(old, layout)?;
            }
            editable(old, row, None)?;
            let mut next = old.clone();
            next.order().push(json!({"id":group}));
            validate(&next, active)?;
            next
        }
        Operation::Disable {
            layout,
            index,
            value,
        } => {
            let target = layout.as_deref().unwrap_or(active);
            let mut next = old.clone();
            if target != active {
                validate(old, target)?;
                next.data["settings"]["activeLayout"] = json!(target);
                next.compile()?;
            }
            let cue = next
                .cues
                .get(*index)
                .context("Missing slide position")?
                .clone();
            let row = rows(&next, target)?
                .get(cue.index)
                .context("Missing parent group")?;
            editable(&next, row, cue.child.then_some(cue.id.as_str()))?;
            let desired = value.unwrap_or(!cue.disabled);
            ensure!(
                desired || !cue.child || row["disabled"] != true,
                "Enable the parent group first"
            );
            if desired == cue.disabled {
                return Ok(None);
            }
            let row = &mut next.order()[cue.index];
            let options = if cue.child {
                &mut row["children"][&cue.id]
            } else {
                row
            };
            options["disabled"] = json!(desired);
            next.data["settings"]["activeLayout"] = json!(active);
            next
        }
    };
    next.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
    next.compile()?;
    Ok(Some(next))
}

// A slide id can occur many times. Keep a cursor on the very same group
// occurrence when moving, or on its ordinal repeat in the chosen layout.
pub(super) fn remap(old: &Show, next: &Show, op: &Operation, flat: usize) -> Option<usize> {
    let cue = old.cues.get(flat)?;
    let i = cue.index;
    let dest = match *op {
        Operation::Move { from, to } if i == from => to,
        Operation::Move { from, to } if from < i && i <= to => i - 1,
        Operation::Move { from, to } if to <= i && i < from => i + 1,
        Operation::Layout(_) => {
            let before = rows(old, old.layout()).ok()?;
            let root = &before.get(i)?["id"];
            let ordinal = before[..i].iter().filter(|r| r["id"] == *root).count();
            rows(next, next.layout())
                .ok()?
                .iter()
                .enumerate()
                .filter(|(_, r)| r["id"] == *root)
                .nth(ordinal)?
                .0
        }
        _ => i,
    };
    next.cues
        .iter()
        .position(|c| c.index == dest && c.id == cue.id && c.child == cue.child)
}
