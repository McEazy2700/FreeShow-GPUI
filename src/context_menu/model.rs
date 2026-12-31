//! Operator-only targeting. No action in either menu presents a cue.
use super::*;
use std::{collections::HashSet, ops::Range};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Action {
    Open,
    Rename,
    Apply,
    Favorite,
    Private,
    Played,
    Earlier,
    Later,
    Remove,
    Confirm,
    Cancel,
    Edit,
    Notes,
    Copy,
    Select,
    All,
    Clear,
    Duplicate,
    Unique,
    Enable,
    Disable,
}
#[derive(Clone, Copy)]
pub(super) struct Item {
    pub action: Action,
    pub icon: &'static str,
    pub text: &'static str,
    pub enabled: bool,
}

#[derive(Default)]
pub(super) struct Choices(pub Vec<Item>);
impl Choices {
    fn add(&mut self, action: Action, icon: &'static str, text: &'static str, enabled: bool) {
        self.0.push(Item {
            action,
            icon,
            text,
            enabled,
        });
    }
    pub fn find(&self, action: Action) -> bool {
        self.0
            .iter()
            .any(|item| item.action == action && item.enabled)
    }
    pub fn step(&self, cursor: Option<usize>, reverse: bool) -> Option<usize> {
        let n = self.0.len();
        let mut next = cursor.unwrap_or(if reverse { 0 } else { n.saturating_sub(1) });
        for _ in 0..n {
            next = if reverse {
                (next + n - 1) % n
            } else {
                (next + 1) % n
            };
            if self.0[next].enabled {
                return Some(next);
            }
        }
        None
    }
    pub fn confirm(slide: bool) -> Self {
        let mut out = Self::default();
        out.add(Action::Cancel, "close", "Cancel", true);
        out.add(
            Action::Confirm,
            "delete",
            if slide {
                "Remove from layout"
            } else {
                "Remove from project"
            },
            true,
        );
        out
    }
    pub fn rename() -> Self {
        let mut out = Self::default();
        out.add(Action::Apply, "save", "Save", true);
        out.add(Action::Cancel, "close", "Cancel", true);
        out
    }
}

fn metadata(project: &Project) -> &V {
    project.interchange_data.as_deref().unwrap_or(&V::Null)
}
fn entry<'a>(project: &'a Project, show: &Show) -> &'a V {
    &metadata(project)["entries"][&show.key]["entry"]
}
pub(super) fn locked(p: &Project, s: &Show) -> bool {
    metadata(p)["manifest"]["project"]["locked"] == true
        || entry(p, s)["locked"] == true
        || s.data["locked"] == true
}
pub(crate) fn played(p: &Project, s: &Show) -> bool {
    entry(p, s)["played"] == true
}
pub(super) fn project_choices(p: &Project, i: usize) -> Choices {
    use Action::*;
    let mut out = Choices::default();
    let s = &p.shows[i];
    let unlocked = !locked(p, s);
    out.add(Open, "show", "Open show", true);
    if matches!(string(&entry(p, s)["type"]), "" | "show") {
        out.add(Rename, "edit", "Rename", unlocked);
        out.add(
            Favorite,
            "shows",
            if organization::favorite(s) {
                "Remove from favorites"
            } else {
                "Add to favorites"
            },
            unlocked,
        );
        out.add(
            Private,
            "folder",
            if s.data["private"] == true {
                "Show in Active library"
            } else {
                "Mark private in library"
            },
            unlocked,
        );
    }
    out.add(
        Played,
        "clock",
        if played(p, s) {
            "Mark unplayed"
        } else {
            "Mark played"
        },
        unlocked,
    );
    out.add(
        Earlier,
        "up",
        "Move earlier",
        unlocked && i > 0 && !locked(p, &p.shows[i - 1]),
    );
    out.add(
        Later,
        "down",
        "Move later",
        unlocked && p.shows.get(i + 1).is_some_and(|t| !locked(p, t)),
    );
    out.add(
        Remove,
        "delete",
        "Remove from project…",
        unlocked && p.shows.len() > 1,
    );
    out
}

