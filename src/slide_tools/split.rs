use super::{Show, V, halves, id, json};
use crate::{position, string};
use anyhow::{Context, Result, ensure};
use std::collections::{HashMap, HashSet};

fn child(v: &V) -> Option<&str> {
    v.as_str().or_else(|| v[0].as_str())
}

fn cut(slide: &V, reference: Option<&str>) -> Result<Option<(V, V)>> {
    let Some(items) = slide["items"].as_array() else {
        return Ok(None);
    };
    let (mut a, mut b) = (slide.clone(), slide.clone());
    let mut changed = false;
    for (k, item) in items.iter().enumerate() {
        ensure!(position::writable(item), "This slide has a protected item");
        if !matches!(string(&item["type"]), "" | "text")
            || item["src"].is_string()
            || item["hidden"] == true
            || item["disabled"] == true
        {
            continue;
        }
        let Some((left, right)) = halves::lines(item, reference)? else {
            continue;
        };
        let footer = reference.is_some()
            && left.len() > 1
            && right.len() > 1
            && left.last() == right.last()
            && left.last().is_some_and(|l| {
                let text = halves::value(l);
                reference == Some(text.trim()) || text.contains("  ·  ")
            });
        a["items"][k]["lines"] = V::Array(left);
        b["items"][k]["lines"] = V::Array(right);
        halves::scripture(&mut a, &mut b, k, footer);
        changed = true;
    }
    if !changed {
        return Ok(None);
    }
    if let Some(values) = a.get_mut("customDynamicValues").and_then(V::as_object_mut) {
        for (key, v) in values {
            if key.starts_with("scripture") && key.ends_with("_reference_last") {
                *v = json!("")
            }
        }
    }
    let obj = b.as_object_mut().context("Invalid slide")?;
    for key in [
        "id",
        "globalGroup",
        "children",
        "actions",
        "triggers",
        "midi",
        "osc",
        "button",
    ] {
        obj.remove(key);
    }
    b["group"] = V::Null;
    b["color"] = V::Null;
    // Layout actions belong to the first half. Do not create additional
    // interactive output buttons on newly created slides.
    for item in b["items"].as_array_mut().context("Invalid slide items")? {
        if let Some(obj) = item.as_object_mut() {
            obj.remove("button");
        }
    }
    Ok(Some((a, b)))
}

type Group = HashMap<String, String>; // source slide ID -> continuation ID
fn adjust_children(parent: &mut V, id: &str, changes: &Group) -> Result<()> {
    ensure!(
        parent["children"].is_null() || parent["children"].is_array(),
        "Invalid child slides"
    );
    let mut out = vec![];
    if let Some(next) = changes.get(id) {
        out.push(json!(next))
    }
    let mut seen = HashSet::new();
    for old in parent["children"].as_array().into_iter().flatten() {
        out.push(old.clone());
        let child_id = child(old).context("Invalid child reference")?;
        ensure!(child_id != id, "A slide cannot be its own child");
        if let Some(next) = changes.get(child_id) {
            out.push(json!(next));
            seen.insert(child_id);
        }
    }
    ensure!(
        seen.len() + usize::from(changes.contains_key(id)) == changes.len(),
        "Missing child reference"
    );
    parent["children"] = V::Array(out);
    Ok(())
}

fn adjust_layouts(
    show: &mut Show,
    groups: &HashMap<String, Group>,
    children: &HashMap<String, String>,
) -> Result<()> {
    let mut count = 0usize;
    for layout in show.data["layouts"]
        .as_object_mut()
        .context("Missing layouts")?
        .values_mut()
    {
        let open = position::writable(layout);
        for entry in layout
            .get_mut("slides")
            .and_then(V::as_array_mut)
            .into_iter()
            .flatten()
        {
            let Some(parent) = entry["id"].as_str().map(str::to_owned) else {
                continue;
            };
            ensure!(
                !children.contains_key(&parent),
                "This child also appears as an independent group"
            );
            let Some(changes) = groups.get(&parent) else {
                continue;
            };
            count += changes.len();
            ensure!(count <= 40_000, "Too many linked slides to split at once");
            ensure!(
                open && position::writable(entry),
                "A linked layout or occurrence is locked"
            );
            ensure!(
                entry["children"].is_null() || entry["children"].is_object(),
                "Malformed child options"
            );
            for (key, new) in changes {
                let original = if key == &parent {
                    &*entry
                } else {
                    &entry["children"][key]
                };
                ensure!(
                    position::writable(original) && (original.is_object() || original.is_null()),
                    "Child options are protected or malformed"
                );
                let mut options = json!({});
                for name in [
                    "transition",
                    "mediaTransition",
                    "bindings",
                    "disabled",
                    "color",
                    "filter",
                ] {
                    if let Some(value) = original.get(name) {
                        options[name] = value.clone()
                    }
                }
                if options.as_object().is_some_and(|m| !m.is_empty()) {
                    entry["children"][new] = options;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn apply(source: &Show, selection: &[usize]) -> Result<(Show, usize)> {
    // Work exclusively on a draft. No history or mutable operator state is
    // touched until all occurrences and the resulting layout validate.
    ensure!(
        !source.data["slideDynamicValues"].is_array() && !source.data["dynamicValues"].is_array(),
        "Cannot shift index-based dynamic values. Use a show with per-slide fields"
    );
    let mut draft = source.clone();
    let mut groups = HashMap::<String, Group>::new();
    let mut children = HashMap::<String, String>::new();
    let mut done = HashSet::new();
    let mut count = 0;
    let scripture =
        source.data["origin"] == "scripture" || source.data["reference"]["type"] == "scripture";
    let entries = &source.data["layouts"][source.layout()]["slides"];
    for &i in selection {
        let cue = source.cues.get(i).context("Missing selected slide")?;
        let parent = string(&entries[cue.index]["id"]);
        if !done.insert(cue.id.as_str()) {
            continue;
        }
        position::validate(source, cue)?;
        let original = &source.data["slides"][&cue.id];
        let Some((first, second)) = cut(original, scripture.then_some(cue.group.as_str()))? else {
            continue;
        };
        if cue.child {
            ensure!(
                original["children"].is_null()
                    || original["children"].as_array().is_some_and(Vec::is_empty),
                "Nested child slides are unsupported"
            );
            children.insert(cue.id.clone(), parent.to_owned());
        }
        let next = id();
        draft.data["slides"][&cue.id] = first;
        draft.data["slides"][&next] = second;
        groups
            .entry(parent.to_owned())
            .or_default()
            .insert(cue.id.clone(), next);
        count += 1;
    }
    ensure!(
        count > 0,
        "Select a multiline slide or a longer phrase with a natural break"
    );
    for (parent, slide) in source.data["slides"]
        .as_object()
        .context("Missing slides")?
    {
        for c in slide["children"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(child)
        {
            ensure!(
                !groups.contains_key(c) && children.get(c).is_none_or(|owner| owner == parent),
                "A child belongs to more than one group. Make the group unique first"
            );
        }
    }
    for (parent, changes) in &groups {
        adjust_children(&mut draft.data["slides"][parent], parent, changes)?;
    }
    adjust_layouts(&mut draft, &groups, &children)?;
    draft.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
    draft.compile()?;
    Ok((draft, count))
}
