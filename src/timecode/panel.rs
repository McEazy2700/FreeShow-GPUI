use super::*;
use crate::theme::{accent_text, chrome};

fn action(
    cx: &Context<Desk>,
    text: impl crate::locale::ButtonLabel,
    a: Action,
    active: bool,
) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("timecode-{a:?}")))
        .justify_center()
        .h(px(28.))
        .px_2()
        .rounded_sm()
        .cursor_pointer()
        .bg(chrome(if active { 0xc60876 } else { 0x2f3542 }))
        .when(active, |d| d.text_color(accent_text()))
        .hover(|s| s.bg(chrome(0x505769)))
        .child(text.localized())
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            d.status.clear();
            if let Err(e) = d.timecode_action(a, w, cx) {
                d.status = e.to_string();
            }
            d.sync(cx);
        }))
}
fn strip() -> Div {
    row().gap_1().flex_wrap().flex_none()
}
fn note(s: impl Into<SharedString>) -> Div {
    div().text_color(chrome(0xbcbccc)).child(s.into())
}

impl Bridge {
    pub(in crate::timeline) fn banner(&self, main: Div, cx: &Context<Desk>) -> Div {
        if !self.armed() {
            return main;
        }
        let name = self
            .selected
            .and_then(|i| self.ports.get(i))
            .map(|p| p.name.as_str())
            .unwrap_or_default();
        let status = match self.mode {
            Mode::Listen => "MIC ACTIVE • LTC",
            Mode::Transmit => "LTC OUTPUT ARMED",
            _ => self.mode.title(),
        };
        main.child(
            row()
                .w_full()
                .h(px(36.))
                .flex_none()
                .gap_2()
                .px_2()
                .bg(rgb(0x852037))
                .text_color(rgb(0xffffff))
                .child(
                    action(cx, "Stop & disarm", Action::Disarm, false)
                        .flex_none()
                        .bg(rgb(0x521326)),
                )
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::BOLD)
                        .child(status),
                )
                .child(div().min_w_0().truncate().child(name.to_owned())),
        )
    }

    pub(in crate::timeline) fn controls(
        &self,
        body: Stateful<Div>,
        cx: &Context<Desk>,
    ) -> Stateful<Div> {
        let mut line = strip();
        if let Some(link) = &self.link {
            let name = self
                .selected
                .and_then(|i| self.ports.get(i))
                .map(|p| p.name.as_str())
                .unwrap_or_default();
            let status = match link {
                Link::Send(_, offset) | Link::Ltc(_, offset) => format!(
                    "{} fps • {offset:+} ms • follows Play / Pause",
                    self.rate.name()
                ),
                Link::Receive(r) => {
                    let live = &r.clock;
                    if live.state == State::Waiting {
                        live.state.label().to_owned()
                    } else if self.mode == Mode::Clock {
                        format!("{} • {}", live.state.label(), clock(live.incoming()))
                    } else {
                        format!(
                            "{} • {} • {} fps",
                            live.state.label(),
                            live.rate.label(live.rate.frame(live.incoming() + 1)),
                            live.rate.name()
                        )
                    }
                }
            };
            return body
                .child(line.child(note(format!("{} • {name} • {status}", self.mode.title()))));
        }
        line = line.child(action(cx, "Timecode", Action::Toggle, self.open));
        if !self.open {
            return body.child(line);
        }
        for mode in [
            Mode::Follow,
            Mode::Clock,
            Mode::Send,
            Mode::Listen,
            Mode::Transmit,
        ] {
            line = line.child(action(
                cx,
                mode.title(),
                Action::Mode(mode),
                mode == self.mode,
            ));
        }
        let mut config = strip()
            .child(note("Offset (ms)"))
            .child(div().w(px(86.)).child(Input::new(&self.offset)));
        match self.mode {
            Mode::Send | Mode::Listen | Mode::Transmit => {
                config = config.child(note("Frame rate"));
                for rate in Rate::ALL {
                    config = config.child(action(
                        cx,
                        rate.name(),
                        Action::Rate(rate),
                        rate == self.rate,
                    ));
                }
            }
            Mode::Clock => {
                config = config
                    .child(note("Song position BPM"))
                    .child(div().w(px(64.)).child(Input::new(&self.bpm)))
            }
            Mode::Follow => config = config.child(note("Frame rate follows the source")),
        }
        let mut devices = strip().child(action(
            cx,
            if self.mode.audio() {
                "Scan audio"
            } else {
                "Scan MIDI"
            },
            Action::Scan,
            false,
        ));
        for (i, p) in self.ports.iter().enumerate() {
            devices = devices.child(action(
                cx,
                p.name.clone(),
                Action::Port(i),
                self.selected == Some(i),
            ));
        }
        let (arm, hint) = match self.mode {
            Mode::Send => (
                "Arm output",
                "Play transmits MTC. A positive offset advances outgoing timecode.",
            ),
            Mode::Listen => (
                "Enable microphone & arm",
                "Channel 1 runs live cues. No audio is saved.",
            ),
            Mode::Transmit => (
                "Arm LTC output",
                "Timecode is loud. Use a dedicated output on channel 1, away from speakers.",
            ),
            Mode::Clock => (
                "Arm clock",
                "MIDI Start / Continue runs live project cues. Stop pauses playback.",
            ),
            Mode::Follow => (
                "Arm input",
                "Forward MTC runs live project cues. Reverse and full frames only locate.",
            ),
        };
        body.child(line).child(config).child(devices).child(
            strip()
                .when(self.selected.is_some(), |d| {
                    d.child(action(cx, arm, Action::Arm, true))
                })
                .child(note(hint)),
        )
    }
}
