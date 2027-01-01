//! An explicit refresh targets one plan chosen on this panel. No endpoint,
//! credential, file name, service ID or project mutation comes from the API.
use super::{Action, Desk, Panel, Query, Response, Sheet, button, client, model::Plan, reconcile};
use crate::{Context, Div, V, Window, col, div, json, library::ImportTarget, row, theme};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, rgb};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

const COOL_DOWN: Duration = Duration::from_secs(5);

pub(super) fn read_plan(path: &Path) -> Result<Sheet> {
    ensure!(crate::ext(path) == "json", "Choose a local plan JSON file");
    let stamp = crate::audio::LocalMedia::read(path)
        .context("Choose a regular local JSON file without links")?;
    ensure!(
        stamp.len() <= 2 * 1024 * 1024,
        "Choose a JSON file up to 2 MiB"
    );
    let file = std::fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "Choose a regular file");
    let mut bytes = vec![];
    file.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(
        stamp == crate::audio::LocalMedia::read(path)?,
        "Plan changed while reading. Refresh it again."
    );
    super::model::offline(&bytes)
}

#[derive(Clone)]
struct Version {
    target: ImportTarget,
    revision: u64,
    document: Weak<V>,
}
impl Version {
    fn capture(d: &Desk) -> Result<Self> {
        let doc = d
            .project()
            .interchange_data
            .as_ref()
            .context("Open the linked service first")?;
        Ok(Self {
            target: d.import_target,
            revision: d.writer.revision(),
            document: Arc::downgrade(doc),
        })
    }
    fn current(&self, d: &Desk) -> bool {
        self.target == d.import_target
            && self.revision == d.writer.revision()
            && d.project()
                .interchange_data
                .as_ref()
                .is_some_and(|v| self.document.as_ptr() == Arc::as_ptr(v))
    }
}
struct Grant {
    generation: u64,
    since: Instant,
    version: Version,
    service: String,
    plan: String,
}
impl Grant {
    fn valid(&self, d: &Desk, plan: &Plan) -> bool {
        d.api_running()
            && d.api_generation() == self.generation
            && self.version.current(d)
            && self.service == plan.service.id
            && self.plan == plan.plan.id
    }
}
pub(super) struct Review {
    version: Version,
    plan: Plan,
    comparison: reconcile::Comparison,
    generation: Option<u64>,
}
#[derive(Default)]
pub(super) struct State {
    file: Option<PathBuf>,
    grant: Option<Grant>,
    last: Option<Instant>,
    pub review: Option<Review>,
    pub(super) ticket: u64,
    pub(super) page: usize,
    #[cfg(test)]
    pub probe: Option<crate::Selection>,
}
impl State {
    fn cooled(&self, now: Instant) -> bool {
        self.last
            .is_none_or(|t| now.saturating_duration_since(t) >= COOL_DOWN)
    }
    pub(super) fn source(&mut self, file: Option<PathBuf>) {
        self.grant = None;
        self.review = None;
        self.file = file;
    }
}
impl Panel {
    fn preview(&self) -> Option<&Plan> {
        let Sheet::Preview(plan) = self.sheet.as_ref()? else {
            return None;
        };
        Some(plan)
    }
    fn approved(&self, d: &Desk) -> bool {
        self.sync
            .grant
            .as_ref()
            .is_some_and(|g| self.preview().is_some_and(|plan| g.valid(d, plan)))
    }
}

pub(super) enum Source {
    Offline(PathBuf),
    PlanningCenter(client::Auth),
    Loaded,
}
impl Source {
    pub(super) fn refresh(self, p: Plan, stop: &AtomicBool) -> Result<Plan> {
        let source = match self {
            Self::Offline(path) => read_plan(&path)?,
            Self::PlanningCenter(auth) => {
                auth.load(Query::Items(p.service.clone(), p.plan.clone()), stop)?
            }
            Self::Loaded => return Ok(p),
        };
        let Sheet::Preview(next) = source else {
            anyhow::bail!("Expected a complete plan")
        };
        ensure!(
            p.service.id == next.service.id && p.plan.id == next.plan.id,
            "This source now contains a different plan. Clear the session first."
        );
        Ok(next)
    }
}

