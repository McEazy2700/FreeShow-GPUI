//! Project rows have their own identity and flags. Headings and unsupported
//! entries occupy gaps between rows, even though the interchange model stores
//! them in the following row's "before" array.
use super::*;
use anyhow::Context as _;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Change {
    Move(usize),
    Step(bool),
    Remove,
    Duplicate,
}

pub(super) struct Edit {
    pub project: Project,
    pub selected: usize,
    pub marks: BTreeSet<usize>,
}

fn object(v: &V) -> Result<()> {
    ensure!(v.is_null() || v.is_object(), "Malformed project metadata");
    Ok(())
}
fn unlocked(v: &V) -> Result<()> {
    object(v)?;
    ensure!(
        v.get("locked").is_none_or(|x| x == false),
        "Project or item is locked"
    );
    Ok(())
}
fn data(p: &Project) -> &V {
    p.interchange_data.as_deref().unwrap_or(&V::Null)
}
pub(crate) fn writable(p: &Project) -> Result<()> {
    let d = data(p);
    object(d)?;
    object(&d["manifest"])?;
    object(&d["entries"])?;
    unlocked(&d["manifest"]["project"])
}
pub(super) fn editable(p: &Project, i: usize) -> Result<()> {
    writable(p)?;
    let show = p.shows.get(i).context("Select a project item")?;
    let slot = &data(p)["entries"][&show.key];
    object(slot)?;
    unlocked(&slot["entry"])?;
    unlocked(&show.data)
}
pub(crate) fn locked(p: &Project, s: &crate::Show) -> bool {
    let slot = &data(p)["entries"][&s.key];
    writable(p).is_err()
        || object(slot).is_err()
        || unlocked(&slot["entry"]).is_err()
        || unlocked(&s.data).is_err()
}

fn checked_gap(gap: &V) -> Result<()> {
    ensure!(
        gap.is_null()
            || gap
                .as_array()
                .is_some_and(|rows| rows.iter().all(V::is_object)),
        "Malformed service boundary"
    );
    Ok(())
}
fn gap(p: &Project, i: usize) -> &[V] {
    p.prefix(&p.shows[i].key)
}
fn check_crossing(p: &Project, i: usize) -> Result<()> {
    for item in gap(p, i) {
        unlocked(item)?;
        if item["type"] == "section" {
            ensure!(
                data(p)["manifest"]["project"]
                    .get("sectionsLocked")
                    .is_none_or(|v| v == false),
                "Sections are locked"
            );
        }
    }
    Ok(())
}

fn reorder(p: &Project, marked: &[bool], change: Change) -> Result<Vec<usize>> {
    let n = p.shows.len();
    let mut order: Vec<_> = (0..n).collect();
    match change {
        Change::Move(to) => {
            ensure!(to < n, "Drop target no longer exists");
            if !marked[to] {
                let selected: Vec<_> = (0..n).filter(|i| marked[*i]).collect();
                order.retain(|i| !marked[*i]);
                let after = usize::from(selected[0] < to);
                let pos = order.iter().position(|i| *i == to).unwrap() + after;
                order.splice(pos..pos, selected);
            }
        }
        Change::Step(earlier) => {
            if earlier {
                for i in 1..n {
                    if marked[order[i]] && !marked[order[i - 1]] {
                        order.swap(i, i - 1);
                    }
                }
            } else {
                for i in (1..n).rev() {
                    if !marked[order[i]] && marked[order[i - 1]] {
                        order.swap(i, i - 1);
                    }
                }
            }
        }
        Change::Remove => {
            order.retain(|i| !marked[*i]);
            ensure!(!order.is_empty(), "Keep at least one show");
        }
        Change::Duplicate => unreachable!(),
    }
    Ok(order)
}

fn duplicate(p: &Project, i: usize, current: usize) -> Result<Edit> {
    ensure!(p.shows.len() < 20_000, "Project is full");
    let mut project = p.clone();
    let mut copy = p.shows[i].as_ref().clone();
    let source = copy.key.clone();
    copy.key = id();
    // Repeat the existing project reference. Export will detach a document
    // if its content later diverges. Never copy headings or played state.
    let mut slot = data(p)["entries"][&source].clone();
    if slot.is_null() {
        slot = json!({});
    }
    slot.as_object_mut().unwrap().remove("before");
    if slot["entry"].is_null() {
        slot["entry"] = json!({"type":"show","id":source,"layout":copy.layout()});
    }
    slot["entry"].as_object_mut().unwrap().remove("played");
    let store = Arc::make_mut(
        project
            .interchange_data
            .get_or_insert_with(|| Arc::new(json!({}))),
    );
    store["entries"][&copy.key] = slot;
    project.shows.insert(i + 1, Arc::new(copy));
    Ok(Edit {
        project,
        selected: current + usize::from(i < current),
        marks: BTreeSet::new(),
    })
}

