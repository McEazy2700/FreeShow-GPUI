#[path = "access_panel.rs"]
mod access_panel;
use super::*;
use protocol::Output;
const HIGHLIGHT: u32 = 0xba0b75;
const BLOCK: u32 = 0x323846;
fn btn(cx: &Context<Desk>, title: impl crate::locale::ButtonLabel, b: Button) -> Stateful<Div> {
    let title = title.localized();
    row()
        .id(SharedString::from(format!("obs-{b:?}")))
        .h(px(29.))
        .px_2()
        .rounded_sm()
        .bg(crate::theme::chrome(BLOCK))
        .flex_none()
        .cursor_pointer()
        .hover(|s| s.bg(crate::theme::chrome(0x49546b)))
        .child(title)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.obs.action(b.clone(), d.page == "OBS" && !d.locked, w, cx) {
                d.obs.message = e.to_string();
            }
            cx.notify();
        }))
}
fn line() -> Div {
    row().flex_none().flex_wrap().gap_2()
}
fn fill(title: impl Into<SharedString>) -> Div {
    let title = title.into();
    div().flex_1().min_w_0().truncate().child(title)
}
fn note(title: impl Into<SharedString>) -> Div {
    let title = title.into();
    div()
        .text_color(crate::theme::chrome(0xc0c5d4))
        .child(title)
}
fn duration(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60
    )
}
fn output(cx: &Context<Desk>, stream: bool, state: &State, locked: bool) -> Div {
    let value: &Output = if stream {
        &state.stream
    } else {
        &state.recording
    };
    let title = if stream { "Stream" } else { "Recording" };
    let active = value.active == Some(true);
    let status = if value.changing {
        "Updating"
    } else if value.active.is_none() {
        "Waiting"
    } else if value.paused {
        "Paused"
    } else if active {
        "Live"
    } else {
        "Off"
    };
    let action = if stream {
        OutputChange::Stream(!active)
    } else {
        OutputChange::Record(!active)
    };
    let mut strip = line()
        .child(div().w(px(85.)).child(title))
        .child(
            div()
                .text_color(rgb(if active { 0xff596c } else { 0xbfc6d5 }))
                .child(status),
        )
        .child(fill(duration(value.ms)));
    if !locked && action.allowed(state) {
        if !stream && active {
            let pause = OutputChange::Pause(!value.paused);
            strip = strip.child(btn(
                cx,
                if value.paused { "Resume" } else { "Pause" },
                Button::Arm(pause),
            ));
        }
        strip = strip.child(btn(cx, action.label(), Button::Arm(action)));
    }
    strip
}
impl Desk {
    pub(crate) fn obs_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        let Some((live, rec)) = self.obs.indicator() else {
            return head;
        };
        let title = match (live, rec) {
            (true, true) => "OBS • LIVE + REC",
            (true, false) => "OBS • LIVE",
            (false, true) => "OBS • REC",
            _ => "OBS connected",
        };
        self.obs_remote_badge(head, cx).child(
            row()
                .id("obs-badge")
                .h_full()
                .px_2()
                .ml_2()
                .cursor_pointer()
                .bg(rgb(if live || rec { 0x962339 } else { 0x28594d }))
                .child(title)
                .on_click(cx.listener(|d, _, w, cx| d.handle(Page("OBS"), w, cx))),
        )
    }
    pub(crate) fn obs_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let obs = &self.obs;
        let mut body = col()
            .id("obs-studio")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .gap_2()
            .text_sm()
            .child(
                line()
                    .child(
                        div()
                            .text_color(crate::theme::chrome(0xff54b0))
                            .font_weight(FontWeight::BOLD)
                            .child("OBS Studio"),
                    )
                    .child(fill(if obs.state.is_some() {
                        "Connected"
                    } else if obs.client.is_some() {
                        "Connecting…"
                    } else {
                        "WebSocket 5"
                    }))
                    .when(obs.state.is_some(), |d| {
                        d.child(btn(cx, "Refresh", Button::Request(Command::Refresh)))
                    })
                    .when(obs.client.is_some(), |d| {
                        d.child(btn(cx, "Disconnect", Button::Disconnect))
                    }),
            );
        if !obs.message.is_empty() {
            body = body.child(div().text_color(rgb(0xffdd88)).child(obs.message.clone()));
        }
        if obs.client.is_none() {
            return main.child(body.child(note("In OBS, open Tools → WebSocket Server Settings and enable the server. Use Show Connect Info to find the password."))
      .child(note("Server address")).child(Input::new(&obs.address))
      .child(note("Password")).child(Input::new(&obs.password))
      .child(line().child(btn(cx,"Connect",Button::Connect).bg(crate::theme::chrome(HIGHLIGHT)).text_color(crate::theme::accent_text())))
      .child(note("Use 127.0.0.1:4455 for this computer. LAN connections require wss:// with a private IPv4 address and a trusted certificate."))
      .child(note("The password is used for this connection only. Disconnecting leaves OBS outputs running.")));
        }
        let Some(s) = &obs.state else {
            return main.child(body);
        };
        let ask = |title: &'static str, c| btn(cx, title, Button::Request(c));
        body = body
            .child(note(format!(
                "{} • {:.1} fps • CPU {:.1}% • {:.1} MB streamed",
                value(&obs.address, cx),
                s.fps,
                s.cpu,
                s.stream.bytes as f64 / 1_000_000.
            )))
            .child(output(cx, true, s, self.locked))
            .child(output(cx, false, s, self.locked))
            .when(self.locked, |d| {
                d.child(note("Output locked. OBS controls are read-only."))
            });
        if let Some((change, _)) = obs.confirmation.0 {
            body = body.child(
                line()
                    .p_2()
                    .bg(rgb(0x492538))
                    .child(fill(format!("{} in OBS?", change.label())))
                    .child(btn(cx, "Cancel", Button::Cancel))
                    .child(
                        btn(
                            cx,
                            format!("Confirm • {}", change.label()),
                            Button::Confirm(change),
                        )
                        .bg(rgb(0xab234a)),
                    ),
            );
        }
        if !s.note.is_empty() {
            body = body.child(div().text_color(rgb(0xffcd82)).child(s.note.clone()));
        }
        body = body.child(
            line()
                .child(note("Program"))
                .child(fill(s.scene.clone()))
                .when_some(s.studio, |d, on| {
                    d.child(
                        ask(
                            if on {
                                "Studio mode on"
                            } else {
                                "Studio mode off"
                            },
                            Command::Studio(!on),
                        )
                        .when(on, |b| {
                            b.bg(crate::theme::chrome(HIGHLIGHT))
                                .text_color(crate::theme::accent_text())
                        }),
                    )
                }),
        );
        if s.studio == Some(true) {
            body = body.child(
                line()
                    .child(note("Preview"))
                    .child(fill(s.preview.clone()))
                    .child(ask(
                        "Transition to program",
                        Command::Cut(s.preview.clone()),
                    )),
            );
        }
        let mut tabs = line();
        for (tab, label) in [
            (Tab::Scenes, "Scenes"),
            (Tab::Sources, "Sources"),
            (Tab::Audio, "Audio mixer"),
            (Tab::Transitions, "Transitions"),
            (Tab::Access, "Local API"),
        ] {
            tabs = tabs.child(btn(cx, label, Button::Tab(tab)).when(tab == obs.tab, |d| {
                d.bg(crate::theme::chrome(HIGHLIGHT))
                    .text_color(crate::theme::accent_text())
            }));
        }
        body = body.child(tabs);
        match obs.tab {
            Tab::Access => body = self.obs_remote_panel(body, s, cx),
            Tab::Scenes => {
                for (i, scene) in s.scenes.iter().enumerate() {
                    body = body.child(
                        row()
                            .id(("obs-scene", i))
                            .flex_none()
                            .gap_2()
                            .child(fill(scene.clone()).when(scene == &s.scene, |d| {
                                d.text_color(crate::theme::chrome(0xff58b3))
                            }))
                            .when(s.studio == Some(true), |d| {
                                d.child(ask("Preview", Command::Preview(scene.clone())))
                            })
                            .child(ask(
                                if scene == &s.scene {
                                    "On air"
                                } else {
                                    "Program"
                                },
                                Command::Program(scene.clone()),
                            )),
                    );
                }
            }
            Tab::Sources => {
                if s.items.is_empty() {
                    body = body.child(note("No sources in the current scene."));
                }
                for (i, item) in s.items.iter().enumerate() {
                    body = body.child(
                        row()
                            .id(("obs-source", i))
                            .flex_none()
                            .gap_2()
                            .child(fill(item.title.clone()))
                            .child(ask(
                                if item.enabled { "Hide" } else { "Show" },
                                Command::Item {
                                    scene: s.scene.clone(),
                                    id: item.id,
                                    enabled: !item.enabled,
                                },
                            )),
                    );
                }
            }
            Tab::Transitions => {
                for (i, t) in s.transitions.iter().enumerate() {
                    body = body.child(
                        row()
                            .id(("obs-transition", i))
                            .flex_none()
                            .gap_2()
                            .child(fill(t.clone()))
                            .child(
                                ask(
                                    if t == &s.transition {
                                        "Selected"
                                    } else {
                                        "Use"
                                    },
                                    Command::Transition(t.clone()),
                                )
                                .when(t == &s.transition, |d| {
                                    d.bg(crate::theme::chrome(HIGHLIGHT))
                                        .text_color(crate::theme::accent_text())
                                }),
                            ),
                    );
                }
            }
            Tab::Audio => {
                let mut count = 0;
                for (i, input) in s
                    .inputs
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.mute.is_some() || v.db.is_some())
                {
                    count += 1;
                    let mut strip = row()
                        .id(("obs-mix", i))
                        .flex_none()
                        .gap_2()
                        .child(fill(input.title.clone()))
                        .child(
                            div()
                                .w(px(75.))
                                .h(px(6.))
                                .bg(crate::theme::chrome(BLOCK))
                                .child(div().h_full().w(px(input.peak * 75.)).bg(rgb(
                                    if input.peak > 0.93 {
                                        0xffb343
                                    } else {
                                        0x4bda98
                                    },
                                ))),
                        );
                    if let Some(db) = input.db {
                        let volume = |diff: f64| {
                            Command::Volume(input.title.clone(), (db + diff).clamp(-100., 26.))
                        };
                        strip = strip
                            .child(ask("−", volume(-1.)))
                            .child(note(format!("{db:.1} dB")))
                            .child(ask("+", volume(1.)));
                    }
                    if let Some(muted) = input.mute {
                        strip = strip.child(ask(
                            if muted { "Unmute" } else { "Mute" },
                            Command::Mute(input.title.clone(), !muted),
                        ));
                    }
                    body = body.child(strip);
                }
                if count == 0 {
                    body = body.child(note("No audio inputs reported by OBS."));
                }
            }
        }
        main.child(body)
    }
}
