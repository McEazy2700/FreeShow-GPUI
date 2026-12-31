//! Copy-on-write project edits. Preserve unfamiliar trigger names, action
//! metadata, and the bindings of all other layout occurrences.
use super::model::{self, Arg, TYPES, entries, linked, spec};
use crate::{Project, V, id, json, string};
use anyhow::{Context, Result, ensure};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub(super) enum Edit {
    Create,
    Rename,
    Copy,
    Delete,
    Add(usize),
    Current,
    Update(usize),
    Duplicate(usize),
    Remove(usize),
    Shift(usize, isize),
    Attach(bool),
    Bind(usize, &'static str, bool),
}
fn object(v: &mut V) -> Result<&mut V> {
    if v.is_null() {
        *v = json!({})
    }
    ensure!(v.is_object(), "Invalid action object");
    Ok(v)
}
fn trigger(row: &V, i: usize) -> Result<String> {
    row["triggers"]
        .get(i)
        .and_then(V::as_str)
        .map(str::to_owned)
        .context("Step changed")
}
fn append(row: &mut V, base: &str, args: V, after: Option<usize>) -> Result<()> {
    let mut slot = base.to_owned();
    if row["triggers"]
        .as_array()
        .is_some_and(|list| list.iter().any(|k| k == base))
        || row["actionValues"].get(base).is_some()
    {
        slot = format!("{base}:{}", id());
    }
    object(&mut row["actionValues"])?[&slot] = args;
    let triggers = row["triggers"]
        .as_array_mut()
        .context("Invalid trigger list")?;
    ensure!(
        triggers.len() < model::MAX_STEPS,
        "Maximum 128 steps per action"
    );
    let pos = after.map_or(triggers.len(), |i| i.saturating_add(1));
    ensure!(pos <= triggers.len(), "Step changed");
    triggers.insert(pos, V::String(slot));
    Ok(())
}

fn attach(p: &mut Project, i: usize, n: usize, key: &str, add: bool) -> Result<()> {
    let name = string(&entries(p)[key]["name"]).to_owned();
    let s = Arc::make_mut(p.shows.get_mut(i).context("Show unavailable")?);
    let c = s.cues.get(n).context("Slide unavailable")?.clone();
    let parent = string(&s.data["layouts"][s.layout()]["slides"][c.index]["id"]);
    ensure!(
        s.data["locked"] != true
            && s.data["slides"][parent]["locked"] != true
            && s.data["slides"][&c.id]["locked"] != true,
        "Show or slide locked"
    );
    let entry = object(&mut s.order()[c.index])?;
    let opts = if c.child {
        object(&mut object(&mut entry["children"])?[&c.id])?
    } else {
        entry
    };
    let a = object(&mut opts["actions"])?;
    if a["slideActions"].is_null() {
        a["slideActions"] = json!([])
    }
    let list = a["slideActions"]
        .as_array_mut()
        .context("Invalid layout actions")?;
    let position = list.iter().position(|v| linked(v, key));
    if add {
        ensure!(position.is_none(), "Action already attached");
        ensure!(list.len() < model::MAX_STEPS, "Too many slide actions");
        list.push(json!({"id":id(),"name":name,"triggers":["run_action"],"actionValues":{"run_action":{"id":key}}}));
    } else {
        list.remove(position.context("Action is no longer attached")?);
    }
    object(&mut s.data["timestamps"])?["modified"] = json!(chrono::Utc::now().timestamp_millis());
    s.compile()?;
    Ok(())
}

pub(super) fn apply(
    p: &Project,
    slot: (usize, usize),
    selected: &str,
    edit: Edit,
    name: &str,
    input: &str,
) -> Result<(Project, String)> {
    let mut project = p.clone();
    let (show, n) = slot;
    if !matches!(edit, Edit::Create) {
        ensure!(
            entries(p).get(selected).is_some_and(V::is_object),
            "Choose an action"
        );
    }
    if let Edit::Bind(index, edge, assign) = edit {
        ensure!(matches!(edge, "press" | "release"), "Unknown pointer event");
        let show = Arc::make_mut(project.shows.get_mut(show).context("Show unavailable")?);
        let cue = show.cues.get(n).context("Slide unavailable")?.clone();
        let parent = string(&show.data["layouts"][show.layout()]["slides"][cue.index]["id"]);
        ensure!(
            show.data["locked"] != true
                && show.data["slides"][parent]["locked"] != true
                && show.data["slides"][&cue.id]["locked"] != true,
            "Show or slide locked"
        );
        let item = show.data["slides"][&cue.id]["items"]
            .get_mut(index)
            .context("Item unavailable")?;
        ensure!(
            item.is_object()
                && item["locked"] != true
                && cue.layers.iter().any(|l| l.item == index),
            "Item unavailable"
        );
        let binding = object(&mut item["button"])?;
        if assign {
            ensure!(
                binding[edge].is_null() || binding[edge] == "",
                "Remove the previous assignment first"
            );
            binding[edge] = json!(selected);
        } else {
            ensure!(binding[edge] == selected, "Assignment changed");
            binding.as_object_mut().unwrap().remove(edge);
        }
        object(&mut show.data["timestamps"])?["modified"] =
            json!(chrono::Utc::now().timestamp_millis());
        show.compile()?;
        return Ok((project, selected.into()));
    }
    if let Edit::Attach(add) = edit {
        attach(&mut project, show, n, selected, add)?;
        return Ok((project, selected.into()));
    }
    let container = project
        .interchange_data
        .get_or_insert_with(|| Arc::new(json!({})));
    let manifest = &mut object(Arc::make_mut(container))?["manifest"];
    if manifest.is_null() {
        *manifest = json!({"project":{"id":id(),"created":chrono::Utc::now().timestamp_millis(),"parent":"/"},"parentFolder":""})
    }
    ensure!(manifest["project"].is_object(), "Invalid project metadata");
    let table = object(&mut manifest["actions"])?;
    let mut selected = selected.to_owned();
    if matches!(edit, Edit::Create | Edit::Copy) {
        ensure!(
            table
                .as_object()
                .is_some_and(|a| a.len() < model::MAX_ACTIONS),
            "Maximum 256 actions"
        );
        let key = id();
        let mut row = if matches!(edit, Edit::Copy) {
            let mut copy = table[&selected].clone();
            copy["name"] = json!(format!(
                "{} copy",
                string(&copy["name"]).chars().take(36).collect::<String>()
            ));
            // Do not transfer keyboard, startup or hardware activation to a copy.
            for k in [
                "customActivation",
                "keypressActivate",
                "midi",
                "hid",
                "midiEnabled",
                "startupEnabled",
                "specificActivation",
            ] {
                if let Some(obj) = copy.as_object_mut() {
                    obj.remove(k);
                }
            }
            copy
        } else {
            json!({"name":model::checked(name)?,"triggers":[],"actionValues":{}})
        };
        if row.get("id").is_some() {
            row["id"] = json!(key)
        }
        table[&key] = row;
        selected = key;
    } else if matches!(edit, Edit::Delete) {
        table
            .as_object_mut()
            .context("Invalid action table")?
            .remove(&selected);
        selected.clear();
    } else {
        let row = &mut table[&selected];
        match edit {
            Edit::Rename => row["name"] = json!(model::checked(name)?),
            Edit::Current => {
                let s = p.shows.get(show).context("Show unavailable")?;
                ensure!(
                    s.cues.get(n).is_some_and(|c| !c.disabled),
                    "Slide unavailable"
                );
                append(
                    row,
                    "index_select_slide",
                    json!({"showId":s.key,"layoutId":s.layout(),"index":n}),
                    None,
                )?;
            }
            Edit::Add(i) => {
                let t = TYPES.get(i).context("Unknown step")?;
                append(row, t.0, model::args(t, input)?, None)?;
            }
            Edit::Update(i) => {
                let key = trigger(row, i)?;
                let t = spec(&key).context("Unsupported step")?;
                ensure!(t.2 != Arg::None, "Step has no parameters");
                ensure!(
                    row["triggers"].as_array().is_some_and(|triggers| triggers
                        .iter()
                        .filter(|k| **k == key)
                        .count()
                        == 1),
                    "Duplicate trigger ID"
                );
                let replacement = model::args(t, input)?;
                let values = object(&mut object(&mut row["actionValues"])?[&key])?;
                if t.0 == "change_variable" {
                    for field in [
                        "key",
                        "id",
                        "index",
                        "name",
                        "variableAction",
                        "value",
                        "text_set",
                        "text_set_number",
                    ] {
                        values.as_object_mut().unwrap().remove(field);
                    }
                }
                for (k, v) in replacement.as_object().into_iter().flatten() {
                    values[k] = v.clone();
                }
            }
            Edit::Duplicate(i) => {
                let key = trigger(row, i)?;
                let t = spec(&key).context("Cannot duplicate an unknown step")?;
                ensure!(
                    model::unconditional(row),
                    "Review conditions in FreeShow first"
                );
                let value = row["actionValues"][&key].clone();
                append(row, t.0, value, Some(i))?;
            }
            Edit::Shift(i, dir) => {
                let list = row["triggers"]
                    .as_array_mut()
                    .context("Invalid trigger list")?;
                let j = i.checked_add_signed(dir).context("Cannot move step")?;
                ensure!(i < list.len() && j < list.len(), "Cannot move step");
                list.swap(i, j);
            }
            Edit::Remove(i) => {
                let key = trigger(row, i)?;
                let list = row["triggers"]
                    .as_array_mut()
                    .context("Invalid trigger list")?;
                ensure!(i < list.len(), "Step unavailable");
                list.remove(i);
                if !list.iter().any(|k| *k == key) {
                    for field in ["actionValues", "conditions", "customData"] {
                        if let Some(map) = row.get_mut(field).and_then(V::as_object_mut) {
                            map.remove(&key);
                        }
                    }
                }
            }
            _ => anyhow::bail!("Unsupported edit"),
        }
    }
    Ok((project, selected))
}
