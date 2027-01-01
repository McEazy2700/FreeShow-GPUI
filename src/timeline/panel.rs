use super::*;

#[derive(Clone)]
struct Marker(usize, String);
impl Render for Marker {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .p_2()
            .bg(crate::theme::chrome(0x8d2862))
            .child(self.1.clone())
    }
}

const ACCENT: u32 = 0xc60876;
const PANEL: u32 = 0x2f3542;
fn strip() -> Div {
    row().flex_wrap().gap_1().flex_none()
}
fn label(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    div()
        .text_color(crate::theme::chrome(0xbcbccc))
        .text_sm()
        .child(text)
}
fn button(cx: &Context<Desk>, name: impl crate::locale::ButtonLabel, cmd: Button) -> Stateful<Div> {
    let name = name.localized();
    row()
        .id(SharedString::from(format!("timeline-{cmd:?}")))
        .justify_center()
        .flex_none()
        .h(px(28.))
        .px_2()
        .rounded_sm()
        .bg(crate::theme::chrome(PANEL))
        .cursor_pointer()
        .hover(|s| s.bg(crate::theme::chrome(0x505769)))
        .active(|s| {
            s.bg(crate::theme::chrome(ACCENT))
                .text_color(crate::theme::accent_text())
        })
        .child(name)
        .on_click(cx.listener(move |d, _, w, cx| d.timeline_transport(cmd, w, cx)))
}

