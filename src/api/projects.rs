//! Local project management deliberately bypasses the controller command
//! decoder. File access is available only on an authenticated API request,
//! never to a saved show, macro, timeline event, MIDI or OSC command.
use super::{
    command::{project_id, text},
    wire::Call,
};
use crate::{
    Desk, Project, Selection, V, home, json,
    organization::remote::{self, Checked, Index, Target},
    sections, value,
};
use gpui::{Context, Window};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

mod backup;
mod prepare;
#[cfg(test)]
mod tests;

const MALFORMED: &str = "Invalid project request";
const CHANGED: &str = "Project or selection changed. Refresh and retry";
const EXPIRED: &str = "Project request expired";
const BUSY: &str = "Finish the active edit or project operation first";

pub(super) fn handles(v: &V) -> bool {
    v["isVariable"] != true
        && (matches!(
            v["action"].as_str(),
            Some(
                "create_project"
                    | "rename_project"
                    | "add_to_project"
                    | "remove_project_item"
                    | "id_select_project"
                    | "index_select_project"
                    | "name_select_project"
            )
        ) || v["action"] == "get_projects" && v.get("scope").is_some())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Edit {
    List {
        offset: usize,
        limit: usize,
    },
    Open(Target),
    Create {
        name: String,
        id: Option<String>,
    },
    Rename(String),
    Add {
        show: String,
        layout: Option<String>,
    },
    Remove {
        index: usize,
        show: Option<String>,
    },
}
#[derive(Debug, Clone)]
struct Request {
    action: String,
    edit: Edit,
    preview: bool,
    expected_shelf: Option<u64>,
}
impl Request {
    fn switching(&self) -> bool {
        matches!(self.edit, Edit::Open(_) | Edit::Create { .. })
    }
    fn query(&self) -> bool {
        matches!(self.edit, Edit::List { .. })
    }
}

fn parse(data: &V, p: &Project, revision: u64) -> Checked<Request> {
    let arg = |key: &str| text(data, key).map(str::to_owned).map_err(|_| MALFORMED);
    let opt = |key: &str| data.get(key).map(|_| arg(key)).transpose();
    let integer = |key: &str| {
        data.get(key)
            .map(|v| v.as_u64().ok_or(MALFORMED))
            .transpose()
    };
    let action = arg("action")?;
    let listed = action == "get_projects";
    let allowed = |keys: &[&str]| -> Checked<()> {
        if !data.as_object().is_some_and(|o| {
            o.keys().all(|key| {
                key == "action"
                    || (!listed && matches!(key.as_str(), "preview" | "expectedRevision"))
                    || keys.contains(&key.as_str())
            })
        }) {
            return Err(MALFORMED);
        }
        Ok(())
    };
    let named = || {
        let s = arg("name")?;
        if s.trim() != s || s.len() > 180 {
            return Err("Use a name of 1 to 180 bytes without outer spaces");
        }
        Ok(s)
    };
    let selected = |key: &str| -> Checked<()> {
        let name = arg(key)?;
        if name != "active" && name != project_id(p) {
            return Err("Select this project before editing it");
        }
        Ok(())
    };
    let position = || {
        integer("index")?
            .filter(|n| (1..=20_000).contains(n))
            .map(|n| n as usize - 1)
            .ok_or("Use a one-based project index")
    };
    let preview = data
        .get("preview")
        .map(|v| v.as_bool().ok_or(MALFORMED))
        .transpose()?
        .unwrap_or(false);
    if integer("expectedRevision")?.is_some_and(|v| v != revision) {
        return Err(CHANGED);
    }
    let expected_shelf = integer("expectedShelfRevision")?;
    let edit = match action.as_str() {
        "get_projects" => {
            allowed(&["scope", "offset", "limit", "expectedShelfRevision"])?;
            if data["scope"] != "shelf" {
                return Err(MALFORMED);
            }
            let offset = integer("offset")?.unwrap_or(0);
            let limit = integer("limit")?.unwrap_or(128);
            if offset > 20_000 || !(1..=256).contains(&limit) {
                return Err("Invalid shelf page");
            }
            Edit::List {
                offset: offset as usize,
                limit: limit as usize,
            }
        }
        "id_select_project" => {
            allowed(&["id", "expectedShelfRevision"])?;
            Edit::Open(Target::Id(arg("id")?))
        }
        "name_select_project" => {
            allowed(&["value", "expectedShelfRevision"])?;
            Edit::Open(Target::Name(arg("value")?))
        }
        "index_select_project" => {
            allowed(&["index", "expectedShelfRevision"])?;
            Edit::Open(Target::Index(position()?))
        }
        "create_project" => {
            allowed(&["name", "id"])?;
            let id = opt("id")?;
            if let Some(key) = &id
                && (key == "active"
                    || key == project_id(p)
                    || key.len() > 128
                    || !key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    || key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                return Err("Choose a distinct project ID or omit id");
            }
            Edit::Create { name: named()?, id }
        }
        "rename_project" => {
            allowed(&["id", "name"])?;
            selected("id")?;
            Edit::Rename(named()?)
        }
        "add_to_project" => {
            allowed(&["projectId", "id", "data"])?;
            selected("projectId")?;
            let layout = if let Some(d) = data.get("data") {
                if !d
                    .as_object()
                    .is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "layout" | "type")))
                    || d.get("type").is_some_and(|v| v != "show")
                {
                    return Err("Only existing shows and a layout are supported");
                }
                d.get("layout")
                    .map(|_| text(d, "layout").map(str::to_owned).map_err(|_| MALFORMED))
                    .transpose()?
            } else {
                None
            };
            Edit::Add {
                show: arg("id")?,
                layout,
            }
        }
        "remove_project_item" => {
            allowed(&["id", "index", "expectedShowId"])?;
            selected("id")?;
            Edit::Remove {
                index: position()?,
                show: opt("expectedShowId")?,
            }
        }
        _ => return Err(MALFORMED),
    };
    Ok(Request {
        action,
        edit,
        preview,
        expected_shelf,
    })
}

