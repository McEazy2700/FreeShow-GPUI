//! Operator-owned, volatile sharing. A confirmation names one GPUI window
//! and one exact request. Neither projects nor remote commands can arm it.
use super::*;
use freeshow_media::broadcast::{Request, Session, Status};

type Audience = WindowHandle<Output>;

#[derive(Clone, PartialEq)]
struct Review<T> {
    window: T,
    request: Request,
}
fn confirm<T: PartialEq>(
    review: &mut Option<Review<T>>,
    current: &Review<T>,
    allowed: bool,
) -> Result<()> {
    let consumed = review.take();
    ensure!(
        allowed && consumed.as_ref() == Some(current),
        "Output or settings changed. Review sharing again."
    );
    Ok(())
}

#[cfg(windows)]
fn start(audience: Audience, request: Request, cx: &mut Context<Desk>) -> Result<Session> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    audience.update(cx, move |output, w, _| -> Result<Session> {
        ensure!(!output.stage, "The stage display is private");
        let handle = HasWindowHandle::window_handle(&*w)
            .map_err(|_| anyhow::anyhow!("Audience window unavailable"))?;
        let RawWindowHandle::Win32(native) = handle.as_raw() else {
            anyhow::bail!("Windows audience window required")
        };
        Session::start(native.hwnd.get(), request)
    })?
}
#[cfg(not(windows))]
fn start(_: Audience, _: Request, _: &mut Context<Desk>) -> Result<Session> {
    anyhow::bail!("Sharing requires Windows x64")
}

pub(super) struct Panel {
    name: Field,
    groups: Field,
    fps: u32,
    review: Option<Review<Audience>>,
    active: Option<(Review<Audience>, Session)>,
    status: Status,
    last_update: Instant,
    message: String,
}
impl Panel {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            name: field("FreeShow NDI - Output", "Source name", 1, w, cx),
            groups: field("", "Optional groups, separated by commas", 1, w, cx),
            fps: 30,
            review: None,
            active: None,
            status: Status::default(),
            last_update: Instant::now(),
            message: String::new(),
        }
    }
    pub(super) fn stop(&mut self) {
        self.review = None;
        if let Some((_, session)) = &mut self.active {
            session.stop();
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Button {
    Rate(u32),
    Review,
    Confirm,
    Cancel,
    Stop,
    Info,
}
fn button(
    cx: &Context<Desk>,
    caption: impl crate::locale::ButtonLabel,
    b: Button,
) -> Stateful<Div> {
    let caption = caption.localized();
    let color = match b {
        Button::Confirm | Button::Stop => 0x992d45,
        Button::Review => 0x913464,
        _ => 0x333a4b,
    };
    row()
        .id(SharedString::from(format!("broadcast-{b:?}")))
        .px_2()
        .h(px(30.))
        .flex_none()
        .rounded_sm()
        .bg(theme::chrome(color))
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover(false)))
        .child(caption)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.broadcast_action(b, cx) {
                d.broadcast.message = e.to_string();
                d.broadcast.review = None;
            }
            cx.notify();
        }))
}
fn line() -> Div {
    row().gap_2().flex_wrap().flex_none()
}
pub(crate) fn credit(cx: &Context<Desk>) -> Div {
    line()
        .text_xs()
        .child("NDI® is a registered trademark of Vizrt NDI AB")
        .child(button(cx, "ndi.video", Button::Info))
}
fn details(r: &Request) -> String {
    format!(
        "{} • {} fps • {}",
        r.name(),
        r.fps(),
        if r.groups().is_empty() {
            "Default discovery group"
        } else {
            r.groups()
        }
    )
}

