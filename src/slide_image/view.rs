use super::*;
use crate::{Cmd, row};
use gpui::{Div, ObjectFit, SharedString, Stateful, img, prelude::*, px, rgb};

#[derive(Copy, Clone)]
enum Action {
    Save,
    Share,
    Revoke,
}
fn action(cx: &Context<Desk>, label: &'static str, op: Action) -> Stateful<Div> {
    row()
        .id(SharedString::from(label))
        .h(px(32.))
        .px_3()
        .flex_none()
        .rounded_sm()
        .cursor_pointer()
        .bg(rgb(match op {
            Action::Save => 0xa80061,
            Action::Share => 0x236545,
            Action::Revoke => 0x8a2343,
        }))
        .hover(|b| b.bg(rgb(0x596781)))
        .child(label)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.still_action(op, cx) {
                d.still.notice = e.to_string();
            }
            cx.notify();
        }))
}
impl Desk {
    fn still_action(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        if matches!(action, Action::Revoke) {
            self.api.still = None;
            self.still.notice = "Thumbnail sharing stopped".into();
            return Ok(());
        }
        let still = self.still.ready.as_ref().context("Refresh the preview")?;
        ensure!(
            self.page == "Slide image" && !self.locked && self.still_selected(still),
            "Refresh the preview"
        );
        if matches!(action, Action::Share) {
            ensure!(self.api_running(), "Enable the API first");
            self.api.still = Some(Grant {
                show: still.show.clone(),
                index: still.index,
                since: Instant::now(),
                jpeg: still
                    .jpeg
                    .clone()
                    .context("Thumbnail exceeds controller size limit")?,
            });
            self.still.notice =
                "Local API clients can read this JPEG until revoked or the API stops.".into();
            return Ok(());
        }
        let png = still.png.clone();
        let ask = cx.prompt_for_new_path(
            &dirs::document_dir().unwrap_or_else(crate::home),
            Some(&format!("slide-{}.png", still.index + 1)),
        );
        let worker = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let notice = match ask.await {
                Ok(Ok(Some(path))) => worker
                    .spawn(async move { save(path, &png) })
                    .await
                    .unwrap_or_else(|e| format!("{e:#}")),
                Ok(Err(e)) => e.to_string(),
                _ => return,
            };
            let _ = this.update(cx, |d, cx| {
                d.status = notice.clone();
                d.still.notice = notice;
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    pub(crate) fn slide_image_panel(
        &self,
        mut main: Div,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let ready = self
            .still
            .ready
            .as_ref()
            .filter(|s| !self.locked && self.still_selected(s));
        let mut toolbar =
            row()
                .gap_2()
                .flex_wrap()
                .child(crate::ui::button(cx, "", "Back", Cmd::Page("Show")));
        if !self.still.busy && !self.locked {
            toolbar = toolbar.child(crate::ui::button(
                cx,
                "",
                "Refresh",
                Cmd::Page("Slide image"),
            ));
        }
        if ready.is_some() {
            toolbar = toolbar.child(action(cx, "Save PNG…", Action::Save));
            if self.api_running() && self.api.still.is_none() {
                toolbar = toolbar.child(action(cx, "Share JPEG via API", Action::Share));
            }
        }
        if self.api.still.is_some() {
            toolbar = toolbar.child(action(cx, "Stop sharing", Action::Revoke));
        }
        main = main.p_4().gap_3().child(toolbar).child(format!(
            "Slide {}   /   {}   •   1920 × 1080",
            self.selection.cue + 1,
            self.show().name()
        ));
        if let Some(still) = ready {
            let w = (width - 36.)
                .min((height - 244.) * 16. / 9.)
                .clamp(64., 960.);
            main = main.child(
                img(still.preview.clone())
                    .object_fit(ObjectFit::Contain)
                    .w(px(w))
                    .h(px(w * 9. / 16.)),
            );
        }
        main.child(if ready.is_none()&&self.still.ready.is_some(){"Selection changed or locked. Refresh when ready.".into()}else{self.still.notice.clone()})
        .child("Static design only. Live overlays, presenter notes, shadows and transitions are excluded. Font spacing and borders can differ.")
    }
}
