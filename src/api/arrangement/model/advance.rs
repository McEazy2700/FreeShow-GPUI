//! FreeShow's setNextSlideTimer edits the flattened layout. Never recompile
//! or take a slide to change timing: that can probe media paths, and a
//! repeated group can have different actions on each occurrence.
use super::{Show, V, child_id, slide_unlocked, unlocked};
use anyhow::{Context as _, Result, ensure};
use serde_json::json;
use std::{collections::HashSet, sync::Arc};

#[derive(Default)]
struct Current {
    any_timer: bool,
    different: bool,
    last_loop: Option<usize>,
    multiple: bool,
}

// The caller has checked structural validity. Check locks and the complete
// compiled-to-raw correspondence before mutating even a private copy.
fn inspect(old: &Show, order: &[V], seconds: u64) -> Result<Current> {
    let mut state = Current::default();
    let mut checked = HashSet::new();
    let mut flat = 0usize;
    for (index, row) in order.iter().enumerate() {
        let root = row["id"].as_str().context("Missing parent ID")?;
        let links = old.data["slides"][root]["children"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        for n in 0..=links.len() {
            let child = n != 0;
            let (id, options) = if child {
                let link = &links[n - 1];
                let id = child_id(link)?;
                if link[1].is_object() {
                    unlocked(&link[1])?;
                }
                (id, &row["children"][id])
            } else {
                (root, row)
            };
            unlocked(options)?;
            if checked.insert(id) {
                slide_unlocked(&old.data["slides"][id])?;
            }
            let cue = old.cues.get(flat).context("Missing compiled occurrence")?;
            let disabled = options["disabled"] == true || row["disabled"] == true;
            ensure!(
                cue.index == index
                    && cue.id == id
                    && cue.child == child
                    && cue.disabled == disabled,
                "Layout has changed. Reopen the show."
            );
            let delay = if options["nextTimer"].is_null() {
                0
            } else {
                options["nextTimer"]
                    .as_u64()
                    .context("Unsupported slide timer")?
            };
            ensure!(
                cue.delay == delay && (options["end"].is_null() || options["end"].is_boolean()),
                "Unsupported slide timing or loop marker"
            );
            state.any_timer |= delay != 0;
            state.different |= delay != seconds;
            if !disabled && options["end"] == true {
                state.multiple |= state.last_loop.replace(flat).is_some();
            }
            flat += 1;
        }
    }
    ensure!(flat == old.cues.len(), "Occurrence count changed");
    Ok(state)
}

pub(super) fn apply(old: &Show, order: &[V], seconds: u64) -> Result<Option<Show>> {
    unlocked(&old.data["settings"])?;
    ensure!(seconds <= 86400, "Invalid slide delay");
    let state = inspect(old, order, seconds)?;
    let last = old.cues.len().checked_sub(1).context("Empty layout")?;
    let enabled = seconds != 0;
    // Preserve unrelated manual loop points on untimed shows, including
    // a repeated clear after removing the timer from a multi-loop layout.
    if !enabled && !state.any_timer {
        return Ok(None);
    }
    // As in FreeShow, a single enabled return-to-start marker moves to
    // the final physical occurrence. Multiple explicit loops are retained.
    let remove = state.last_loop.filter(|&i| !state.multiple && i != last);
    if !state.different
        && remove.is_none()
        && (old.options(&old.cues[last])["end"] == true) == enabled
    {
        return Ok(None);
    }
    let mut next = old.clone();
    let rows = next.data["layouts"][old.layout()]["slides"]
        .as_array_mut()
        .context("Missing layout")?;
    for (n, cue) in next.cues.iter_mut().enumerate() {
        let needs_loop = n == last && enabled;
        let clear_loop = Some(n) == remove || (n == last && !enabled);
        if cue.delay == seconds && !needs_loop && !clear_loop {
            continue;
        }
        let entry = &mut rows[cue.index];
        let options = if cue.child {
            &mut entry["children"][&cue.id]
        } else {
            entry
        };
        if enabled {
            options["nextTimer"] = json!(seconds);
        } else if let Some(fields) = options.as_object_mut() {
            fields.remove("nextTimer");
        }
        if needs_loop {
            options["end"] = json!(true);
        } else if clear_loop && let Some(fields) = options.as_object_mut() {
            fields.remove("end");
        }
        if cue.delay != seconds {
            Arc::make_mut(cue).delay = seconds;
        }
    }
    next.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
    Ok(Some(next))
}
