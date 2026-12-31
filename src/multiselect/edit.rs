//! Build a new active layout from occurrence indices. Source JSON remains
//! immutable until every affected cue has passed validation.
use super::*;
use anyhow::Context as _;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    Disabled(bool),
    Duplicate,
    Delete,
    Earlier,
    Later,
}

pub(super) struct Change {
    pub show: Show,
    // Unlike a slide id, an old position identifies one particular repeat.
    pub remap: Vec<Option<usize>>,
    pub selection: Vec<bool>,
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
struct Slot {
    index: usize,
    copy: bool,
}

// Slide the selected runs one step without reversing their internal order.
// Duplicate as one ordered block immediately after the last selected entry.
fn plan(marks: &[bool], edit: Edit) -> Vec<Slot> {
    let mut slots = (0..marks.len())
        .map(|index| Slot { index, copy: false })
        .collect::<Vec<_>>();
    match edit {
        Edit::Delete => slots.retain(|s| !marks[s.index]),
        Edit::Duplicate => {
            if let Some(last) = marks.iter().rposition(|v| *v) {
                let copies = marks
                    .iter()
                    .enumerate()
                    .filter_map(|(index, &take)| take.then_some(Slot { index, copy: true }));
                slots.splice(last + 1..last + 1, copies);
            }
        }
        Edit::Earlier => {
            for i in 1..slots.len() {
                if marks[slots[i].index] && !marks[slots[i - 1].index] {
                    slots.swap(i - 1, i);
                }
            }
        }
        Edit::Later => {
            for i in (1..slots.len()).rev() {
                if marks[slots[i - 1].index] && !marks[slots[i].index] {
                    slots.swap(i - 1, i);
                }
            }
        }
        Edit::Disabled(_) => {}
    }
    slots
}

// Layout locks belong to each occurrence. Item locks belong to shared
// slide data and only need one scan, regardless of repeat count.
fn unlocked<'a>(source: &'a Show, i: usize, checked: &mut HashSet<&'a str>) -> Result<()> {
    let cue = &source.cues[i];
    let data = &source.data["slides"][&cue.id];
    ensure!(
        data["locked"] != true
            && source.options(cue)["locked"] != true
            && (!checked.insert(&cue.id)
                || !data["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|t| t["locked"] == true)),
        "Slide {} or one of its items is locked",
        i + 1
    );
    Ok(())
}

fn toggle(s: &mut Show, source: &Show, marks: &[bool], disabled: bool) -> Result<()> {
    let entries = s.order();
    let mut root = 0;
    let mut checked = HashSet::new();
    for (i, c) in source.cues.iter().enumerate() {
        if !c.child {
            root = i;
        }
        if !marks[i] {
            continue;
        }
        unlocked(source, i, &mut checked)?;
        unlocked(source, root, &mut checked)?;
        let entry = &mut entries[c.index];
        if c.child && entry["disabled"] == true {
            ensure!(disabled, "Enable the parent group first");
            // A disabled group suppresses its children without overwriting their flags.
            continue;
        }
        if (source.options(c)["disabled"] == true) != disabled {
            let opts = if c.child {
                &mut entry["children"][&c.id]
            } else {
                entry
            };
            opts["disabled"] = json!(disabled);
        }
    }
    Ok(())
}

// One large shared group can have thousands of occurrences. Count the bytes
// of *extra* slide definitions before cloning them into independent variants.
struct Budget(usize);
impl std::io::Write for Budget {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(buf.len())
            .ok_or_else(|| std::io::Error::other("Slide selection exceeds the copy size limit"))?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Variant {
    parent: String,
    copies: Vec<(String, String)>,
    removed: Vec<String>,
}

impl Variant {
    fn apply(&self, entry: &mut V) {
        entry["id"] = json!(self.parent);
        if let Some(map) = entry["children"].as_object_mut() {
            for (old, new) in &self.copies {
                if let Some(opts) = map.get(old).cloned() {
                    map.insert(new.clone(), opts);
                }
            }
            for old in &self.removed {
                map.remove(old);
            }
        }
    }
}

fn link_id(link: &V) -> Option<&str> {
    link.as_str().or_else(|| link[0].as_str())
}

// Retain unknown tuple fields and slide metadata. A partial edit forks just
// the affected parent, leaving other occurrences and layouts untouched.
fn variant(
    source: &Show,
    out: &mut Show,
    parent: &str,
    slots: &[Slot],
    count: usize,
    fork: bool,
    budget: &mut Budget,
) -> Result<Variant> {
    let data = &source.data["slides"][parent];
    ensure!(
        data["children"].is_null() || data["children"].is_array(),
        "Malformed child links"
    );
    let links = data["children"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut unique = HashSet::new();
    ensure!(
        links.len() == count
            && links
                .iter()
                .all(|v| link_id(v).is_some_and(|k| k != parent && unique.insert(k))),
        "Ambiguous child links"
    );
    let mut result = Variant {
        parent: if fork { id() } else { parent.into() },
        ..Default::default()
    };
    if fork {
        serde_json::to_writer(&mut *budget, data)?;
        out.data["slides"][&result.parent] = data.clone();
    }
    if links.is_empty() {
        return Ok(result);
    }
    let mut children = Vec::with_capacity(slots.len());
    for slot in slots {
        let mut link = links[slot.index].clone();
        let old = link_id(&link).context("Unknown child")?.to_owned();
        if slot.copy {
            let new = id();
            let child = &source.data["slides"][&old];
            serde_json::to_writer(&mut *budget, child)?;
            out.data["slides"][&new] = child.clone();
            if link.is_array() {
                link[0] = json!(new);
            } else {
                link = json!(new);
            }
            result.copies.push((old, new));
        } else {
            unique.remove(old.as_str());
        }
        children.push(link);
    }
    result.removed = unique.into_iter().map(str::to_owned).collect();
    out.data["slides"][&result.parent]["children"] = V::Array(children);
    Ok(result)
}

fn restructure(source: &Show, marks: &[bool], edit: Edit, out: &mut Change) -> Result<()> {
    let mut starts = source
        .cues
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (!c.child).then_some(i))
        .collect::<Vec<_>>();
    let groups = starts.iter().map(|&i| marks[i]).collect::<Vec<_>>();
    starts.push(marks.len());
    let mut refs = HashMap::new();
    for layout in source.data["layouts"].as_object().unwrap().values() {
        for item in layout["slides"].as_array().into_iter().flatten() {
            *refs.entry(string(&item["id"])).or_insert(0usize) += 1;
        }
    }
    let mut checked = HashSet::new();
    for (i, &marked) in marks.iter().enumerate() {
        if marked {
            unlocked(source, i, &mut checked)?;
            unlocked(source, starts[source.cues[i].index], &mut checked)?;
        }
    }
    let mut entries = std::mem::take(out.show.order())
        .into_iter()
        .map(Some)
        .collect::<Vec<_>>();
    let mut variants = HashMap::new();
    let mut budget = Budget(32 * 1024 * 1024);
    let order = plan(&groups, edit);
    let mut updated = Vec::with_capacity(order.len());
    ensure!(!order.is_empty(), "Keep at least one group in the layout");
    for (dest, slot) in order.into_iter().enumerate() {
        let g = slot.index;
        let start = starts[g];
        let end = starts[g + 1];
        let parent = &source.cues[start].id;
        let selected = &marks[start + 1..end];
        let mut entry = if slot.copy {
            source.options(&source.cues[start]).clone()
        } else {
            entries[g].take().context("Duplicate layout index")?
        };
        let children = if groups[g] {
            (0..selected.len())
                .map(|index| Slot {
                    index,
                    copy: slot.copy,
                })
                .collect()
        } else {
            plan(selected, edit)
        };
        let changed = children.len() != selected.len()
            || children
                .iter()
                .enumerate()
                .any(|(i, c)| c.index != i || c.copy);
        if matches!(edit, Edit::Earlier | Edit::Later) && dest != g {
            for i in start..end {
                unlocked(source, i, &mut checked)?;
            }
        }
        if slot.copy || changed {
            if matches!(edit, Edit::Earlier | Edit::Later) {
                for (i, c) in children.iter().enumerate() {
                    if c.index != i {
                        unlocked(source, start + 1 + c.index, &mut checked)?;
                    }
                }
            }
            let key = (parent.clone(), children.clone());
            let update = match variants.entry(key) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let fork =
                        slot.copy || refs.get(parent.as_str()).copied().unwrap_or_default() > 1;
                    e.insert(variant(
                        source,
                        &mut out.show,
                        parent,
                        &children,
                        selected.len(),
                        fork,
                        &mut budget,
                    )?)
                }
            };
            update.apply(&mut entry);
        }
        updated.push(entry);
        let mut record = |original: usize, copy: bool| {
            if !copy {
                out.remap[original] = Some(out.selection.len());
            }
            out.selection.push(if edit == Edit::Duplicate {
                copy
            } else {
                marks[original]
            });
        };
        record(start, slot.copy);
        for child in children {
            record(start + 1 + child.index, child.copy);
        }
    }
    *out.show.order() = updated;
    Ok(())
}

pub(super) fn apply(source: &Show, marks: &[bool], edit: Edit) -> Result<Change> {
    ensure!(
        source.data["locked"] != true && source.data["layouts"][source.layout()]["locked"] != true,
        "This show or layout is locked"
    );
    ensure!(
        marks.len() == source.cues.len(),
        "The slide selection has expired"
    );
    let mut parent = false;
    for (c, marked) in source.cues.iter().zip(marks) {
        if c.child {
            ensure!(!parent || *marked, "Select the complete group");
        } else {
            parent = *marked;
        }
    }
    let n = marks.iter().filter(|&&b| b).count();
    ensure!(n > 0, "Select slides first");
    ensure!(
        edit != Edit::Duplicate || marks.len() + n <= 20000,
        "Too many slide references"
    );
    let mut out = Change {
        show: source.clone(),
        remap: vec![None; marks.len()],
        selection: vec![],
    };
    if let Edit::Disabled(disabled) = edit {
        toggle(&mut out.show, source, marks, disabled)?;
        out.remap = (0..marks.len()).map(Some).collect();
        out.selection = marks.to_vec();
    } else {
        restructure(source, marks, edit, &mut out)?;
    }
    ensure!(out.show.data != source.data, "No changes to apply");
    out.show.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
    out.show.compile()?;
    ensure!(
        out.show.cues.len() == out.selection.len(),
        "Unexpected layout size"
    );
    Ok(out)
}