impl Desk {
    pub(super) fn broadcast_guard(&mut self) {
        if self.page != "Broadcast" || self.locked {
            self.broadcast.review = None;
        }
    }
    pub(super) fn tick_broadcast(&mut self, cx: &mut Context<Self>) {
        let panel = &mut self.broadcast;
        if panel.active.is_none() && panel.review.is_none() {
            return;
        }
        let current = self
            .outputs
            .first()
            .copied()
            .flatten()
            .filter(|h| h.read(cx).is_ok());
        if panel
            .review
            .as_ref()
            .is_some_and(|r| Some(r.window) != current)
        {
            panel.review = None;
            panel.message = "Output closed or replaced. Review again.".into();
            cx.notify();
        }
        let Some((live, session)) = &mut panel.active else {
            return;
        };
        if Some(live.window) != current && !session.stopping() {
            session.stop();
            cx.notify();
        }
        if let Some(result) = session.finished() {
            panel.message = match result {
                Ok(()) => "Video sharing stopped".into(),
                Err(e) => format!("Sharing stopped • {e:#}"),
            };
            self.status = panel.message.clone();
            panel.active = None;
            panel.status = Status::default();
            cx.notify();
        } else if panel.last_update.elapsed() >= Duration::from_millis(500) {
            let state = session.status();
            if self.page == "Broadcast"
                || state.receivers != panel.status.receivers
                || (panel.status.sent == 0 && state.sent > 0)
            {
                cx.notify();
            }
            panel.status = state;
            panel.last_update = Instant::now();
        }
    }
    fn broadcast_action(&mut self, b: Button, cx: &mut Context<Self>) -> Result<()> {
        let p = &mut self.broadcast;
        match b {
            Button::Info => {
                cx.open_url("https://ndi.video/");
                return Ok(());
            }
            Button::Stop => {
                p.stop();
                return Ok(());
            }
            Button::Cancel => {
                p.review = None;
                return Ok(());
            }
            _ => {}
        }
        ensure!(
            self.page == "Broadcast" && !self.locked,
            "Unlock output before sharing"
        );
        ensure!(p.active.is_none(), "Stop current sharing first");
        p.message.clear();
        if let Button::Rate(fps) = b {
            p.review = None;
            p.fps = fps;
            return Ok(());
        }
        let window = self
            .outputs
            .first()
            .copied()
            .flatten()
            .filter(|h| h.read(cx).is_ok_and(|o| !o.stage))
            .ok_or_else(|| anyhow::anyhow!("Open the primary audience output first"))?;
        let current = Review {
            window,
            request: Request::new(&value(&p.name, cx), &value(&p.groups, cx), p.fps)?,
        };
        if matches!(b, Button::Review) {
            p.review = Some(current);
        } else if matches!(b, Button::Confirm) {
            confirm(&mut p.review, &current, !self.locked)?;
            let session = start(window, current.request.clone(), cx)?;
            p.active = Some((current, session));
            p.status = Status::default();
        }
        Ok(())
    }
    pub(crate) fn broadcast_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        let p = &self.broadcast;
        let Some((_, session)) = &p.active else {
            return head;
        };
        let title = if session.stopping() {
            "Stopping share".into()
        } else if p.status.sent == 0 {
            "Starting • Stop".into()
        } else {
            format!("Sharing • {} • Stop", p.status.receivers)
        };
        head.child(
            div()
                .id("share-emergency-stop")
                .h_full()
                .child(button(cx, title, Button::Stop).h_full()),
        )
    }
    pub(crate) fn broadcast_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let p = &self.broadcast;
        let mut body=col().id("broadcast-panel").p_4().size_full().gap_3().overflow_y_scroll().text_sm()
            .child(line().child(ui::button(cx,"back","Settings",Page("Settings")))
                .child(div().font_weight(FontWeight::BOLD).child("NDI® video output")))
            .child("Share the primary audience window on your network. The stream contains opaque video only. Audio, stage notes and the operator window are excluded.")
            .child(credit(cx));
        if !p.message.is_empty() {
            body = body.child(div().text_color(rgb(0xffca8b)).child(p.message.clone()));
        }
        if let Some((live, session)) = &p.active {
            let s = p.status;
            let label = if session.stopping() {
                "Stopping…".to_string()
            } else if s.sent == 0 {
                "Starting capture…".into()
            } else {
                format!(
                    "Live • {} × {} • {} receivers • {} frames sent • {} intervals missed",
                    s.size[0], s.size[1], s.receivers, s.sent, s.skipped
                )
            };
            return main.child(
                body.child(details(&live.request)).child(label).child(
                    line()
                        .child(button(cx, "Stop sharing", Button::Stop))
                        .child(ui::button(cx, "back", "Show", Page("Show"))),
                ),
            );
        }
        if let Some(review) = &p.review {
            return main.child(body
                .child(div().font_weight(FontWeight::BOLD).child(details(&review.request)))
                .child("Anyone with network access to this source may see or record the live audience output, including future slides, shared cameras and screens. Discovery groups do not restrict access. The source can identify this computer.")
                .child("Use a trusted network. Sharing continues when you leave this page. Use Stop in the top bar to end it.")
                .child(line().child(button(cx,"Cancel",Button::Cancel)).child(button(cx,"Share audience video now",Button::Confirm))));
        }
        body=body.child("Requires Windows x64 and an installed NDI 6 Runtime. Use a visible audience window up to 4096 × 2160. Minimizing, closing or resizing the window ends sharing.");
        if self.outputs.first().is_none_or(Option::is_none) {
            body = body.child(line().child(ui::button(
                cx,
                "play",
                "Open audience output",
                ToggleOutput(false),
            )));
        }
        let mut rate = line().child("Frame rate");
        for fps in [15, 25, 30] {
            rate = rate.child(
                button(cx, format!("{fps} fps"), Button::Rate(fps))
                    .when(fps == p.fps, |b| b.bg(theme::chrome(0x882755))),
            );
        }
        main.child(
            body.child("Source name")
                .child(Input::new(&p.name))
                .child("Discovery groups")
                .child(Input::new(&p.groups))
                .child(rate)
                .child(line().child(button(cx, "Review sharing…", Button::Review))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Request, Review, confirm};
    #[test]
    fn confirmation_is_one_use_and_bound_to_one_output_and_configuration() {
        let request = |window, name| Review {
            window,
            request: Request::new(name, "", 30).unwrap(),
        };
        let target = request(1, "Screen");
        let mut review = None;
        assert!(confirm(&mut review, &target, true).is_err());
        for next in [request(2, "Screen"), request(1, "Different")] {
            review = Some(target.clone());
            assert!(confirm(&mut review, &next, true).is_err());
            assert!(review.is_none());
        }
        review = Some(target.clone());
        assert!(confirm(&mut review, &target, false).is_err());
        review = Some(target.clone());
        confirm(&mut review, &target, true).unwrap();
        assert!(confirm(&mut review, &target, true).is_err());
    }
}
