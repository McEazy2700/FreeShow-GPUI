//! Produce a complete candidate from immutable inputs. The operator reviews
//! its ticket a second time before changing selection, history or autosave.
use super::{
    Arc, Checked, EXPIRED, Edit, Index, Instant, Project, Request, Selection, V, backup::Backup,
    json, project_id, remote, sections,
};
use std::path::Path;

pub(super) struct Plan {
    pub target: Option<Selection>,
    pub archive: Option<Backup>,
    pub summary: V,
}

fn clipped(s: &str) -> &str {
    &s[..s.floor_char_boundary(s.len().min(256))]
}

// Selecting a different service only reads this one. The exact service,
// including protection flags, is backed up before a switch and remains
// available to Undo. Malformed lock metadata is never treated as consent.
fn protected(p: &Project) -> Checked<bool> {
    let data = p.interchange_data.as_deref().unwrap_or(&V::Null);
    let project = &data["manifest"]["project"];
    if [data, &data["manifest"], project, &data["entries"]]
        .iter()
        .any(|v| !v.is_object() && !v.is_null())
    {
        return Err("Invalid project metadata");
    }
    let mut locked = false;
    for key in ["locked", "readOnly", "gpuiProtected"] {
        if let Some(flag) = project.get(key) {
            locked |= flag.as_bool().ok_or("Invalid project protection flag")?;
        }
    }
    Ok(locked)
}

fn append(p: &Project, show: &str, layout: Option<&str>) -> Checked<Project> {
    let at = p
        .shows
        .iter()
        .position(|s| s.key == show)
        .ok_or("Choose a show ID from the active project")?;
    let original = &p.shows[at];
    if sections::locked(p, original) || original.data.get("private").is_some_and(|v| v != false) {
        return Err("This show cannot be copied");
    }
    if let Some(data) = p.interchange_data.as_deref()
        && data["entries"][show]["entry"]
            .get("type")
            .is_some_and(|v| v != "" && v != "show")
    {
        return Err("Select an existing show, not a standalone asset");
    }
    let mut next = crate::catalog::insert_project_shows(p, p, &[at], None)
        .map_err(|_| "Cannot copy show. Check linked resources and project limits")?;
    if let Some(layout) = layout {
        let s = Arc::make_mut(next.shows.last_mut().unwrap());
        let target = &s.data["layouts"][layout];
        if !target.is_object() || target.get("locked").is_some_and(|v| v != false) {
            return Err("Layout unavailable or locked");
        }
        s.data["settings"]["activeLayout"] = json!(layout);
        s.compile().map_err(|_| "Layout cannot be compiled")?;
    }
    Ok(next)
}

pub(super) fn plan(
    root: &Path,
    current: &Selection,
    req: &Request,
    deadline: Instant,
) -> Checked<Plan> {
    if Instant::now() >= deadline {
        return Err(EXPIRED);
    }
    let p = &current.project;
    let mut summary = json!({});
    let mut selected = current.show;
    let mut cue = current.cue;
    let mut changed = true;
    if !req.query() {
        if protected(p)? && !req.switching() {
            return Err("Project is protected");
        }
        if p.shows.len() > 20_000
            || p.shows
                .get(selected)
                .and_then(|s| s.cues.get(cue))
                .is_none()
        {
            return Err("Invalid current project");
        }
    }
    let project = match &req.edit {
        Edit::List { offset, limit } => {
            let index = Index::read(&root.join("shelf"), req.expected_shelf)?;
            let mut summary = index.list(*offset, *limit)?;
            summary["activeId"] = json!(clipped(project_id(p)));
            return Ok(Plan {
                target: None,
                summary,
                archive: None,
            });
        }
        Edit::Open(target) => {
            let path = root.join("shelf");
            let index = Index::read(&path, req.expected_shelf)?;
            let next = index.open(&path, target)?;
            summary["readOnly"] = json!(protected(&next)?);
            summary["shelfRevision"] = json!(index.revision());
            next
        }
        Edit::Create { name, id } => {
            remote::new_service(name, id.as_deref()).map_err(|_| "Invalid project name")?
        }
        Edit::Rename(name) => {
            changed = &p.name != name;
            let mut next = p.clone();
            next.name = name.clone();
            next
        }
        Edit::Add { show, layout } => {
            let next = append(p, show, layout.as_deref())?;
            let row = next.shows.last().unwrap();
            summary["sourceShowId"] = json!(show);
            summary["index"] = json!(next.shows.len());
            summary["layout"] = json!(clipped(row.layout()));
            if !req.preview {
                summary["showId"] = json!(row.key);
            }
            next
        }
        Edit::Remove { index, show } => {
            let row = p.shows.get(*index).ok_or("Missing project item")?;
            if show.as_ref().is_some_and(|key| *key != row.key) {
                return Err("The item at this position changed");
            }
            if p.shows.len() == 1 {
                return Err("Keep at least one project item");
            }
            let (next, selection) = sections::without_project_item(p, selected, *index)
                .map_err(|_| "Project item or section locked, ambiguous or damaged")?;
            selected = selection;
            if *index == current.show {
                cue = 0;
            }
            summary["index"] = json!(index + 1);
            summary["showId"] = json!(clipped(&row.key));
            next
        }
    };
    if req.switching() {
        selected = 0;
        cue = 0;
    }
    if Instant::now() >= deadline {
        return Err(EXPIRED);
    }
    let archive = if req.switching() && !req.preview {
        Some(Backup::stage(root, p, deadline)?)
    } else {
        None
    };
    if !(req.preview && matches!(req.edit, Edit::Create { id: None, .. })) {
        summary["projectId"] = json!(clipped(project_id(&project)));
    }
    summary["name"] = json!(clipped(&project.name));
    summary["count"] = json!(project.shows.len());
    summary["changed"] = json!(changed);
    let target = (changed && !req.preview).then_some(Selection {
        project,
        show: selected,
        cue,
    });
    Ok(Plan {
        target,
        archive,
        summary,
    })
}
