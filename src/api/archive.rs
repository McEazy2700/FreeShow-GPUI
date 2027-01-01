//! One local click grants access to one visible copy in one direction.
//! Deliberately separate from commands that a show or macro could trigger.
use super::wire::Call;
use crate::{Desk, V, json, organization::IndexWrite, show::id};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

const TIMEOUT: Duration = Duration::from_secs(60);
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Show,
    Project,
}
impl Source {
    pub(crate) fn action(self, archive: bool) -> &'static str {
        match (self, archive) {
            (Self::Show, true) => "delete_show",
            (Self::Show, false) => "restore_show",
            (Self::Project, true) => "delete_project",
            (Self::Project, false) => "restore_project",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub source: Source,
    pub id: String,
    pub name: String,
    pub archive: bool,
    pub revision: u64,
}
impl Target {
    fn valid(&self) -> bool {
        !self.id.trim().is_empty()
            && self.id.len() <= 512
            && !self.id.chars().any(char::is_control)
            && !self.id.contains(['/', '\\', ':'])
            && !matches!(self.id.as_str(), "." | "..")
            && self.name.len() <= 1024
    }
}

#[derive(Clone)]
struct Grant {
    target: Target,
    session: u64,
    service: u64,
    expires: Instant,
    revision: String,
    reviewed: bool,
}
impl Grant {
    fn new(target: Target, session: u64, service: u64) -> Self {
        Self {
            target,
            session,
            service,
            expires: Instant::now() + TIMEOUT,
            revision: id(),
            reviewed: false,
        }
    }
    fn current(&self, target: &Target, session: u64, service: u64) -> bool {
        Instant::now() < self.expires
            && self.session == session
            && self.service == service
            && self.target == *target
    }
    fn parse(&self, data: &V) -> Result<bool> {
        let o = data.as_object().context("Expected an archive request")?;
        let t = &self.target;
        let preview = data["preview"].as_bool().context("Specify preview")?;
        ensure!(
            t.valid()
                && data["action"] == t.source.action(t.archive)
                && o.keys()
                    .all(|k| matches!(k.as_str(), "action" | "preview" | "id")
                        || !preview && k == "expectedRevision")
                && data.get("id").is_none_or(|v| v.as_str() == Some(&t.id)),
            "Unexpected target or parameters"
        );
        if !preview {
            ensure!(
                self.reviewed
                    && data.get("id").is_some()
                    && data["expectedRevision"].as_str() == Some(&self.revision),
                "Review the approved copy first"
            );
        }
        Ok(preview)
    }
    fn response(&self, preview: bool) -> V {
        let t = &self.target;
        let mut data = json!({
            "id": t.id, "name": t.name, "archive": t.archive,
            "preview": preview, "applied": !preview, "reversible": true
        });
        if preview {
            data["revision"] = json!(self.revision);
        }
        json!({"action":t.source.action(t.archive),"data":data})
    }
}

#[derive(Default)]
pub(super) struct State {
    grant: Option<Grant>,
    busy: bool,
    #[cfg(test)]
    probe: Option<Box<tests::Probe>>,
}

pub(crate) type Install = Box<dyn FnOnce(&mut Desk, &mut Window, &mut Context<Desk>) + Send>;
pub(crate) type Stage = Box<dyn FnOnce() -> Result<Option<(IndexWrite, Install)>> + Send>;

pub(super) fn handles(data: &V) -> bool {
    matches!(
        data["action"].as_str(),
        Some("delete_project" | "delete_show" | "restore_project" | "restore_show")
    )
}

fn refused(locked: bool) -> V {
    // Neither IO errors nor unapproved IDs and paths travel to the client.
    json!({"status":if locked {423} else {400},"error":"Select and approve one local copy, then preview it again"})
}

impl Desk {
    fn archive_target(&self, source: Source) -> Option<Target> {
        if self.locked || self.page != "Show" || self.popup.is_some() || !self.api_running() {
            return None;
        }
        match source {
            Source::Project => self.project_archive_target(),
            Source::Show => self.library_archive_target(),
        }
    }
    fn current_archive_grant(&self) -> Option<&Grant> {
        let grant = self.api.archive.grant.as_ref()?;
        let target = self.archive_target(grant.target.source)?;
        grant
            .current(&target, self.api_generation(), self.writer.revision())
            .then_some(grant)
    }
    pub(crate) fn guard_archive_access(&mut self) -> bool {
        if self.api.archive.grant.is_some() && self.current_archive_grant().is_none() {
            self.api.archive.grant = None;
            return true;
        }
        false
    }
    pub(crate) fn archive_access_label(&self, source: Source, archive: bool) -> &'static str {
        if self
            .current_archive_grant()
            .is_some_and(|grant| grant.target.source == source)
        {
            "Revoke API access"
        } else if archive {
            "Allow API archive once"
        } else {
            "Allow API restore once"
        }
    }
    pub(crate) fn toggle_archive_access(&mut self, source: Source, cx: &gpui::App) -> Result<()> {
        if self
            .current_archive_grant()
            .is_some_and(|g| g.target.source == source)
        {
            self.api.archive.grant = None;
            self.status = "API archive access revoked".into();
            return Ok(());
        }
        let target = self
            .archive_target(source)
            .filter(Target::valid)
            .context("Select one unlocked public copy with the local API running")?;
        self.check_archive_title(&target, cx)?;
        let verb = if target.archive { "archive" } else { "restore" };
        self.status = format!(
            "API may {verb} “{}” once within 60 seconds. Keep this selection open.",
            target.name
        );
        self.api.archive.grant = Some(Grant::new(
            target,
            self.api_generation(),
            self.writer.revision(),
        ));
        Ok(())
    }

