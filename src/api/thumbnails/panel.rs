//! Review sits alongside playback permissions, with its own picker and
//! revocations. Neither operation implicitly authorizes the other.
use super::{prepare, *};
use crate::{col, row, theme::chrome};
use gpui::{
    Div, ObjectFit, PathPromptOptions, SharedString, Stateful, div, img, prelude::*, px, rgb,
};

#[derive(Clone)]
pub(super) enum Button {
    Choose,
    Back,
    Next,
    Share(String),
    Cancel,
    Revoke(String),
    Reset,
}
fn button(cx: &Context<Desk>, i: usize, label: &'static str, op: Button) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("api-thumbnail-{label}-{i}")))
        .h(px(28.))
        .px_2()
        .flex_none()
        .cursor_pointer()
        .rounded_sm()
        .bg(rgb(match &op {
            Button::Share(_) => 0x27604c,
            Button::Revoke(_) | Button::Reset => 0x882c50,
            _ => 0x343c4e,
        }))
        .hover(|d| d.bg(chrome(0x536079)))
        .child(label)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.thumbnail_op(op.clone(), w, cx) {
                d.api.thumbnails.notice = e.to_string();
            }
            cx.notify();
        }))
}
impl Desk {
    pub(in crate::api) fn thumbnail_panel(&self, cx: &Context<Self>) -> Div {
        let t = &self.api.thumbnails;
        let mut content = col()
            .flex_none()
            .gap_2()
            .p_2()
            .rounded_sm()
            .bg(chrome(0x202532))
            .child(
                row()
                    .gap_2()
                    .flex_none()
                    .flex_wrap()
                    .child(format!("Shared thumbnails • {}", t.enabled.len()))
                    .when(
                        t.review.is_none() && t.pending.is_none() && !self.locked,
                        |r| r.child(button(cx, 0, "Review thumbnail", Button::Choose)),
                    )
                    .when(t.pending.is_some(), |r| {
                        r.child("Preparing preview…")
                            .child(button(cx, 0, "Cancel", Button::Cancel))
                    })
                    .when(!t.enabled.is_empty(), |r| {
                        r.child(button(cx, 0, "Revoke all thumbnails", Button::Reset))
                    }),
            );
        if !t.notice.is_empty() {
            content = content.child(div().text_color(chrome(0xffbbdb)).child(t.notice.clone()));
        }
        if let Some(review) = &t.review {
            let s = &review.snapshot;
            let n = review.current;
            let pages = s.pages.len();
            let label = match s.kind {
                Kind::Pdf => "Share all pages",
                Kind::Video => "Share poster",
                Kind::Image => "Share thumbnail",
            };
            content=content.child(
                row().w_full().flex_none().gap_3()
                    .child(img(review.previews[n].clone()).w(px(220.)).h(px(152.)).object_fit(ObjectFit::Contain))
                    .child(col().flex_1().min_w_0().gap_2()
                        .child(div().truncate().child(s.path.display().to_string()))
                        .child("Every authenticated client can save a copy of the file name and these previews until revoked. This does not allow playback.")
                        .child(row().gap_2().flex_none().flex_wrap()
                            .when(n>0,|r|r.child(button(cx,0,"Previous page",Button::Back)))
                            .when(pages>1,|r|r.child(format!("Page {} of {pages}",n+1)))
                            .when(n+1<pages,|r|r.child(button(cx,0,"Next page",Button::Next)))
                            .when(!self.locked,|r|r.child(button(cx,0,label,Button::Share(s.key.clone()))))
                            .child(button(cx,0,"Cancel",Button::Cancel)))
                    ));
        }
        content.children(t.enabled.iter().enumerate().map(|(i, s)| {
            let kind = match s.kind {
                Kind::Pdf => format!("PDF • {} pages", s.pages.len()),
                Kind::Video => "Video poster".into(),
                Kind::Image => "Image".into(),
            };
            row()
                .w_full()
                .gap_2()
                .flex_none()
                .child(div().flex_1().min_w_0().truncate().child(s.name.clone()))
                .child(kind)
                .child(button(
                    cx,
                    i,
                    "Revoke thumbnail",
                    Button::Revoke(s.key.clone()),
                ))
        }))
    }

    pub(super) fn thumbnail_op(
        &mut self,
        op: Button,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.page == "API" && self.api_running(),
            "Start the local API"
        );
        let t = &mut self.api.thumbnails;
        t.notice.clear();
        match op {
            Button::Reset => {
                t.enabled.clear();
                t.clear_review(w);
                t.notice = "All thumbnail permissions revoked".into();
            }
            Button::Revoke(key) => t.revoke(&key),
            Button::Cancel => t.clear_review(w),
            Button::Back | Button::Next => {
                let r = t.review.as_mut().context("Review changed")?;
                r.current = if matches!(op, Button::Back) {
                    r.current.saturating_sub(1)
                } else {
                    (r.current + 1).min(r.previews.len() - 1)
                };
            }
            Button::Share(key) => {
                ensure!(!self.locked, "Unlock the desk first");
                t.share(&key, w)?;
            }
            Button::Choose => {
                ensure!(
                    !self.locked && t.pending.is_none() && t.review.is_none(),
                    "Unlock the desk and finish the current review first"
                );
                ensure!(t.enabled.len() < MAX_ITEMS, "Revoke a thumbnail first");
                let token = Arc::new(AtomicBool::new(false));
                t.pending = Some(token.clone());
                let prompt = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Preview image, video or PDF".into()),
                });
                cx.spawn_in(w, async move |this, cx| {
                    let answer = prompt.await;
                    let _ = this.update_in(cx, |d, w, cx| {
                        let state = &mut d.api.thumbnails;
                        if !state
                            .pending
                            .as_ref()
                            .is_some_and(|p| Arc::ptr_eq(p, &token))
                        {
                            return;
                        }
                        state.pending = None;
                        match answer {
                            Ok(Ok(Some(paths)))
                                if paths.len() == 1 && d.page == "API" && !d.locked =>
                            {
                                d.prepare_thumbnail(paths.into_iter().next().unwrap(), w, cx);
                            }
                            Ok(Err(_)) | Err(_) => {
                                state.notice = "Unable to open the native file picker".into()
                            }
                            _ => {}
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        Ok(())
    }
    pub(super) fn prepare_thumbnail(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = &mut self.api.thumbnails;
        let token = Arc::new(AtomicBool::new(false));
        t.pending = Some(token.clone());
        let budget = prepare::Budget {
            stop: token.clone(),
            deadline: Instant::now() + REVIEW_TIME,
        };
        let work = cx.background_executor().spawn(async move {
            std::panic::catch_unwind(|| prepare::load(path, budget))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("The file could not be decoded")))
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |d, _, cx| {
                let allowed = d.page == "API" && d.thumbnails_available();
                let t = &mut d.api.thumbnails;
                if !t.pending.as_ref().is_some_and(|p| Arc::ptr_eq(p, &token)) {
                    return;
                }
                t.pending = None;
                if allowed {
                    match result.and_then(|review| {
                        t.check_capacity(&review.snapshot)?;
                        Ok(review)
                    }) {
                        Ok(review) => {
                            t.review = Some(review);
                            t.notice.clear();
                        }
                        Err(e) => t.notice = format!("Cannot prepare thumbnail • {e}"),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