impl Desk {
    pub(crate) fn provider_status(&self) -> V {
        let p = self
            .services
            .as_ref()
            .filter(|p| self.services_active(&p.session) && p.approved(self));
        let busy = p.is_some_and(|p| p.busy);
        let review = p.and_then(|p| p.sync.review.as_ref());
        json!({"approved":p.is_some(),"busy":busy,"review":review.is_some(),
            "canSync":p.is_some_and(|p|!busy && review.is_none() && p.sync.cooled(Instant::now())),
            "failed":p.is_some_and(|p|!p.error.is_empty()),
            "changes":review.map_or(0,|v|v.comparison.report.changes.len()),
            "conflicts":review.map_or(0,|v|v.comparison.report.conflicts.len())})
    }
    pub(crate) fn api_sync_provider(
        &mut self,
        queued: Option<Instant>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let p = self
            .services
            .as_ref()
            .context("Open Planning Center Services first")?;
        let now = Instant::now();
        ensure!(
            self.services_active(&p.session)
                && p.approved(self)
                && queued.is_some_and(
                    |q| q <= now && p.sync.grant.as_ref().is_some_and(|g| q >= g.since)
                ),
            "Approve controller refresh on this plan first"
        );
        ensure!(p.sync.cooled(now), "Wait five seconds between refreshes");
        self.compare_service(true, Some(self.api_generation()), w, cx)
    }
    pub(super) fn allow_service(&mut self, allow: bool) -> Result<()> {
        let grant = if allow {
            let p = self.services.as_ref().context("Open Services")?;
            ensure!(
                self.api_running() && self.services_active(&p.session) && !p.busy,
                "Start the local API first"
            );
            let plan = p
                .preview()
                .filter(|v| v.linked(self.project()))
                .context("Select the linked plan first")?;
            Some(Grant {
                generation: self.api_generation(),
                since: Instant::now(),
                version: Version::capture(self)?,
                service: plan.service.id.clone(),
                plan: plan.plan.id.clone(),
            })
        } else {
            None
        };
        self.services.as_mut().context("Open Services")?.sync.grant = grant;
        Ok(())
    }
    pub(super) fn compare_service(
        &mut self,
        refresh: bool,
        generation: Option<u64>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let p = self.services.as_ref().context("Open Services")?;
        ensure!(
            self.services_active(&p.session) && !p.busy && p.sync.review.is_none(),
            "Finish or dismiss the current review"
        );
        let plan = p
            .preview()
            .filter(|p| p.linked(self.project()))
            .context("Select the linked plan first")?
            .clone();
        let source = if !refresh {
            Source::Loaded
        } else if let Some(file) = &p.sync.file {
            Source::Offline(file.clone())
        } else if let Some(auth) = &p.auth {
            Source::PlanningCenter(client::Auth(auth.0.clone(), auth.1.clone()))
        } else {
            anyhow::bail!("Connect first")
        };
        let version = Version::capture(self)?;
        let current = self.project().clone();
        let p = self.services.as_mut().unwrap();
        p.error.clear();
        if refresh {
            p.sync.last = Some(Instant::now());
        }
        self.services_work(w, cx, move |stop| {
            let plan = source.refresh(plan, stop)?;
            ensure!(!stop.load(Ordering::Acquire), "Cancelled");
            let comparison = reconcile::compare(current, &plan)?;
            Ok(Response::Review(Box::new(Review {
                version,
                plan,
                comparison,
                generation,
            })))
        });
        cx.notify();
        Ok(())
    }
    pub(super) fn finish_service_review(&mut self, review: Review) -> Result<()> {
        ensure!(
            review.version.current(self),
            "Active project changed. Compare again."
        );
        let p = self.services.as_ref().context("Open Services")?;
        if let Some(generation) = review.generation {
            ensure!(
                self.api_generation() == generation && p.approved(self),
                "Controller session ended"
            );
        }
        let p = self.services.as_mut().unwrap();
        p.sheet = Some(Sheet::Preview(review.plan.clone()));
        p.sync.ticket = p.sync.ticket.wrapping_add(1);
        p.sync.page = 0;
        p.sync.review = Some(review);
        Ok(())
    }
    pub(super) fn apply_service(
        &mut self,
        ticket: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let p = self.services.as_ref().context("Open Services")?;
        ensure!(
            self.services_active(&p.session) && !p.busy && p.sync.ticket == ticket,
            "Review this plan first"
        );
        let review = p
            .sync
            .review
            .as_ref()
            .context("Compare this version first")?;
        ensure!(
            review.version.current(self) && review.plan.linked(self.project()),
            "The project changed. Dismiss and compare again."
        );
        ensure!(
            self.timeline.project_api_idle(),
            "Stop timeline playback before applying"
        );
        let project = review
            .comparison
            .project
            .as_ref()
            .context("This plan is up to date")?;
        let selected = project
            .shows
            .iter()
            .position(|s| s.key == self.show().key)
            .context("Active item changed")?;
        let project = project.clone();
        self.checkpoint();
        self.import_target.invalidate();
        self.selection.project = project;
        self.selection.show = selected;
        self.page = "Show";
        self.services = None;
        self.changed(w, cx);
        self.status = "Updated service • Undo restores the previous order and links".into();
        self.sync(cx);
        Ok(())
    }
    pub(super) fn service_review(&self, p: &Panel, review: &Review, cx: &Context<Self>) -> Div {
        let r = &review.comparison.report;
        let mut view = col()
            .gap_2()
            .flex_none()
            .child(format!(
                "Review service update • {} • {}",
                review.plan.service.name, review.plan.plan.name
            ))
            .child(format!(
                "{} changes • {} local decisions",
                r.changes.len(),
                r.conflicts.len()
            ));
        let mut actions = row()
            .gap_2()
            .flex_none()
            .flex_wrap()
            .child(button(cx, p, "Dismiss comparison", Action::Dismiss))
            .child(button(cx, p, "Clear session", Action::Forget));
        if !review.version.current(self) {
            view = view.child("The active project changed. Dismiss and compare again.");
        } else if review.comparison.project.is_some() {
            view=view.child("Applying saves the new comparison baseline and the changes below. Local slides and removed plan items stay in your service. Undo is available. No slides go live.");
            actions = actions.child(
                button(cx, p, "Apply reviewed update", Action::Apply(p.sync.ticket))
                    .bg(theme::chrome(0x27604c)),
            );
        } else {
            view = view.child("The plan has no changes since the last review.");
        }
        view = view.child(actions);
        // Bound the number of GPUI elements even for a large local project.
        const PAGE: usize = 64;
        let pages = (r.conflicts.len() + r.changes.len() + r.order.len()).div_ceil(PAGE);
        let page = p.sync.page.min(pages.saturating_sub(1));
        if pages > 1 {
            let mut nav =
                row()
                    .flex_none()
                    .gap_2()
                    .child(format!("Review {} / {}", page + 1, pages));
            if page > 0 {
                nav = nav.child(button(cx, p, "Previous page", Action::ReviewPage(page - 1)));
            }
            if page + 1 < pages {
                nav = nav.child(button(cx, p, "Next page", Action::ReviewPage(page + 1)));
            }
            view = view.child(nav);
        }
        let lines = r
            .conflicts
            .iter()
            .map(|v| ("Local", v))
            .chain(r.changes.iter().map(|v| ("Update", v)))
            .chain(r.order.iter().map(|v| ("Order", v)));
        view = view.children(lines.skip(page * PAGE).take(PAGE).map(|(kind, v)| {
            div()
                .flex_none()
                .when(kind == "Local", |d| d.text_color(rgb(0xffc88b)))
                .child(format!("{kind} • {v}"))
        }));
        view
    }
    pub(super) fn service_controls(&self, p: &Panel, cx: &Context<Self>) -> Div {
        let mut view = col().flex_none().gap_1();
        let mut buttons = row()
            .gap_2()
            .flex_none()
            .flex_wrap()
            .child(button(cx, p, "Compare loaded plan", Action::Compare))
            .child(button(cx, p, "Refresh and compare", Action::Sync));
        let origin = if p.sync.file.is_some() {
            "the selected JSON file"
        } else {
            "this Planning Center plan over HTTPS"
        };
        view = view.child(format!(
            "Linked service • Refresh rereads {origin}. Review changes before applying."
        ));
        if self.api_running() {
            let allowed = p.approved(self);
            view=view.child("API refresh lets authenticated clients request a comparison while this page stays open. Only you can apply the changes.");
            buttons = buttons.child(button(
                cx,
                p,
                if allowed {
                    "Revoke API refresh"
                } else {
                    "Allow API refresh"
                },
                Action::Allow(!allowed),
            ));
        }
        view.child(buttons)
    }
}
