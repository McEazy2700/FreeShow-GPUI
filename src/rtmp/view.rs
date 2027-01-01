use super::*;
use zeroize::Zeroizing;
#[derive(Clone, Copy, Debug)]
enum Action {
    Protocol(Protocol),
    Choose(usize),
    Rate(u32),
    Bitrate(u32),
    Microphone,
    Review,
    Cancel,
    Start,
    Stop,
    Allow,
    Revoke,
}
fn key(cx: &Context<Desk>, label: impl Into<SharedString>, action: Action) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("rtmp-{action:?}")))
        .flex_none()
        .px_2()
        .h(px(30.))
        .rounded_sm()
        .bg(theme::chrome(
            if matches!(action, Action::Stop | Action::Start) {
                0xa02a4b
            } else {
                0x3c445a
            },
        ))
        .cursor_pointer()
        .hover(|s| s.bg(theme::hover(false)))
        .child(label.into())
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.rtmp_action(action, w, cx) {
                d.rtmp.message = e.to_string();
            }
            cx.notify();
        }))
}
fn choices() -> Div {
    row().gap_2().flex_wrap().flex_none()
}
impl Desk {
    fn rtmp_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.rtmp.grant = None;
        if matches!(action, Action::Stop) {
            self.rtmp.stop();
            return Ok(());
        }
        ensure!(
            self.page == "RTMP" && !self.locked,
            "Unlock and open the streaming panel"
        );
        if matches!(action, Action::Allow) {
            ensure!(
                self.rtmp.source().is_some()
                    && self.rtmp.session.as_ref().is_none_or(|s| !s.stopping),
                "Review a stream first"
            );
            self.rtmp.grant = Some(Grant::new(
                self.recording_generation()
                    .context("Enable the API first")?,
                self.rtmp.session.is_none(),
            ));
            return Ok(());
        }
        if matches!(action, Action::Revoke) {
            return Ok(());
        }
        ensure!(self.rtmp.session.is_none(), "Stop streaming first");
        self.rtmp.message.clear();
        if matches!(action, Action::Start) {
            return self.start_rtmp(cx);
        }
        let index = self.rtmp.index;
        let window = self.record_target(index, cx);
        let p = &mut self.rtmp;
        p.review = None;
        match action {
            Action::Protocol(next) => {
                if next != p.protocol {
                    p.server = next.endpoint(w, cx);
                    p.key = secret(w, cx);
                    p.protocol = next;
                }
            }
            Action::Choose(i) => p.index = i,
            Action::Rate(fps) => p.fps = fps,
            Action::Bitrate(bps) => p.bitrate = bps,
            Action::Microphone => {
                if p.mic.take().is_none() {
                    p.mic = Some(
                        self.microphone
                            .mp4_input()
                            .context("Start and unmute a 44.1 or 48 kHz microphone first")?,
                    )
                }
            }
            Action::Cancel => {
                p.clear();
                if p.protocol == Protocol::Whip {
                    p.server = p.protocol.endpoint(w, cx);
                }
                p.key = secret(w, cx);
            }
            Action::Review => {
                ensure!(cfg!(windows), "Windows audience output required");
                let window = window.context("Open the selected audience output")?;
                ensure!(
                    p.mic.is_none() || p.mic == self.microphone.mp4_input(),
                    "Select the microphone again"
                );
                let source = Source {
                    protocol: p.protocol,
                    index,
                    title: self.displays.title(index),
                    size: Source::review_size(window, cx)?,
                    window,
                    fps: p.fps,
                    bitrate: p.bitrate,
                    mic: p.mic.clone(),
                };
                let pass = Zeroizing::new(value(&p.key, cx));
                let endpoint = Zeroizing::new(value(&p.server, cx));
                let target = Target::parse(p.protocol, &endpoint, &pass)?;
                if p.protocol == Protocol::Whip {
                    p.server = p.protocol.endpoint(w, cx);
                }
                p.key = secret(w, cx);
                p.review = Some(Review { source, target });
            }
            _ => {}
        }
        Ok(())
    }
    pub(crate) fn rtmp_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        let Some(session) = &self.rtmp.session else {
            return head;
        };
        head.child(key(
            cx,
            format!(
                "{}{} • Stop",
                session.source.protocol.name(),
                if session.sent == 0 { "" } else { " LIVE" }
            ),
            Action::Stop,
        ))
    }
    pub(crate) fn rtmp_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let p = &self.rtmp;
        let mut body = col()
            .id("rtmp-page")
            .size_full()
            .overflow_y_scroll()
            .gap_3()
            .p_4()
            .text_sm()
            .child(
                choices()
                    .child(div().font_weight(FontWeight::BOLD).child("Audience stream"))
                    .child(ui::button(cx, "", "Microphone", Page("Microphone"))),
            )
            .child(div().text_color(rgb(0xffdd88)).child(p.message.clone()));
        if let Some(s) = &p.session {
            let label = if s.stopping {
                "Disconnecting…".into()
            } else if s.sent == 0 {
                "Connecting…".into()
            } else {
                format!(
                    "Live • {} s • {} frames",
                    s.sent / u64::from(s.source.fps),
                    s.sent
                )
            };
            body = body
                .child(label)
                .child(format!("{} → {}", s.source.title, s.server))
                .child(choices().child(key(cx, "Stop stream", Action::Stop)));
        } else if let Some(r) = &p.review {
            let s = &r.source;
            let server = r.target.server();
            body=body.child(format!("{} • {} → {server}",s.protocol.name(),s.title))
              .child(format!("H.264 • {}×{} • {} fps • {} Mb/s • {}",s.size[0]&!1,s.size[1]&!1,s.fps,s.bitrate/1_000_000,s.mic.as_ref().map_or_else(||"Video only".into(),|m|if s.protocol==Protocol::Whip{format!("Live microphone • {} Hz • Stereo Opus",m.rate())}else{m.label()})))
              .when(server.starts_with("rtmp://")||server.starts_with("http://"),|b|b.child(div().text_color(rgb(0xffbb70)).child("Unencrypted. Anyone monitoring the network can read credentials.")))
              .child("All future content on this audience output will be sent, including cameras and shared screens. Check the destination and permissions before going live.")
              .child(choices().child(key(cx,"Cancel",Action::Cancel)).child(key(cx,"Start stream",Action::Start)));
        } else {
            let mut outputs = choices();
            for i in 0..self.outputs.len() {
                if self.record_target(i, cx).is_some() {
                    outputs = outputs.child(
                        key(cx, self.displays.title(i), Action::Choose(i))
                            .when(i == p.index, |b| b.bg(rgb(0x8d3262))),
                    );
                }
            }
            if self.outputs[0].is_none() {
                outputs = outputs.child(ui::button(
                    cx,
                    "play",
                    "Open audience output",
                    ToggleOutput(false),
                ))
            }
            let whip = p.protocol == Protocol::Whip;
            return main.child(body.child(choices().children([Protocol::Rtmp,Protocol::Whip].map(|protocol|
                key(cx,protocol.name(),Action::Protocol(protocol)).when(protocol==p.protocol,|b|b.bg(rgb(0x8d3262))))))
                .child("Choose an open audience output. Resizing or closing the window ends the stream.").child(outputs)
                .child(choices().children([15,25,30].map(|n|key(cx,format!("{n} fps"),Action::Rate(n)).when(p.fps==n,|b|b.bg(rgb(0x8d3262))))))
                .child(choices().children([2,4,6,8].map(|n|key(cx,format!("{n} Mb/s"),Action::Bitrate(n*1_000_000)).when(p.bitrate==n*1_000_000,|b|b.bg(rgb(0x8d3262))))))
                .child(choices().child(key(cx,if p.mic.is_some(){"Remove microphone"}else{"Include live microphone"},Action::Microphone)))
                .child(if whip{"WHIP endpoint • HTTPS or trusted local IP. The server will receive a local ICE address."}else{"Server URL with application path • RTMPS or a trusted local IP"}).child(Input::new(&p.server))
                .child(if whip{"Optional bearer token • session only"}else{"Stream key • session only"}).child(Input::new(&p.key))
                .child(choices().child(key(cx,"Review stream",Action::Review)).child(key(cx,"Clear key",Action::Cancel))));
        }
        main.child(body.when(self.api_running(), |b| {
            b.child(choices().child(if p.grant.is_some() {
                key(cx, "Revoke permission", Action::Revoke)
            } else {
                key(
                    cx,
                    if p.session.is_none() {
                        "Allow API start once • 30s"
                    } else {
                        "Allow API stop once • 30s"
                    },
                    Action::Allow,
                )
            }))
        }))
    }
}
