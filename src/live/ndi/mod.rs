//! No registered commands, project data or stored settings can start discovery
//! or reception. Operator consent is scoped to this panel and a short-lived scan.
use super::*;
use freeshow_media::broadcast::receive::{Receiver as Stream, Scan, Source};

#[derive(Default)]
pub(super) struct Input {
    state: State,
    sources: Vec<Source>,
    selected: usize,
    pub(super) stream: Option<Stream>,
}
#[derive(Default)]
enum State {
    #[default]
    Closed,
    Consent,
    Scanning(Scan),
    List,
    Review,
    Receiving,
    Lost,
}
impl Input {
    pub(super) fn visible(&self) -> bool {
        !matches!(self.state, State::Closed)
    }
    pub(super) fn active(&self) -> bool {
        self.stream.is_some()
    }
    pub(super) fn lost(&mut self) {
        *self = Self {
            state: State::Lost,
            ..Default::default()
        };
    }
    pub(super) fn discard_preview(&self) -> Result<()> {
        self.stream
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("NDI preview ended"))?
            .discard_preview()
    }
    pub(super) fn selected(&self) -> Option<&Source> {
        self.sources.get(self.selected)
    }
}

#[derive(Debug, Copy, Clone)]
enum Action {
    Open,
    Scan,
    Review(usize),
    Back,
    Preview,
}
fn control(cx: &Context<Desk>, label: &'static str, action: Action) -> Stateful<Div> {
    row()
        .h(px(30.))
        .flex_none()
        .px_2()
        .rounded_sm()
        .id(SharedString::from(format!("ndi-in-{action:?}")))
        .cursor_pointer()
        .bg(crate::theme::chrome(0x353b4a))
        .hover(|s| s.bg(crate::theme::chrome(0x535a6b)))
        .child(label)
        .on_click(cx.listener(move |desk, _, w, cx| {
            w.focus(&desk.focus);
            if let Err(e) = desk.ndi_input(action) {
                desk.live.message = e.to_string();
            }
            cx.notify();
        }))
}
pub(super) fn open(cx: &Context<Desk>) -> Stateful<Div> {
    control(cx, "NDI® input…", Action::Open)
}
impl Desk {
    fn ndi_input(&mut self, action: Action) -> Result<()> {
        let l = &mut self.live;
        ensure!(
            !self.locked && self.page == "Camera",
            "Unlock and open Sources and preview first"
        );
        ensure!(
            l.scan.is_none() && l.mode == Mode::Idle,
            "Stop the current video source first"
        );
        l.message.clear();
        let n = &mut l.ndi;
        match (&n.state, action) {
            (State::Closed | State::List | State::Lost, Action::Open) => {
                l.devices.clear();
                l.selected = 0;
                l.kind = Kind::Camera;
                *n = Input {
                    state: State::Consent,
                    ..Default::default()
                };
            }
            (State::Consent, Action::Scan) => {
                n.state = State::Lost;
                n.state = State::Scanning(Scan::start()?);
            }
            (State::List, Action::Review(i)) => {
                ensure!(
                    n.sources.get(i).is_some_and(|s| !s.expired()),
                    "Scan again to refresh the sources"
                );
                n.selected = i;
                n.state = State::Review;
            }
            (State::Review, Action::Back) => n.state = State::List,
            (State::Review, Action::Preview) => {
                n.state = State::List;
                let source = n
                    .selected()
                    .ok_or_else(|| anyhow::anyhow!("Choose a source first"))?;
                n.stream = Some(Stream::open(source)?);
                n.state = State::Receiving;
                l.preview_started();
                l.message = "Waiting for a video frame…".into();
            }
            _ => anyhow::bail!("Review the network source before starting"),
        }
        Ok(())
    }

    pub(super) fn poll_ndi_scan(&mut self, cx: &mut Context<Self>) {
        let l = &mut self.live;
        if !l.ndi.visible() {
            return;
        }
        if (self.page != "Camera" || self.locked) && !l.on_air() {
            l.stop();
            cx.notify();
            return;
        }
        if let State::Scanning(scan) = &mut l.ndi.state
            && let Some(result) = scan.poll()
        {
            match result {
                Ok(list) => {
                    if list.is_empty() {
                        l.message =
                            "No eligible network sources found. Check the NDI Runtime settings."
                                .into();
                    }
                    l.ndi.sources = list;
                    l.ndi.state = State::List;
                }
                Err(e) => {
                    l.ndi.lost();
                    l.message = e.to_string();
                }
            }
            cx.notify();
        }
    }

