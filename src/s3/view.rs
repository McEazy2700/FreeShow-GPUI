use super::{
    Approval, Done, Object, Plan, Review, Uuid,
    sign::{Credentials, Location},
};
use crate::*;
use gpui::PathPromptOptions;
use std::sync::atomic::{AtomicBool, Ordering};
use zeroize::Zeroizing;

pub(crate) struct Panel {
    fields: [Field; 7],
    session: Arc<AtomicBool>,
    pending: Option<Approval>,
    downloaded: Option<Review>,
    busy: bool,
    notice: String,
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.session.store(true, Ordering::Release);
    }
}
impl Panel {
    pub(crate) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let fields = std::array::from_fn(|i| {
            let (hint, max) = [
                ("Blank for AWS or HTTPS host for a compatible service", 260),
                ("Default us-east-1 · use auto for R2", 64),
                ("Bucket", 840),
                ("Optional folder inside the bucket", 768),
                ("Access key ID", 128),
                ("Secret access key", 512),
                ("Session token if required", 4096),
            ][i];
            let field = cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(locale::tr(hint))
                    .masked(i >= 4)
                    .validate(move |s, _| s.len() <= max)
            });
            locale::watch(&field, hint);
            field
        });
        Self {
            fields,
            session: Arc::new(AtomicBool::new(false)),
            busy: false,
            pending: None,
            downloaded: None,
            notice: String::new(),
        }
    }
    fn plan(&self, object: Object, cx: &App) -> Result<Plan> {
        let get = |i: usize| value(&self.fields[i], cx);
        let location = Location::parse(&get(0), &get(1), &get(2), &get(3))?;
        let credentials = Credentials {
            access: Zeroizing::new(get(4)),
            secret: Zeroizing::new(get(5)),
            token: Zeroizing::new(get(6)),
        };
        credentials.check()?;
        Ok(Plan {
            location,
            credentials,
            object,
        })
    }
}
#[derive(Clone, Copy, Debug)]
enum Action {
    Current,
    Previous,
    Choose,
    Confirm,
    Open,
    Forget,
}
fn key(cx: &Context<Desk>, s: &Panel, action: Action, label: &'static str) -> Stateful<Div> {
    let token = s.session.clone();
    row()
        .id(SharedString::from(format!("s3-{action:?}")))
        .h(px(30.))
        .px_2()
        .rounded_sm()
        .cursor_pointer()
        .bg(theme::chrome(match action {
            Action::Confirm => 0x8b3156,
            Action::Open => 0x255948,
            _ => 0x393e51,
        }))
        .hover(|v| v.bg(theme::chrome(0x565f79)))
        .child(locale::tr(label))
        .on_click(cx.listener(move |d, _, w, cx| {
            if !d.s3_active(&token) {
                return;
            }
            w.focus(&d.focus);
            if let Err(e) = d.s3_action(action, w, cx)
                && let Some(s) = d.s3.as_mut()
            {
                s.notice = e.to_string();
            }
            cx.notify();
        }))
}
impl Desk {
    fn s3_active(&self, token: &Arc<AtomicBool>) -> bool {
        self.page == "S3"
            && !self.locked
            && self
                .s3
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(&s.session, token))
    }
    fn s3_work(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&AtomicBool) -> Result<Done> + Send + 'static,
    ) {
        let Some(s) = self.s3.as_mut() else {
            return;
        };
        s.busy = true;
        let session = s.session.clone();
        let flag = session.clone();
        let (tx, rx) = futures::channel::oneshot::channel();
        let _ = std::thread::Builder::new()
            .name("freeshow-s3".into())
            .spawn(move || {
                if !flag.load(Ordering::Acquire) {
                    let _ = tx.send(work(&flag));
                }
            });
        cx.spawn_in(w, async move |this, cx| {
            let result = rx
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Backup worker unavailable")));
            let _ = this.update_in(cx, |d, _, cx| {
                if !d.s3_active(&session) {
                    return;
                }
                let Some(s) = d.s3.as_mut() else {
                    return;
                };
                s.busy = false;
                s.notice.clear();
                match result {
                    Ok(Done::Checked(approval)) => s.pending = Some(approval),
                    Ok(Done::Downloaded(review)) => s.downloaded = Some(review),
                    Ok(Done::Sent(target)) => s.notice = format!("Archive created at {target}"),
                    Err(e) => s.notice = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn s3_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            self.page == "S3" && !self.locked,
            "Open S3 backups while unlocked"
        );
        let s = self
            .s3
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Open a new session"))?;
        if matches!(action, Action::Forget) {
            let busy = s.busy;
            *s = Panel::new(w, cx);
            if busy {
                s.notice="Session cleared. A request already accepted by the provider cannot be recalled.".into();
            }
            return Ok(());
        }
        ensure!(!s.busy, "Wait for the current operation");
        s.notice.clear();
        match action {
            Action::Open => {
                let review = s
                    .downloaded
                    .take()
                    .ok_or_else(|| anyhow::anyhow!("Check a backup first"))?;
                self.s3_review(review, w, cx)?;
            }
            Action::Confirm => {
                let approved = s
                    .pending
                    .take()
                    .ok_or_else(|| anyhow::anyhow!("Review a transfer first"))?;
                s.notice = if approved.plan.object.upload() {
                    "Sending reviewed archive…"
                } else {
                    "Downloading and checking backup…"
                }
                .into();
                self.s3_work(w, cx, move |stop| approved.run(stop));
            }
            Action::Choose | Action::Current | Action::Previous => {
                ensure!(
                    s.pending.is_none() && s.downloaded.is_none(),
                    "Finish the current review first"
                );
                let object = match action {
                    Action::Current => Object::Current,
                    Action::Previous => Object::Previous,
                    _ => Object::Archive(Uuid::new_v4()),
                };
                let plan = s.plan(object, cx)?;
                if object.upload() {
                    drop(plan);
                    let session = s.session.clone();
                    s.busy = true;
                    s.notice =
                        "Select a local backup ZIP to inspect. Nothing has been sent.".into();
                    let dialog = cx.prompt_for_paths(PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: false,
                        prompt: Some("Review FreeShow backup ZIP".into()),
                    });
                    cx.spawn_in(w, async move |this, cx| {
                        let response = dialog.await;
                        let _ = this.update_in(cx, |d, w, cx| {
                            if !d.s3_active(&session) {
                                return;
                            }
                            let Some(s) = d.s3.as_mut() else {
                                return;
                            };
                            s.busy = false;
                            s.notice.clear();
                            if let Ok(Ok(Some(files))) = response
                                && let Some(file) = files.into_iter().next()
                            {
                                match s.plan(object, cx) {
                                    Ok(plan) => {
                                        s.notice = "Checking the selected backup locally…".into();
                                        d.s3_work(w, cx, move |_| Approval::prepare(plan, &file));
                                    }
                                    Err(e) => s.notice = e.to_string(),
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                } else {
                    s.pending = Some(Approval { plan, upload: None });
                }
            }
            Action::Forget => {}
        }
        Ok(())
    }
    pub(crate) fn s3_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let mut panel = col()
            .id("s3-backups")
            .size_full()
            .overflow_y_scroll()
            .gap_3()
            .p_3()
            .text_sm()
            .child(
                row()
                    .flex_none()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("S3 backups"),
                    )
                    .child(div().flex_1())
                    .child(ui::button(cx, "settings", "Settings", Page("Settings")))
                    .child(ui::button(cx, "back", "Library", Page("Library"))),
            );
        let Some(s) = self.s3.as_ref() else {
            return main.child(
                panel
                    .child("Unlock and reopen S3 backups to start a new session.")
                    .child(ui::button(cx, "", "Open S3 backups", Page("S3"))),
            );
        };
        let line = || row().gap_2().flex_wrap().flex_none();
        let label = |text: &'static str| div().text_color(theme::chrome(0xffcd75)).child(text);
        let btn = |a, l| key(cx, s, a, l);
        if s.busy {
            panel = panel.child(btn(Action::Forget, "Cancel and forget"));
        } else if let Some(approval) = &s.pending {
            panel = panel
                .child(label(
                    "Confirm the HTTPS destination before sending a signed request.",
                ))
                .child(
                    row()
                        .id("s3-address")
                        .flex_none()
                        .overflow_x_scroll()
                        .child(div().flex_none().child(approval.plan.target())),
                );
            let confirm = if let Some(backup) = &approval.upload {
                panel=panel.child(format!("{} · {} bytes · {} ZIP members",backup.name,backup.data.len(),backup.members))
                    .child(backup.report.clone())
                    .child(label("The whole original ZIP is sent, including private shows, notes and any settings. Check that you trust this destination and have permission to share every file."))
                    .child("A new archive is created once. Current and previous backups are never replaced.");
                "Upload this ZIP"
            } else {
                panel=panel.child("Download a temporary snapshot. You can review it before saving a separate library.");
                "Download for review"
            };
            panel = panel.child(
                line()
                    .child(btn(Action::Forget, "Cancel and forget"))
                    .child(btn(Action::Confirm, confirm)),
            );
        } else if let Some(review) = &s.downloaded {
            panel=panel.child(review.summary()).child("Nothing has been installed. Continue to review the imported shows and settings. This ends the S3 session.")
                .child(line().child(btn(Action::Forget,"Discard and forget")).child(btn(Action::Open,"Review in Library")));
        } else {
            panel=panel.child("Manual transfers only. Leaving this page or locking clears this session. Only use an endpoint you trust. HTTPS and certificate verification are required.")
                .child("Downloads read current.zip or previous.zip. Uploads create a separate archive. ZIP limit 64 MiB.");
            for (field, title) in s.fields.iter().zip([
                "Endpoint",
                "Region",
                "Bucket",
                "Prefix",
                "Access key ID",
                "Secret access key",
                "Session token",
            ]) {
                panel = panel.child(
                    row()
                        .w_full()
                        .flex_none()
                        .gap_2()
                        .child(div().w(px(160.)).child(title))
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(field).w_full()),
                        ),
                );
            }
            panel = panel.child(
                line()
                    .child(btn(Action::Current, "Get current"))
                    .child(btn(Action::Previous, "Get previous"))
                    .child(btn(Action::Choose, "Choose ZIP to upload…"))
                    .child(btn(Action::Forget, "Forget session")),
            );
        }
        if !s.notice.is_empty() {
            panel = panel.child(
                div()
                    .text_color(theme::chrome(0xffcd75))
                    .child(s.notice.clone()),
            );
        }
        main.child(panel)
    }
}