#[derive(Default)]
pub(super) struct Queue {
    busy: bool,
    switched: Option<Instant>,
    #[cfg(test)]
    probe: Option<Box<tests::Probe>>,
}

#[derive(Clone, Copy)]
struct Ticket {
    deadline: Instant,
    generation: u64,
    revision: u64,
    target: crate::library::ImportTarget,
    selected: (usize, usize),
    page: &'static str,
}

fn failure(error: &'static str) -> V {
    json!({"status":if error==BUSY || error=="Output locked" {423}else{400},"error":error})
}

impl Desk {
    fn project_edit_guard(&self, req: &Request, cx: &Context<Self>) -> Checked<()> {
        if req.query() {
            return Ok(());
        }
        if self.locked {
            return Err("Output locked");
        }
        if !matches!(self.page, "Show" | "API")
            || self.popup.is_some()
            || !self.menu.is_empty()
            || self.marks.active()
            || self.order.has_marks()
            || self.overlay_editor.is_some()
            || !self.organization.project_api_ready()
            || self.editor.changed(self.show(), cx)
            || self.project_switch_guard(cx).is_err()
            || value(&self.order.name, cx)
                != self.project().section(self.selection.show).unwrap_or("")
        {
            return Err(BUSY);
        }
        if self.screen.advance.is_some() || self.advance_on_end || !self.timeline.project_api_idle()
        {
            return Err("Stop automatic advance and timeline playback before editing the project");
        }
        if req.switching() {
            if self.screen.current.is_some()
                || self.screen.scenes.active()
                || self.screen.position.is_some()
                || self.screen.motion.is_some()
                || !self.screen.overlay_layers.empty()
                || !self.screen.overlay.is_empty()
            {
                return Err("Clear the live slide, media and overlays before switching projects");
            }
            if !req.preview
                && self
                    .api
                    .projects
                    .switched
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
            {
                return Err("Wait two seconds between project switches");
            }
        }
        if let Edit::Remove { index, .. } = req.edit
            && let Some((key, _)) = &self.screen.position
            && self
                .project()
                .shows
                .get(index)
                .is_some_and(|s| s.key == *key)
        {
            return Err("Clear the live row before removing it");
        }
        if self.writer.error().is_some() {
            return Err("Resolve the local autosave error first");
        }
        Ok(())
    }
    fn project_ticket(&self, deadline: Instant) -> Ticket {
        Ticket {
            deadline,
            generation: self.api_generation(),
            revision: self.writer.revision(),
            target: self.import_target,
            selected: (self.selection.show, self.selection.cue),
            page: self.page,
        }
    }
    fn review_project_ticket(&self, req: &Request, t: &Ticket, cx: &Context<Self>) -> Checked<()> {
        if Instant::now() >= t.deadline
            || t.generation != self.api_generation()
            || !self.api.server.as_ref().is_some_and(|s| s.listening())
        {
            return Err(EXPIRED);
        }
        if self.writer.revision() != t.revision
            || t.target != self.import_target
            || (!req.query()
                && (t.selected != (self.selection.show, self.selection.cue) || self.page != t.page))
        {
            return Err(CHANGED);
        }
        self.project_edit_guard(req, cx)
    }