pub(super) fn update_metadata(
    p: &mut Project,
    i: usize,
    action: Action,
    title: &str,
) -> Result<()> {
    let s = p.shows.get(i).context("Missing show")?;
    ensure!(
        project_choices(p, i).find(action),
        "This show cannot be changed"
    );
    if action == Action::Played {
        let next = !played(p, s);
        let store = Arc::make_mut(
            p.interchange_data
                .get_or_insert_with(|| Arc::new(json!({}))),
        );
        ensure!(
            store.is_object() && (store["entries"].is_null() || store["entries"].is_object()),
            "Invalid project metadata"
        );
        let slot = &mut store["entries"][&s.key];
        ensure!(
            slot.is_null() || slot.is_object(),
            "Invalid project reference"
        );
        let e = &mut slot["entry"];
        if e.is_null() {
            *e = json!({"id":s.key,"type":"show","name":s.name(),"layout":s.layout()});
        }
        ensure!(e.is_object(), "Invalid project entry");
        e["played"] = json!(next);
        return Ok(());
    }
    let s = Arc::make_mut(&mut p.shows[i]);
    match action {
        Action::Rename => {
            let name = title.trim();
            ensure!(
                !name.is_empty()
                    && name.chars().count() <= 180
                    && !name.chars().any(char::is_control),
                "Use a name of 1–180 characters without line breaks"
            );
            s.data["name"] = json!(name);
        }
        Action::Private => s.data["private"] = json!(s.data["private"] != true),
        Action::Favorite => s.data["gpuiFavorite"] = json!(!organization::favorite(s)),
        _ => anyhow::bail!("Unknown show command"),
    }
    s.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
    Ok(())
}

pub(super) fn group(s: &Show, i: usize) -> Range<usize> {
    let g = s.cues[i].index;
    s.cues.partition_point(|c| c.index < g)..s.cues.partition_point(|c| c.index <= g)
}

pub(super) fn slide_choices(
    p: &Project,
    show: usize,
    n: usize,
    marks: &multiselect::Marks,
) -> Choices {
    use Action::*;
    let s = &p.shows[show];
    let layout = &s.data["layouts"][s.layout()];
    let range = group(s, n);
    let parent = &s.cues[range.start];
    let selected = marks.contains(n);
    let target = if s.cues[n].child {
        n..n + 1
    } else {
        range.clone()
    };
    let marked = |i| {
        if selected {
            marks.contains(i)
        } else {
            target.contains(&i)
        }
    };
    let mut checked = HashSet::new();
    let mut unlocked = !locked(p, s) && layout["locked"] != true;
    let mut enabled = false;
    let mut disabled = false;
    let mut can_enable = true;
    let mut remaining = false;
    let mut first = 0;
    for (i, c) in s.cues.iter().enumerate() {
        if !c.child {
            first = i;
            remaining |= !marked(i);
        }
        if !marked(i) {
            continue;
        }
        enabled |= !c.disabled;
        disabled |= c.disabled;
        can_enable &= !c.child || !s.cues[first].disabled || marked(first);
        for cue in [c, &s.cues[first]] {
            let data = &s.data["slides"][&cue.id];
            if s.options(cue)["locked"] == true
                || data["locked"] == true
                || (checked.insert(&cue.id)
                    && data["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|v| v["locked"] == true))
            {
                unlocked = false;
            }
        }
    }
    let mut out = Choices::default();
    if !selected {
        out.add(Edit, "edit", "Edit slide", unlocked);
        out.add(Notes, "notes", "Speaker notes", true);
        out.add(Copy, "duplicate", "Copy slide", true);
        out.add(
            Select,
            "grid",
            if s.cues[n].child || range.len() == 1 {
                "Select slide"
            } else {
                "Select group"
            },
            true,
        );
    } else {
        out.add(Clear, "close", "Clear selection", true);
    }
    out.add(All, "layout", "Select all slides", true);
    if disabled {
        out.add(
            Enable,
            "unlocked",
            "Enable in layout",
            unlocked && can_enable,
        );
    }
    if enabled {
        out.add(Disable, "locked", "Disable in layout", unlocked);
    }
    out.add(
        Earlier,
        "up",
        "Move earlier",
        unlocked
            && (selected
                || if s.cues[n].child {
                    n > range.start + 1
                } else {
                    range.start > 0
                }),
    );
    out.add(
        Later,
        "down",
        "Move later",
        unlocked
            && (selected
                || if s.cues[n].child {
                    n + 1 < range.end
                } else {
                    range.end < s.cues.len()
                }),
    );
    out.add(Duplicate, "duplicate", "Duplicate", unlocked);
    if !selected
        && s.data["layouts"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .flat_map(|l| l["slides"].as_array().into_iter().flatten())
            .filter(|v| v["id"] == parent.id)
            .nth(1)
            .is_some()
    {
        out.add(Unique, "groups", "Make group unique", unlocked);
    }
    out.add(
        Remove,
        "delete",
        "Remove from layout…",
        unlocked && remaining,
    );
    out
}