impl Desk {
    fn timeline_transport(&mut self, b: Button, w: &mut Window, cx: &mut Context<Self>) {
        w.focus(&self.focus);
        self.status.clear();
        if let Err(e) = self.timeline_button(b, w, cx) {
            if matches!(b, Button::Play | Button::Record) {
                self.cancel_timeline(cx);
            }
            self.status = e.to_string();
        }
        self.sync(cx);
    }
    pub(crate) fn timeline_panel(&self, main: Div, width: f32, cx: &Context<Self>) -> Div {
        let t = &self.timeline;
        let playing = t.origin.is_some();
        let scope = t.scope;
        let data = self.track();
        let rows = actions(data);
        let mut head = strip();
        for (s, title) in [
            (Scope::Project, "Project"),
            (Scope::Show, "Show"),
            (Scope::Slide, "Slide"),
        ] {
            head = head.child(button(cx, title, Button::Scope(s)).when(scope == s, |d| {
                d.bg(crate::theme::chrome(ACCENT))
                    .text_color(crate::theme::accent_text())
            }));
        }
        let title = match scope {
            Scope::Show => self.show().name().to_owned(),
            Scope::Slide => format!("{} / {}", self.show().name(), self.selection.cue + 1),
            Scope::Project => self.project().name.clone(),
        };
        head = head.child(
            div()
                .min_w_0()
                .flex_1()
                .px_2()
                .truncate()
                .font_weight(FontWeight::BOLD)
                .child(title),
        );
        let mut transport = strip()
            .when(!t.timecode.receiving(), |d| {
                d.child(button(
                    cx,
                    if t.recording {
                        "Finish"
                    } else if playing {
                        "Pause"
                    } else {
                        "Play"
                    },
                    Button::Play,
                ))
            })
            .child(button(cx, "Stop", Button::Stop))
            .when(!t.timecode.armed(), |d| {
                d.child(
                    button(cx, "Loop", Button::Loop).when(data["loop"] == true, |d| {
                        d.bg(crate::theme::chrome(ACCENT))
                            .text_color(crate::theme::accent_text())
                    }),
                )
            })
            .child(
                div()
                    .px_2()
                    .w(px(127.))
                    .text_color(crate::theme::chrome(0xff58b3))
                    .child(clock(t.pos)),
            )
            .child(button(cx, "−", Button::Zoom(false)))
            .child(button(cx, "+", Button::Zoom(true)));
        if scope == Scope::Slide {
            transport = transport.child(label(format!("Speed  {}", t.defaults.speed.label())));
            for (percent, name) in [
                (-100, "−1×"),
                (0, "Hold"),
                (50, "½×"),
                (100, "1×"),
                (150, "1½×"),
                (200, "2×"),
            ] {
                transport = transport.child(button(cx, name, Button::Rate(percent)).when(
                    (t.defaults.speed.0 * 100. - f64::from(percent)).abs() < 0.001,
                    |d| d.bg(crate::theme::chrome(ACCENT)),
                ));
            }
        }
        if scope == Scope::Show {
            transport = transport
                .child(
                    button(
                        cx,
                        if t.recording {
                            "End recording"
                        } else {
                            "Record"
                        },
                        Button::Record,
                    )
                    .when(t.recording, |d| d.bg(rgb(0xbf3131))),
                )
                .child(button(cx, "‹", Button::Step(-1)))
                .child(button(cx, "›", Button::Step(1)));
        }
        let mut body = col()
            .id("timeline-scroll")
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .gap_2()
            .text_sm()
            .child(head)
            .child(transport);
        let main = t.timecode.banner(main, cx);
        if scope == Scope::Project && (t.timecode.armed() || !playing && t.plan.is_none()) {
            body = t.timecode.controls(body, cx);
        }
        let tracks: &[&str] = match scope {
            Scope::Show => &["slide", "action", "audio", "video"],
            Scope::Project => &["show", "action", "audio"],
            Scope::Slide => style::PROPERTIES,
        };
        let left = t.pos / t.span * t.span;
        let track_width = (width - 126.).max(190.);
        let step = track_width / 20.;
        let mut axis = row().ml(px(86.)).h(px(26.)).flex_none();
        for n in 0..20 {
            let time = left + t.span * n / 20;
            axis = axis.child(
                div()
                    .id(("tick", n as usize))
                    .relative()
                    .w(px(step))
                    .h_full()
                    .flex_none()
                    .border_l_1()
                    .border_color(rgb(0x9397a8))
                    .cursor_pointer()
                    .hover(|s| s.bg(crate::theme::chrome(PANEL)))
                    .when(n % 5 == 0, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left(px(2.))
                                .text_xs()
                                .whitespace_nowrap()
                                .child(format!("{:.2}s", time as f64 / 1000.)),
                        )
                    })
                    .on_click(cx.listener(move |d, _, w, cx| {
                        d.timeline_transport(Button::Jump(time), w, cx)
                    }))
                    .drag_over::<Marker>(|s, _, _, _| {
                        s.bg(crate::theme::chrome(ACCENT))
                            .text_color(crate::theme::accent_text())
                    })
                    .on_drop(cx.listener(move |d, m: &Marker, w, cx| {
                        d.timeline.set_time(time, w, cx);
                        d.timeline_transport(Button::MoveTo(m.0), w, cx);
                    })),
            );
        }
        body = body.child(axis);
        let visible = if let Some(plan) = &t.plan {
            plan.visible(left, t.span)
                .iter()
                .filter_map(|&(_, i)| rows.get(i).map(|v| (i, v)))
                .collect::<Vec<_>>()
        } else {
            rows.iter()
                .enumerate()
                .filter(|(_, v)| (left..left + t.span).contains(&at(v)))
                .collect()
        };
        for &track in tracks {
            let mut lane = div()
                .relative()
                .overflow_hidden()
                .h(px(33.))
                .w(px(track_width))
                .bg(crate::theme::chrome(PANEL));
            for (i, event) in visible
                .iter()
                .copied()
                .filter(|(_, v)| {
                    let kind = if scope == Scope::Slide {
                        &v["data"]["key"]
                    } else {
                        &v["type"]
                    };
                    kind == track && (left..left + t.span).contains(&at(v))
                })
                .take(256)
            {
                let x = (at(event) - left) as f32 / t.span as f32 * track_width;
                let name = string(&event["name"]).to_owned();
                lane = lane.child(
                    div()
                        .id(("block", i))
                        .absolute()
                        .left(px(x))
                        .w(px(73.))
                        .top(px(3.))
                        .h(px(27.))
                        .px_1()
                        .bg(rgb(color(string(&event["color"]), ACCENT)))
                        .truncate()
                        .cursor_pointer()
                        .child(name.clone())
                        .on_drag(Marker(i, name), |m, _, _, cx| cx.new(|_| m.clone()))
                        .on_click(cx.listener(move |d, _, w, cx| {
                            if let Some(v) = actions(d.track()).get(i) {
                                d.timeline_transport(Button::Jump(at(v)), w, cx);
                            }
                        })),
                );
            }
            let playhead = (t.pos - left) as f32 / t.span as f32 * track_width;
            lane = lane.child(
                div()
                    .absolute()
                    .left(px(playhead))
                    .h_full()
                    .w(px(2.))
                    .bg(crate::theme::chrome(0xffcf51)),
            );
            body = body.child(
                row()
                    .flex_none()
                    .child(div().w(px(86.)).child(track))
                    .child(lane),
            );
        }
        if t.timecode.armed() {
            return main.child(body.child(label(
                "Disarm timecode to edit. Stop disconnects the device.",
            )));
        }
        if playing {
            return main.child(body.child(label(if t.recording {
                "Use the slide arrows to record each cue."
            } else {
                "Pause to edit the sequence."
            })));
        }
        body = body
            .child(label(
                "Drag events onto the time ruler, or enter a time in seconds.",
            ))
            .child(
                strip()
                    .child(div().w(px(132.)).child(Input::new(&t.time)))
                    .child(button(cx, "Seek", Button::Seek))
                    .child(label("Number"))
                    .child(div().w(px(61.)).child(Input::new(&t.target)))
                    .when(scope != Scope::Project, |d| {
                        d.child(label(if scope == Scope::Slide {
                            "Value"
                        } else {
                            "Interval"
                        }))
                        .child(div().w(px(74.)).child(Input::new(&t.amount)))
                    }),
            );
        let mut add = strip();
        if scope == Scope::Slide {
            for &key in style::PROPERTIES {
                add = add.child(button(cx, format!("+ {key}"), Button::Add(key)));
            }
            body = body.child(label(
                "Enter the item number and the keyframe value in pixels.",
            ));
        } else {
            if scope == Scope::Show {
                add = add
                    .child(button(cx, "+ Slide", Button::Add("slide")))
                    .child(button(cx, "+ All slides", Button::Fill))
                    .child(button(cx, "+ Video", Button::Add("video")));
            } else {
                add = add.child(button(cx, "+ Show", Button::Add("show")));
            }
            add = add
                .child(button(cx, "+ Audio", Button::Add("audio")))
                .child(button(cx, "+ Clear all", Button::Add("clear_all")))
                .child(button(cx, "+ Timer", Button::Add("start_timer")));
            body = body.child(label(
                "Numbers start at 1. All slides uses the interval in seconds.",
            ));
        }
        body = body
            .child(add)
            .child(label(format!("{} events", rows.len())));
        if !rows.is_empty() {
            body = body.child(
                uniform_list(
                    "timeline-rows",
                    rows.len(),
                    cx.processor(|d, range: std::ops::Range<usize>, _, cx| {
                        let rows = actions(d.track());
                        range
                            .filter_map(|i| {
                                let v = rows.get(i)?;
                                let name = if v["type"] == "style" {
                                    format!("{} • {}", string(&v["name"]), v["data"]["value"])
                                } else {
                                    string(&v["name"]).to_owned()
                                };
                                Some(
                                    row()
                                        .id(("event", i))
                                        .w_full()
                                        .h(px(34.))
                                        .gap_1()
                                        .child(button(cx, clock(at(v)), Button::Jump(at(v))))
                                        .child(div().min_w_0().flex_1().truncate().child(name))
                                        .child(button(cx, "Move", Button::MoveTo(i)))
                                        .child(button(cx, "Copy", Button::Duplicate(i)))
                                        .child(button(cx, "Remove", Button::Remove(i))),
                                )
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_none()
                .h(px((rows.len().min(8) * 34) as f32)),
            );
        }
        main.child(body)
    }
}