    pub(super) fn ndi_panel(&self, main: Div, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let l = &self.live;
        let n = &l.ndi;
        let state = match n.state {
            State::Closed | State::Consent => "Off",
            State::Scanning(_) => "Scanning…",
            State::List => "Choose a source",
            State::Review => "Review network source",
            State::Receiving if l.on_air() => "Live background",
            State::Receiving if l.mode == Mode::Pending => "Taking live…",
            State::Receiving => "Private preview",
            State::Lost => "Stopped",
        };
        let mut actions = row()
            .gap_2()
            .flex_none()
            .flex_wrap()
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(crate::theme::chrome(0xff54b0))
                    .child("NDI® input"),
            )
            .child(
                div()
                    .text_color(rgb(if l.on_air() { 0xff6878 } else { 0x99e5d2 }))
                    .child(state),
            )
            .child(l.resolution.clone())
            .when(l.dropped > 0, |d| d.child(format!("{} dropped", l.dropped)));
        if n.active() {
            actions = actions.child(button(cx, "Stop NDI", Button::Stop).bg(rgb(0x9c2542)));
            if l.mode == Mode::Preview && l.preview.is_some() && !self.locked {
                actions = actions.child(
                    button(cx, "Take live", Button::Take).bg(crate::theme::chrome(0xc60876)),
                );
            }
        } else {
            actions = actions.child(button(cx, "Cancel", Button::Stop));
            if matches!(n.state, State::List | State::Lost) {
                actions = actions.child(control(cx, "Scan again…", Action::Open));
            }
        }
        let mut panel =
            col()
                .size_full()
                .gap_3()
                .p_4()
                .child(actions)
                .when(!l.message.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_color(rgb(0xffcb78))
                            .child(l.message.clone()),
                    )
                });
        let mut body = col()
            .id("ndi-input-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_2();
        match n.state {
            State::Consent => {
                const SCAN: &str = "Scan a trusted network only. Discovery advertises this computer to other devices and uses your installed NDI Runtime settings. No video opens during the scan.";
                const FILTER: &str =
                    "Only other computers with private or link-local IP addresses can be selected.";
                body = body
                    .child(SCAN)
                    .child(FILTER)
                    .child(
                        row()
                            .flex_none()
                            .child(control(cx, "Scan network", Action::Scan)),
                    );
            }
            State::List => {
                for (i, s) in n.sources.iter().enumerate() {
                    body = body.child(
                        row()
                            .flex_none()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(s.name().to_owned()),
                            )
                            .child(s.address().to_string())
                            .child(control(cx, "Review…", Action::Review(i))),
                    );
                }
            }
            State::Review | State::Receiving => {
                if let Some(s) = n.selected() {
                    body = body
                        .child(
                            div()
                                .flex_none()
                                .font_weight(FontWeight::BOLD)
                                .child(s.name().to_owned()),
                        )
                        .child(div().flex_none().child(s.address().to_string()));
                }
                if matches!(n.state, State::Review) {
                    const REVIEW: &str = "Only connect to a trusted sender. Check the advertised name and address with its operator. The sender will see this receiver. Preview receives video only.";
                    const TAKE: &str = "Take live replaces your background. The feed will also appear in any active audience broadcasts.";
                    body = body.child(REVIEW).child(TAKE).child(
                        row()
                            .gap_2()
                            .flex_wrap()
                            .flex_none()
                            .child(control(cx, "Back", Action::Back))
                            .child(
                                control(cx, "Connect and preview", Action::Preview)
                                    .bg(rgb(0x245652)),
                            ),
                    );
                } else {
                    let size = (width - 42.)
                        .min((height - 260.) * 16. / 9.)
                        .clamp(200., 960.);
                    let frame = if l.on_air() && !l.routed() {
                        &self.screen.motion
                    } else {
                        l.panel_frame()
                    };
                    let view = row()
                        .w(px(size))
                        .h(px(size * 9. / 16.))
                        .flex_none()
                        .justify_center()
                        .bg(rgb(0x0e0f14));
                    const HELP: &str = "Leaving closes a private preview. A live feed stays on until stopped, replaced or disconnected.";
                    let view = if let Some(image) = frame {
                        view.child(
                            img(image.clone())
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        )
                    } else {
                        view.child("Starting preview…")
                    };
                    body = body.child(view).child(self.source_controls(cx)).child(HELP);
                }
            }
            _ => {}
        }
        panel = panel.child(body).child(crate::broadcast::credit(cx));
        main.child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::{Live, State};
    #[test]
    fn network_consent_cannot_be_taken_live_and_stop_cancels_it() {
        let mut l = Live::default();
        assert!(!l.ndi.visible() && !l.running());
        l.ndi.state = State::Consent;
        assert!(l.ndi.visible() && !l.ndi.active() && !l.running());
        assert!(l.ndi.discard_preview().is_err());
        l.stop();
        assert!(!l.ndi.visible() && !l.ndi.active());
        l.ndi.lost();
        assert!(!l.running() && !l.ndi.active() && l.ndi.selected().is_none());
    }
}