    pub(super) fn queue_archive_request(
        &mut self,
        call: Call,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prepare = || -> Result<_> {
            ensure!(
                !self.api.archive.busy && Instant::now() < call.deadline,
                "Archive is busy"
            );
            let grant = self.current_archive_grant().context("No permission")?;
            self.check_archive_title(&grant.target, cx)?;
            let preview = grant.parse(&call.data)?;
            let work = match grant.target.source {
                Source::Project => self.stage_project_archive(&grant.target, preview)?,
                Source::Show => self.stage_library_archive(&grant.target, preview)?,
            };
            Ok((grant.clone(), preview, work))
        };
        let Ok((grant, preview, work)) = prepare() else {
            let _ = call.reply.try_send(Some(refused(self.locked)));
            return;
        };
        self.api.archive.busy = true;
        let pending = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(w, async move |this, cx| {
            let result = pending.await;
            let _ = this.update_in(cx, |desk, w, cx| {
                // Stopping the API has already discarded the previous queue.
                // An older callback must not release a newer session's work.
                if desk.api_generation() == grant.session {
                    desk.api.archive.busy = false;
                }
                let same = desk
                    .current_archive_grant()
                    .is_some_and(|g| g.revision == grant.revision);
                let answer = (|| -> Result<V> {
                    ensure!(
                        same && Instant::now() < call.deadline,
                        "Archive permission expired"
                    );
                    desk.check_archive_title(&grant.target, cx)?;
                    let plan = result?;
                    if preview {
                        ensure!(plan.is_none(), "Unexpected write");
                        desk.api.archive.grant.as_mut().unwrap().reviewed = true;
                    } else {
                        let (index, install) = plan.context("Missing index")?;
                        desk.api.archive.grant = None;
                        // All parsing, validation, serialization and flushing ran on
                        // a worker. The atomic rename is the only publication.
                        index.publish()?;
                        install(desk, w, cx);
                        let verb = if grant.target.archive {
                            "Archived"
                        } else {
                            "Restored"
                        };
                        desk.status = format!("API • {verb} local copy “{}”", grant.target.name);
                    }
                    Ok(grant.response(preview))
                })();
                let answer = answer.unwrap_or_else(|e| {
                    if same {
                        desk.api.archive.grant = None;
                        desk.status = format!("API archive cancelled • {e}");
                    }
                    refused(desk.locked)
                });
                cx.notify();
                let _ = call.reply.try_send(Some(answer));
            });
        })
        .detach();
    }
}
