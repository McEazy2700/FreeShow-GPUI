//! Planning Center Services. Read-only imports and operator-reviewed plan refreshes.
mod client;
mod model;
mod reconcile;
mod sync;
#[cfg(test)]
mod sync_tests;
use crate::*;
use model::{Query, Sheet};
use std::sync::atomic::{AtomicBool, Ordering};
use zeroize::Zeroizing;

enum Response {
    Data(Sheet, Option<PathBuf>),
    Review(Box<sync::Review>),
    Project(Project, library::ImportTarget, Vec<Arc<Show>>),
}
pub(super) struct Panel {
    fields: Option<[Field; 2]>,
    auth: Option<client::Auth>,
    sheet: Option<Sheet>,
    session: Arc<AtomicBool>,
    sync: sync::State,
    busy: bool,
    local: bool,
    error: String,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.session.store(true, Ordering::Release);
    }
}
impl Panel {
    pub fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let fields = ["Application ID", "Secret"].map(|label| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(label)
                    .masked(true)
                    .validate(|s, _| s.len() <= 512)
            })
        });
        Self {
            fields: Some(fields),
            auth: None,
            sheet: None,
            session: Arc::new(AtomicBool::new(false)),
            sync: sync::State::default(),
            busy: false,
            local: false,
            error: String::new(),
        }
    }
}
#[derive(Debug, Clone, Copy)]
enum Action {
    Connect,
    Forget,
    File,
    Choose(usize),
    Refresh,
    Back,
    Match,
    Allow(bool),
    Compare,
    Sync,
    Dismiss,
    Apply(u64),
    ReviewPage(usize),
    Import,
}
fn button(
    cx: &Context<Desk>,
    p: &Panel,
    label: impl Into<SharedString>,
    action: Action,
) -> Stateful<Div> {
    let token = p.session.clone();
    row()
        .id(SharedString::from(format!("services-{action:?}")))
        .bg(theme::chrome(0x35394a))
        .hover(|s| s.bg(theme::hover(false)))
        .rounded_sm()
        .flex_none()
        .px_2()
        .h(px(32.))
        .cursor_pointer()
        .child(div().min_w_0().truncate().child(label.into()))
        .on_click(cx.listener(move |d, _, w, cx| {
            if !d.services_active(&token) {
                return;
            }
            w.focus(&d.focus);
            if let Err(e) = d.services_action(action, w, cx)
                && let Some(p) = &mut d.services
            {
                p.error = e.to_string();
            }
            d.sync(cx);
        }))
}
impl Desk {
    fn services_active(&self, id: &Arc<AtomicBool>) -> bool {
        self.page == "Services"
            && !self.locked
            && self
                .services
                .as_ref()
                .is_some_and(|p| Arc::ptr_eq(&p.session, id))
    }
    fn services_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let p = self
            .services
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Open Services first"))?;
        if matches!(action, Action::Forget) {
            *p = Panel::new(w, cx);
            return Ok(());
        }
        ensure!(!p.busy, "Wait for the current request");
        p.error.clear();
        let query = match action {
            Action::Forget => unreachable!(),
            Action::Allow(allow) => return self.allow_service(allow),
            Action::Compare | Action::Sync => {
                return self.compare_service(matches!(action, Action::Sync), None, w, cx);
            }
            Action::ReviewPage(n) => {
                p.sync.page = n;
                return Ok(());
            }
            Action::Dismiss => {
                p.sync.review = None;
                return Ok(());
            }
            Action::Apply(ticket) => return self.apply_service(ticket, w, cx),
            Action::File => {
                let id = p.session.clone();
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Open plan items JSON".into()),
                });
                p.busy = true;
                cx.spawn_in(w, async move |this, cx| {
                    let choice = picker.await;
                    let _ = this.update_in(cx, |d, w, cx| {
                        if !d.services_active(&id) {
                            return;
                        }
                        let p = d.services.as_mut().unwrap();
                        p.busy = false;
                        cx.notify();
                        if let Ok(Ok(Some(paths))) = choice
                            && let Some(path) = paths.first().cloned()
                        {
                            d.services_work(w, cx, move |_| {
                                Ok(Response::Data(sync::read_plan(&path)?, Some(path)))
                            });
                        }
                    });
                })
                .detach();
                return Ok(());
            }
            Action::Connect => {
                let [a, b] = p
                    .fields
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("Start a new session"))?;
                let auth = client::Auth(Zeroizing::new(value(a, cx)), Zeroizing::new(value(b, cx)));
                auth.validate()?;
                p.fields = None;
                p.auth = Some(auth);
                Query::Services
            }
            Action::Refresh => match &p.sheet {
                Some(Sheet::Preview(plan)) => Query::Items(plan.service.clone(), plan.plan.clone()),
                Some(Sheet::List(q, _)) => q.clone(),
                _ => Query::Services,
            },
            Action::Back => match &p.sheet {
                Some(Sheet::Preview(plan)) => Query::Plans(plan.service.clone()),
                _ => Query::Services,
            },
            Action::Choose(i) => {
                let Some(Sheet::List(q, items)) = &p.sheet else {
                    anyhow::bail!("Reload the list")
                };
                let choice = items
                    .get(i)
                    .ok_or_else(|| anyhow::anyhow!("Selection expired"))?
                    .clone();
                match q {
                    Query::Services => Query::Plans(choice),
                    Query::Plans(s) => Query::Items(s.clone(), choice),
                    _ => anyhow::bail!("Select a plan"),
                }
            }
            Action::Match => {
                p.local = !p.local;
                return Ok(());
            }
            Action::Import => {
                let Some(Sheet::Preview(plan)) = &p.sheet else {
                    anyhow::bail!("Preview a plan first")
                };
                let plan = plan.clone();
                let use_local = p.local;
                let source = self.selection.project.clone();
                let expected = self.import_target;
                self.services_work(w, cx, move |cancel| {
                    let project = plan.build(&source, use_local)?;
                    ensure!(!cancel.load(Ordering::Acquire), "Cancelled");
                    Ok(Response::Project(project, expected, source.shows))
                });
                return Ok(());
            }
        };
        let a = p
            .auth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Connect first"))?;
        let auth = client::Auth(a.0.clone(), a.1.clone());
        self.services_work(w, cx, move |cancel| {
            Ok(Response::Data(auth.load(query, cancel)?, None))
        });
        Ok(())
    }
    fn services_work(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&AtomicBool) -> Result<Response> + Send + 'static,
    ) {
        let p = self.services.as_mut().unwrap();
        let id = p.session.clone();
        let cancel = id.clone();
        p.busy = true;
        let (tx, rx) = futures::channel::oneshot::channel();
        let _ = std::thread::Builder::new()
            .name("freeshow-services".into())
            .spawn(move || {
                if !cancel.load(Ordering::Acquire) {
                    let _ = tx.send(work(&cancel));
                }
            });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Cannot load service list")));
            let _ = this.update_in(cx, |d, w, cx| {
                if !d.services_active(&id) {
                    return;
                }
                let p = d.services.as_mut().unwrap();
                p.busy = false;
                match result {
                    Ok(Response::Project(project, expected, shows)) => {
                        if expected != d.import_target
                            || shows.len() != d.selection.project.shows.len()
                            || shows
                                .iter()
                                .zip(&d.selection.project.shows)
                                .any(|(a, b)| !Arc::ptr_eq(a, b))
                        {
                            p.error = "Active project changed. Review matches again.".into();
                        } else if let Err(e) = d.archive_session() {
                            d.services.as_mut().unwrap().error = e.to_string();
                        } else {
                            d.checkpoint();
                            d.selection = Selection {
                                show: 0,
                                cue: 0,
                                project,
                            };
                            d.page = "Show";
                            d.services = None;
                            d.changed(w, cx);
                            d.status =
                                "Service copy opened • review blank placeholders before presenting"
                                    .into();
                            d.sync(cx);
                        }
                    }
                    Ok(Response::Review(review)) => {
                        if let Err(e) = d.finish_service_review(*review) {
                            d.services.as_mut().unwrap().error = e.to_string();
                        }
                    }
                    Ok(Response::Data(sheet, file)) => {
                        p.sync.source(file);
                        p.sheet = Some(sheet);
                        p.local = false;
                    }
                    Err(e) => p.error = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn services_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let mut view = col()
            .id("services")
            .size_full()
            .p_4()
            .gap_2()
            .overflow_y_scroll()
            .text_sm()
            .child(
                row()
                    .gap_2()
                    .flex_none()
                    .child(ui::button(cx, "back", "Settings", Page("Settings")))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child("Planning Center Services"),
                    ),
            );
        let Some(p) = &self.services else {
            return main.child(view.child("Unlock and reopen Services."));
        };
        let btn = |s: &'static str, action| button(cx, p, s, action);
        if !p.error.is_empty() {
            view = view.child(div().text_color(rgb(0xffcc66)).child(p.error.clone()));
        }
        if p.busy {
            return main.child(
                view.child("Loading…")
                    .child(btn("Cancel and clear", Action::Forget)),
            );
        }
        if let Some(review) = &p.sync.review {
            return main.child(view.child(self.service_review(p, review, cx)));
        }
        let mut nav = row()
            .flex_none()
            .gap_2()
            .flex_wrap()
            .child(btn("Clear session", Action::Forget));
        if p.auth.is_some() {
            nav = nav.child(btn("Refresh", Action::Refresh));
            if !matches!(&p.sheet, None | Some(Sheet::List(Query::Services, _))) {
                nav = nav.child(btn("Back", Action::Back));
            }
        }
        match &p.sheet {
            None if p.fields.is_some() => {
                let [a, b] = p.fields.as_ref().unwrap();
                view=view.child("Enter your own Planning Center personal access token pair. Connect reads service types from api.planningcenteronline.com over HTTPS. Selecting a service reads upcoming plans and selecting a plan reads its item list.")
                    .child(Input::new(a)).child(Input::new(b))
                    .child(row().gap_2().child(btn("Connect and read",Action::Connect)).child(btn("Open plan JSON…",Action::File)))
                    .child("No uploads. Leaving this page or locking the output clears the session. Use a personal token only on a trusted device.");
            }
            Some(Sheet::List(q, items)) => {
                view = view.child(nav).child(match q {
                    Query::Plans(t) => format!("Upcoming plans • {}", t.name),
                    _ => "Select a service type".to_string(),
                });
                if items.is_empty() {
                    view = view.child("No entries found.");
                }
                view = view.children(items.iter().enumerate().map(|(i, v)| {
                    button(cx, p, format!("{}  {}", v.date, v.name), Action::Choose(i))
                }));
            }
            Some(Sheet::Preview(plan)) => {
                let matches = plan.matches(self.project());
                let n = matches.iter().flatten().count();
                let count = plan.items.iter().filter(|v| v.kind != "header").count();
                view = view.child(nav).child(format!(
                    "{} • {}   {}",
                    plan.service.name, plan.plan.name, plan.plan.date
                ));
                if plan.linked(self.project()) {
                    view = view.child(self.service_controls(p, cx));
                }
                view=view.child(format!("{count} items • {n} unique title matches in the current project"))
                    .child("A new project copy opens after archiving the current session. Unmatched items are blank shows. Check local actions before presenting. No arrangements, attachments or lyrics are downloaded.")
                    .child(row().flex_none().flex_wrap().gap_2()
                        .child(btn(if p.local{"Use blanks only"}else{"Match current shows"},Action::Match))
                        .child(btn("Open service copy",Action::Import).bg(theme::chrome(0x863155))));
                for (item, found) in plan.items.iter().zip(matches) {
                    let text = if item.kind == "header" {
                        format!("— {} —", item.title)
                    } else {
                        let status = if p.local && found.is_some() {
                            "Local"
                        } else {
                            "Blank"
                        };
                        format!(
                            "{}  {}:{:02}   {}  •  {}",
                            status,
                            item.seconds / 60,
                            item.seconds % 60,
                            item.kind,
                            item.title
                        )
                    };
                    view = view.child(div().flex_none().child(text));
                }
            }
            _ => view = view.child(nav),
        }
        main.child(view)
    }
}