pub(super) fn prepare(
    p: &Project,
    current: usize,
    picked: &[usize],
    change: Change,
) -> Result<Option<Edit>> {
    let n = p.shows.len();
    ensure!(current < n && !picked.is_empty(), "Select a project item");
    writable(p)?;
    let mut marked = vec![false; n];
    for &i in picked {
        editable(p, i)?;
        ensure!(!marked[i], "Duplicate selection");
        marked[i] = true;
    }
    let mut keys = HashSet::new();
    for show in &p.shows {
        ensure!(
            !show.key.is_empty() && keys.insert(&show.key),
            "Ambiguous show reference"
        );
        let slot = &data(p)["entries"][&show.key];
        object(slot)?;
        checked_gap(&slot["before"])?;
    }
    if matches!(change, Change::Duplicate) {
        ensure!(picked.len() == 1, "Duplicate one project item at a time");
        return duplicate(p, picked[0], current).map(Some);
    }
    let order = reorder(p, &marked, change)?;
    if order.iter().copied().eq(0..n) {
        return Ok(None);
    }
    let mut project = p.clone();
    let mut selected = None;
    let mut marks = BTreeSet::new();
    for (to, &from) in order.iter().enumerate() {
        if from == current {
            selected = Some(to);
        }
        if marked[from] {
            marks.insert(to);
        }
    }
    let selected =
        selected.unwrap_or_else(|| order.partition_point(|&i| i < current).min(order.len() - 1));
    if matches!(change, Change::Remove) {
        // Merge a run of removed rows' gaps once, in order. If the last row
        // goes away its trailing metadata still belongs before "after".
        checked_gap(&data(p)["after"])?;
        let mut start = None;
        let mut kept = false;
        for i in 0..n {
            if gap(p, i).iter().any(|v| v["type"] == "section") {
                start = Some(i);
                kept = false;
            }
            kept |= !marked[i];
            if let Some(start) = start
                && !kept
                && (i + 1 == n || gap(p, i + 1).iter().any(|v| v["type"] == "section"))
            {
                check_crossing(p, start)?;
            }
        }
        if let Some(data) = &mut project.interchange_data {
            let store = Arc::make_mut(data);
            let mut pending = Vec::new();
            for (i, show) in p.shows.iter().enumerate() {
                if marked[i] {
                    if let Some(mut slot) = store["entries"]
                        .as_object_mut()
                        .and_then(|map| map.remove(&show.key))
                        && let Some(items) = slot["before"].as_array_mut()
                    {
                        pending.append(items);
                    }
                } else if !pending.is_empty() {
                    let target = &mut store["entries"][&show.key]["before"];
                    if let Some(items) = target.as_array_mut() {
                        pending.append(items);
                    }
                    *target = V::Array(std::mem::take(&mut pending));
                }
            }
            if !pending.is_empty() {
                if let Some(items) = store["after"].as_array_mut() {
                    pending.append(items);
                }
                store["after"] = V::Array(pending);
            }
        }
    } else {
        // Every cut with an item crossing it has an original index >= the cut
        // already encountered in our forward scan. Check each gap only once.
        let mut max = 0;
        for (i, &from) in order.iter().enumerate() {
            if i > 0 && max >= i {
                check_crossing(p, i)?;
            }
            max = max.max(from);
            // A selected block can leap over an otherwise stationary locked row.
            if from != i || max > i {
                editable(p, i)?;
            }
        }
        if let Some(store) = &mut project.interchange_data
            && order
                .iter()
                .enumerate()
                .any(|(i, j)| i != *j && !gap(p, i).is_empty())
        {
            let store = Arc::make_mut(store);
            for (i, &from) in order.iter().enumerate() {
                if from == i {
                    continue;
                }
                let target = &p.shows[from].key;
                if !gap(p, i).is_empty() {
                    store["entries"][target]["before"] = V::Array(gap(p, i).to_vec());
                } else if let Some(slot) = store["entries"]
                    .as_object_mut()
                    .and_then(|m| m.get_mut(target))
                    .and_then(V::as_object_mut)
                {
                    slot.remove("before");
                }
            }
        }
    }
    project.shows = order.into_iter().map(|i| p.shows[i].clone()).collect();
    Ok(Some(Edit {
        project,
        selected,
        marks,
    }))
}
