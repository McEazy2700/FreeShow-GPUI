use super::*;
fn line() -> Div {
    row().flex_none().flex_wrap().gap_2()
}
fn key(cx: &Context<Desk>, label: &'static str, action: Action) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("mic-{action:?}-{label}")))
        .flex_none()
        .h(px(30.))
        .px_2()
        .bg(crate::theme::chrome(0x353b4a))
        .rounded_sm()
        .cursor_pointer()
        .hover(|d| d.bg(crate::theme::chrome(0x535a6b)))
        .child(crate::locale::tr(label))
        .on_click(cx.listener(move |desk, _, w, cx| {
            w.focus(&desk.focus);
            let result = if matches!(action, Action::Choose) {
                desk.choose_recording(cx)
            } else if let Action::Allow(start) = action {
                if let Some(generation) = desk
                    .recording_generation()
                    .filter(|_| desk.page == "Microphone")
                {
                    desk.microphone.grant_input(start, generation)
                } else {
                    Err(anyhow::anyhow!("Open Microphone and enable the local API"))
                }
            } else {
                desk.microphone
                    .act(action, desk.locked, desk.page == "Microphone")
            };
            if let Err(e) = result {
                desk.microphone.message = e.to_string();
            } else if matches!(
                action,
                Action::DisableVisuals | Action::Pause | Action::Mute | Action::Stop
            ) {
                desk.tick_visualizers(cx);
            }
            cx.notify();
        }))
}
fn title(text: &'static str) -> Div {
    div()
        .flex_none()
        .font_weight(FontWeight::BOLD)
        .text_color(crate::theme::chrome(0xff54b0))
        .child(text)
}
fn meter(label: &'static str, peak: u32) -> Div {
    let db = 20. * ((peak.max(1) as f32) / 32768.).log10();
    let fraction = ((db + 60.) / 60.).clamp(0., 1.);
    let color = if db >= -1. {
        0xff586e
    } else if db >= -9. {
        0xf5bc5d
    } else {
        0x56d4ad
    };
    row()
        .flex_none()
        .gap_2()
        .child(div().w(px(42.)).child(label))
        .child(
            div()
                .flex_1()
                .max_w(px(520.))
                .h(px(10.))
                .bg(rgb(0x171821))
                .rounded_sm()
                .child(
                    div()
                        .h_full()
                        .w(relative(fraction))
                        .bg(rgb(color))
                        .rounded_sm(),
                ),
        )
        .child(if peak == 0 {
            "−∞ dBFS".to_owned()
        } else {
            format!("{db:.1} dBFS")
        })
}
const MONITOR: &str = "Use headphones only. Loudspeakers can cause sudden feedback and hearing damage. Verify the selected device and turn the volume down before starting.";
const CONTINUE: &str = "The microphone stays active across pages. Use Stop in the header to close the input and finish any recording. Mute writes silence. Pause excludes time from the file.";
impl Desk {
    pub(crate) fn microphone_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        let m = &self.microphone;
        let Some(s) = &m.session else { return head };
        let state = s.control.state.load(Acquire);
        let label = if s.control.stop.load(Acquire) {
            "Mic stopping…"
        } else if state & PAUSE != 0 {
            "Mic paused • Stop"
        } else if state & MUTE != 0 {
            "Mic muted • Stop"
        } else if s.control.spectrum.enabled() && m.path.is_some() {
            "MIC REC + Visuals • Stop"
        } else if s.control.spectrum.enabled() {
            "Mic + Visuals • Stop"
        } else if m.path.is_some() {
            "MIC REC • Stop"
        } else if s.control.monitor.load(Acquire) {
            "Mic monitor • Stop"
        } else {
            "Mic on • Stop"
        };
        head.child(
            key(cx, label, Action::Stop)
                .h_full()
                .ml_2()
                .bg(rgb(0x9c2542))
                .font_weight(FontWeight::BOLD),
        )
    }
    fn input_permissions(&self, start: bool, cx: &Context<Self>) -> Div {
        let m = &self.microphone;
        let mut body = col().flex_none().gap_1();
        if self.recording_generation().is_none() {
            return body;
        }
        if start && m.headphones.is_some() {
            return body.child("Turn off headphone monitoring to allow a local API start.");
        }
        if m.grant.is_some() {
            return body.child(
                line()
                    .child(key(cx, "Revoke API permission", Action::Revoke))
                    .child(div().text_color(rgb(0xffcf88)).child(if start {
                        "API start allowed once • Leave this page to revoke"
                    } else {
                        "API stop allowed once • Leave this page to revoke"
                    })),
            );
        }
        let explanation = match (start, m.path.is_some()) {
            (true, false) => "Open this microphone for metering only",
            (true, true) => "Open this microphone and record to the reviewed WAV file",
            (false, false) => "Stop this microphone, including its audio feed to any MP4",
            (false, true) => "Stop this microphone, end any MP4 audio feed and save the WAV file",
        };
        body=body.child(format!("{explanation} • Any authenticated local client can trigger this once within 30 seconds. Input ID is main."));
        body.child(line().child(key(
            cx,
            if start {
                "Allow API start once"
            } else {
                "Allow API stop once"
            },
            Action::Allow(start),
        )))
    }
    pub(crate) fn microphone_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let m = &self.microphone;
        let mut panel = col()
            .size_full()
            .id("microphone-panel")
            .overflow_y_scroll()
            .gap_3()
            .p_4()
            .child(line().child(title("Microphone")).child(ui::button(
                cx,
                "back",
                "Back",
                Cmd::Page("Show"),
            )))
            .when(!m.message.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_color(rgb(0xffcb78))
                        .child(m.message.clone()),
                )
            });
        if let Some(session) = &m.session {
            let c = &session.control;
            let state = c.state.load(Acquire);
            let rate = c.rate.load(Acquire);
            let channels = c.channels.load(Acquire);
            let time = elapsed(c.total.load(Acquire), rate);
            let status = if c.stop.load(Acquire) {
                "Stopping…"
            } else if !c.running.load(Acquire) {
                "Opening microphone…"
            } else if state & PAUSE != 0 {
                "Paused"
            } else if state & MUTE != 0 {
                "Muted"
            } else if m.path.is_some() {
                "Recording"
            } else {
                "Listening"
            };
            let controls = line()
                .child(key(cx, "Stop", Action::Stop).bg(rgb(0x9c2542)))
                .child(key(
                    cx,
                    if state & PAUSE != 0 {
                        "Resume"
                    } else {
                        "Pause"
                    },
                    Action::Pause,
                ))
                .child(key(
                    cx,
                    if state & MUTE != 0 { "Unmute" } else { "Mute" },
                    Action::Mute,
                ));
            panel = panel
                .child(
                    line()
                        .child(title(status))
                        .child(time)
                        .child(format!("{rate} Hz • {channels} ch")),
                )
                .child(controls);
            if let Some(input) = m.devices.inputs.get(m.input) {
                panel = panel.child(input.name.clone());
            }
            if let Some(path) = &m.path {
                panel = panel.child(path.display().to_string());
            }
            if c.running.load(Acquire) && !c.stop.load(Acquire) && !c.input_failed.load(Acquire) {
                panel = panel.child(self.input_permissions(false, cx));
            }
            if c.monitor.load(Acquire) {
                if let Some(out) = m.headphones.and_then(|i| m.devices.outputs.get(i)) {
                    panel = panel.child(
                        line()
                            .child(key(cx, "Monitor off", Action::Disable))
                            .child(format!("Headphones • {}", out.name)),
                    );
                }
            } else if c.monitor_failed.load(Acquire) {
                panel = panel.child("Headphones disconnected. Monitoring stopped.");
            }
            panel = panel
                .child(
                    line()
                        .child("Input gain")
                        .child(key(cx, "−10%", Action::Gain(-10)))
                        .child(format!("{}%", m.gain))
                        .child(key(cx, "+10%", Action::Gain(10))),
                )
                .child(meter(if channels > 1 { "Left" } else { "Mono" }, m.peak[0]));
            if channels > 1 {
                panel = panel.child(meter("Right", m.peak[1]));
            }
            if c.spectrum.enabled() {
                let label = if m.visual_active() {
                    "Slide visualizers active"
                } else {
                    "Slide visualizers paused"
                };
                panel = panel.child(line().child(title(label)).child(key(
                    cx,
                    "Visualizers off",
                    Action::DisableVisuals,
                )));
            } else if m.review_visuals {
                const PERMISSION: &str = "All visualizer items can respond to this microphone, including on audience outputs and broadcasts. Only frequency levels drive the graphics. This applies until switched off or the microphone stops.";
                panel = panel
                    .child(div().text_color(rgb(0xffcb78)).child(PERMISSION))
                    .child(
                        line()
                            .child(key(cx, "Cancel", Action::CancelVisuals))
                            .child(
                                key(cx, "Enable slide visualizers", Action::ConfirmVisuals)
                                    .bg(rgb(0x245652)),
                            ),
                    );
            } else if !self.locked && state & (MUTE | PAUSE) == 0 && c.running.load(Acquire) {
                panel = panel.child(line().child(key(
                    cx,
                    "Drive slide visualizers…",
                    Action::ReviewVisuals,
                )));
            }
            let lost = c.lost.load(Acquire);
            let clipped = c.clipped.load(Acquire);
            let skips = c.monitor_skips.load(Acquire);
            panel=panel.child(div().text_color(rgb(if lost>0 || clipped>0{0xffaf74}else{0xc1c5d2}))
                .child(format!("{clipped} clipped samples • {lost} recording frames lost • {skips} monitor frames skipped")))
                .child(CONTINUE);
        } else if self.locked {
            panel = panel.child("Unlock to start a microphone.");
        } else if m.scan.is_some() {
            panel = panel.child("Scanning audio devices…");
        } else if m.dialog.is_some() {
            panel = panel.child("Choose a new local WAV filename…");
        } else if let Some(review) = &m.review {
            panel = panel
                .child(title("Review input"))
                .child(review.input.name.clone());
            if let Some(path) = &review.path {
                panel = panel
                    .child(title("Record to WAV"))
                    .child(path.display().to_string());
            } else {
                panel = panel.child("Recording off");
            }
            if let Some(out) = &review.output {
                panel = panel
                    .child(title("Headphone monitoring"))
                    .child(out.name.clone())
                    .child(div().text_color(rgb(0xffcb78)).child(MONITOR));
            } else {
                panel = panel.child("Monitoring off");
            }
            let label = match (review.path.is_some(), review.output.is_some()) {
                (true, true) => "Record and monitor",
                (true, false) => "Start recording",
                (false, true) => "Start monitoring",
                (false, false) => "Start meters",
            };
            panel = panel
                .child(CONTINUE)
                .child(
                    line()
                        .child(key(cx, "Cancel", Action::Cancel))
                        .child(key(cx, label, Action::Start).bg(rgb(0x9c2542))),
                )
                .child(self.input_permissions(true, cx));
        } else {
            panel = panel.child(line().child(key(cx, "Scan audio devices", Action::Scan)));
            if let Some(input) = m.devices.inputs.get(m.input) {
                panel = panel
                    .child(title("Audio input"))
                    .child(
                        line()
                            .child(input.name.clone())
                            .when(m.devices.inputs.len() > 1, |d| {
                                d.child(key(cx, "Next input", Action::Input))
                            }),
                    )
                    .child(title("WAV recording"));
                let mut files = line().child(key(cx, "Choose new WAV…", Action::Choose));
                if let Some(path) = &m.path {
                    files = files
                        .child(key(cx, "Recording off", Action::Clear))
                        .child(path.display().to_string());
                } else {
                    files = files.child("Off");
                }
                panel = panel.child(files).child(title("Headphone monitoring"));
                let mut output = line();
                if let Some(out) = m.headphones.and_then(|i| m.devices.outputs.get(i)) {
                    output = output
                        .child(key(cx, "Monitor off", Action::Off))
                        .child(out.name.clone());
                } else {
                    output = output.child("Off");
                }
                if !m.devices.outputs.is_empty() {
                    output = output.child(key(
                        cx,
                        if m.headphones.is_some() {
                            "Next output"
                        } else {
                            "Choose headphones…"
                        },
                        Action::NextOutput,
                    ));
                }
                panel = panel.child(output).child(line().child(
                    key(cx, "Review and start…", Action::Review).bg(crate::theme::chrome(0xc60876)),
                ));
            }
            panel=panel.child("Scan and select one input. FreeShow captures mono or the first two channels at the device sample rate. Optional monitoring requires headphones at the same rate.");
        }
        main.child(panel)
    }
}
