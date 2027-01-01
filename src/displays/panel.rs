use super::{Action, model::*};
use crate::stage::Target;
use crate::{Cmd, Desk, col, row};
use gpui::{prelude::*, *};
use gpui_component::input::Input;

const ACTIVE: u32 = 0xb51c69;
const MUTED: u32 = 0xb5b9cc;
fn control(cx: &Context<Desk>, label: impl Into<String>, action: Action) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("display-{action:?}")))
        .cursor_pointer()
        .px_2()
        .h(px(28.))
        .flex_none()
        .bg(crate::theme::chrome(0x383b4f))
        .hover(|s| s.bg(crate::theme::chrome(0x53596f)))
        .active(|s| {
            s.bg(crate::theme::chrome(ACTIVE))
                .text_color(crate::theme::accent_text())
        })
        .child(label.into())
        .on_click(cx.listener(move |d, _, w, cx| d.handle(Cmd::Outputs(action.clone()), w, cx)))
}
fn band() -> Div {
    row().flex_wrap().flex_none().gap_1()
}
fn label(text: impl Into<String>) -> Div {
    div()
        .text_color(crate::theme::chrome(MUTED))
        .child(text.into())
}
impl Desk {
    pub fn display_settings(&self, cx: &Context<Self>) -> Div {
        let m = &self.displays;
        let mut panel = col().gap_2().w_full().flex_none();
        if let Some(e) = &m.error {
            panel = panel.child(
                div()
                    .text_color(crate::theme::chrome(0xffca68))
                    .child(e.clone()),
            );
        }
        panel=panel.child(band()
            .when(m.count()<MAX_OUTPUTS,|b|b.child(control(cx,"+ Audience output",Action::Add).bg(crate::theme::chrome(ACTIVE)).text_color(crate::theme::accent_text())).child(control(cx,"+ Stage output",Action::AddStage)))
            .child(control(cx,"Open audiences",Action::All(true))).child(control(cx,"Close audiences",Action::All(false)))
            .child(control(cx,"Open stages",Action::Stages(true))).child(control(cx,"Close stages",Action::Stages(false))))
            .child(label("Auto uses a free external display for the audience and the operator display for stages. Layout and layer changes go live immediately. Apply monitor and size changes to an open window or reopen it."));
        for i in 0..m.count() {
            panel = panel.child(self.output_profile(i, cx));
        }
        panel.child(label(
            "Double-click an output or press F11 to toggle full screen. Escape closes the window.",
        ))
    }
    fn output_profile(&self, i: usize, cx: &Context<Self>) -> Div {
        let m = &self.displays;
        let profile = &m.config.0[i];
        let request = &profile.placement;
        let state = &m.states[i];
        let device_number = |id: &str| m.monitors.iter().position(|d| d.key == id).map(|n| n + 1);
        let status = match state {
            State::Closed => "Closed".to_owned(),
            State::Open(b) => format!(
                "Live  •  Display {}",
                device_number(&b.key).map_or_else(|| "–".into(), |n| n.to_string())
            ),
            State::Suspended(_) => "Waiting for display".to_owned(),
        };
        let toggle = match state {
            State::Closed => "Open",
            State::Open(_) => "Close",
            State::Suspended(_) => "Cancel reconnect",
        };
        let dirty = state.binding().is_some_and(|b| b.requested != *request);
        let mut header = band()
            .child(div().font_weight(FontWeight::BOLD).child(m.title(i)))
            .child(label(status).when(matches!(state, State::Open(_)), |s| {
                s.text_color(rgb(0x70e6a0))
            }))
            .child(div().flex_1())
            .when(dirty, |b| {
                b.child(
                    control(cx, "Apply", Action::Apply(i))
                        .bg(crate::theme::chrome(ACTIVE))
                        .text_color(crate::theme::accent_text()),
                )
            })
            .child(control(cx, toggle, Action::Toggle(i)));
        if i > STAGE {
            if m.confirm == Some(i) {
                header = header
                    .child(control(cx, "Cancel", Action::Cancel))
                    .child(control(cx, "Confirm removal", Action::Confirm(i)).bg(rgb(0x972c4c)));
            } else {
                header = header.child(control(cx, "Remove", Action::Remove(i)));
            }
        }
        let mut screens = band().child(label("Display")).child(
            control(cx, "Auto", Action::Choose(i, None)).when(request.monitor.is_none(), |b| {
                b.bg(crate::theme::chrome(ACTIVE))
                    .text_color(crate::theme::accent_text())
            }),
        );
        for (n, d) in m.monitors.iter().enumerate() {
            let role = if m.operator.as_ref() == Some(&d.key) {
                "  •  Operator"
            } else {
                ""
            };
            let name = format!("{}    {} × {}{role}", n + 1, d.bounds[2], d.bounds[3]);
            screens = screens.child(
                control(cx, name, Action::Choose(i, Some(d.key.clone()))).when(
                    request.monitor.as_ref() == Some(&d.key),
                    |b| {
                        b.bg(crate::theme::chrome(ACTIVE))
                            .text_color(crate::theme::accent_text())
                    },
                ),
            );
        }
        if let Some(key) = &request.monitor
            && device_number(key).is_none()
        {
            screens = screens.child(
                div()
                    .text_color(crate::theme::chrome(0xffca68))
                    .child("Selected display offline"),
            );
        }
        let modes = band().child(label("Window")).children(
            [
                (Mode::Auto, "Auto"),
                (Mode::Windowed, "Windowed"),
                (Mode::Fullscreen, "Full screen"),
            ]
            .map(|(mode, name)| {
                control(cx, name, Action::SetMode(i, mode)).when(mode == request.mode, |b| {
                    b.bg(crate::theme::chrome(ACTIVE))
                        .text_color(crate::theme::accent_text())
                })
            }),
        );
        let mut card = col()
            .flex_none()
            .gap_2()
            .p_3()
            .bg(crate::theme::chrome(0x242736))
            .border_l_2()
            .border_color(rgb(if matches!(state, State::Open(_)) {
                0x70e6a0
            } else {
                0x414558
            }))
            .child(header)
            .child(screens)
            .child(modes);
        if request.mode != Mode::Fullscreen {
            let dimensions = band()
                .child(label("Window size"))
                .children(SIZES.map(|[w, h]| {
                    control(cx, format!("{w} × {h}"), Action::Preset(i, [w, h])).when(
                        request.size == [w, h],
                        |b| {
                            b.bg(crate::theme::chrome(ACTIVE))
                                .text_color(crate::theme::accent_text())
                        },
                    )
                }));
            let [width, height] = &m.inputs[i];
            card = card.child(dimensions).child(
                band()
                    .child(label("Custom"))
                    .child(div().w(px(76.)).child(Input::new(width)))
                    .child("×")
                    .child(div().w(px(76.)).child(Input::new(height)))
                    .child(control(cx, "Set size", Action::Custom(i))),
            );
        }
        if let Some(current) = m.config.target(i) {
            let active = self.designer.dynamic_name();
            let active = if active.is_empty() { "Default" } else { active };
            if i == STAGE && self.designer.follows_peer() {
                card = card.child(label(
                    "Following a paired stage. Disconnect before changing this layout.",
                ));
            } else {
                let pick = |name: String, target: Target| {
                    let selected = current == &target;
                    control(cx, name, Action::SetStage(i, target)).when(selected, |b| {
                        b.bg(crate::theme::chrome(ACTIVE))
                            .text_color(crate::theme::accent_text())
                    })
                };
                let mut options = band()
                    .child(label("Stage layout"))
                    .child(pick(format!("Follow • {active}"), Target::Follow))
                    .child(pick("Default".into(), Target::Builtin));
                for (n, (key, name)) in self.designer.choices().enumerate() {
                    options = options.child(pick(
                        format!("{}   {name}", n + 1),
                        Target::Saved(key.to_owned()),
                    ));
                }
                card = card.child(options);
                if !self.designer.available(current) {
                    card=card.child(label("The assigned layout is unavailable. Select a layout before opening this stage.").text_color(crate::theme::chrome(0xffca68)));
                } else if self.designer.choices().next().is_none() {
                    card = card.child(label(
                        "Save a layout in Stage to assign it independently here.",
                    ));
                }
            }
        } else {
            card = card.child(self.style_controls(i, cx));
            card = card.child(
                band()
                    .child(label("Visible layers"))
                    .children(Layer::ALL.map(|layer| {
                        let enabled = !profile.hidden.hidden(layer);
                        let icon = if enabled { "✓" } else { "○" };
                        control(
                            cx,
                            format!("{icon}  {}", layer.name()),
                            Action::Layer(i, layer),
                        )
                        .when(enabled, |b| {
                            b.bg(crate::theme::chrome(ACTIVE))
                                .text_color(crate::theme::accent_text())
                        })
                    }))
                    .when(profile.hidden != Hidden::default(), |b| {
                        b.child(control(cx, "Show all", Action::ResetLayers(i)))
                    }),
            );
        }
        card
    }
}

impl Desk {
    pub(crate) fn additional_stages(&self, cx: &Context<Self>) -> Div {
        let mut links = band();
        let m = &self.displays;
        for i in 2..m.count() {
            let Some(target) = m.config.target(i) else {
                continue;
            };
            let name = match target {
                Target::Follow => "Follow",
                Target::Builtin => "Default",
                Target::Saved(key) => self
                    .designer
                    .choices()
                    .find(|(k, _)| *k == key)
                    .map_or("Unavailable", |(_, name)| name),
            };
            let state = match m.states[i] {
                State::Closed => "Open",
                State::Open(_) => "Close",
                State::Suspended(_) => "Cancel reconnect",
            };
            links = links.child(control(
                cx,
                format!("{state} {} • {name}", m.title(i)),
                Action::Toggle(i),
            ));
        }
        links.child(label("Assign additional stage windows in Settings."))
    }
}