    pub(super) fn queue_project_request(
        &mut self,
        call: Call,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ticket = self.project_ticket(call.deadline);
        let request = parse(&call.data, self.project(), ticket.revision).and_then(|req| {
            if self.api.projects.busy {
                return Err("Project API busy. Retry after the previous response");
            }
            self.review_project_ticket(&req, &ticket, cx)?;
            Ok(req)
        });
        let reply = call.reply;
        let req = match request {
            Ok(req) => req,
            Err(msg) => {
                let _ = reply.try_send(Some(failure(msg)));
                return;
            }
        };
        self.api.projects.busy = true;
        let source = self.selection.clone();
        let root = home();
        let work = cx.background_executor().spawn(async move {
            let plan = prepare::plan(&root, &source, &req, ticket.deadline);
            (req, plan)
        });
        cx.spawn_in(w, async move |this, cx| {
            let (req, plan) = work.await;
            let _ = this.update_in(cx, |desk, w, cx| {
                desk.api.projects.busy = false;
                let result = desk.review_project_ticket(&req, &ticket, cx).and_then(|_| {
                    let prepared = plan?;
                    if Instant::now() >= ticket.deadline {
                        return Err(EXPIRED);
                    }
                    desk.publish_project(&req, prepared, w, cx)
                });
                let _ = reply.try_send(Some(result.unwrap_or_else(failure)));
            });
        })
        .detach();
    }

    fn publish_project(
        &mut self,
        req: &Request,
        prepared: prepare::Plan,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Checked<V> {
        let prepare::Plan {
            target,
            mut summary,
            archive,
        } = prepared;
        let mut applied = false;
        if !req.preview
            && let Some(next) = target
        {
            if let Some(archive) = archive {
                archive.publish()?;
                self.import_target.invalidate();
                self.leave_project_home();
                self.pool.reset();
                self.organization.filter = crate::organization::Filter::All;
                self.drawer = "";
                self.api.restore = None;
                self.api.projects.switched = Some(Instant::now());
            }
            self.checkpoint();
            self.selection = next;
            self.changed(w, cx);
            self.status = format!("FreeShow API • {}", req.action);
            self.sync(cx);
            applied = true;
        }
        summary["revision"] = json!(self.writer.revision());
        if !req.query() {
            summary["preview"] = json!(req.preview);
            summary["applied"] = json!(applied);
        }
        Ok(json!({"action":req.action,"data":summary}))
    }
}
