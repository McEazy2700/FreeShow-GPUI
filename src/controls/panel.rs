use super::*;

pub(super) const TARGETS: &[(&str, Option<A>)] = &[
    ("Next slide", Some(A::Next)),
    ("Previous slide", Some(A::Previous)),
    ("Selected slide", None),
    ("Next group", Some(A::NextGroup)),
    ("Next show", Some(A::NextShow)),
    ("Previous show", Some(A::PreviousShow)),
    ("Clear all", Some(A::ClearAll)),
    ("Clear text", Some(A::ClearSlide)),
    ("Clear background", Some(A::ClearBackground)),
    ("Clear overlays", Some(A::ClearOverlays)),
    ("Clear audio", Some(A::ClearAudio)),
    ("Clear drawing", Some(A::ClearDrawing)),
    ("Clear slide timer", Some(A::ClearNextTimer)),
    ("Start timer", Some(A::StartTimer)),
    ("Stop timer", Some(A::StopTimers)),
    ("Play / pause video", Some(A::VideoToggle)),
    ("Loop video", Some(A::VideoLoop)),
    ("Mute video", Some(A::VideoMute)),
    ("Pause audio", Some(A::AudioPause)),
    ("Resume audio", Some(A::AudioResume)),
    ("Mute audio", Some(A::AudioMute)),
];

fn button(
    cx: &Context<Desk>,
    label: impl crate::locale::ButtonLabel,
    cmd: Button,
) -> Stateful<Div> {
    let label = label.localized();
    row()
        .id(SharedString::from(format!("control-{cmd:?}")))
        .flex_none()
        .h(px(30.))
        .px_2()
        .rounded_sm()
        .bg(crate::theme::chrome(0x353b4a))
        .cursor_pointer()
        .hover(|s| s.bg(crate::theme::chrome(0x52596a)))
        .child(label)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.control_button(cmd, w, cx) {
                d.controls.status = e.to_string();
            }
            cx.notify();
        }))
}
fn heading(name: &'static str) -> Div {
    div()
        .font_weight(FontWeight::BOLD)
        .text_color(crate::theme::chrome(0xff54b0))
        .pt_2()
        .child(name)
}
fn hint(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    div()
        .text_sm()
        .text_color(crate::theme::chrome(0xbcbccc))
        .child(text)
}
fn fill(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    div().flex_1().min_w_0().truncate().child(text)
}
fn line() -> Div {
    row().w_full().gap_2().flex_none()
}
fn input(f: &Field) -> Div {
    div().flex_1().min_w_0().child(Input::new(f))
}
fn target_name(a: &A) -> String {
    if let A::Cue { show, index, .. } = a {
        return format!("{} / {}", show, index.saturating_add(1));
    }
    TARGETS
        .iter()
        .find(|(_, t)| t.as_ref() == Some(a))
        .map(|(name, _)| (*name).to_owned())
        .unwrap_or_else(|| format!("{a:?}"))
}

impl Desk {
    pub(crate) fn controls_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let c = &self.controls;
        let btn = |label: &str, cmd| button(cx, label.to_owned(), cmd);
        let active_in = c.input.as_ref().map(|port| &port.device);
        let active_out = c.output.as_ref().map(|port| &port.device);
        let selected = format!("{} / Slide {}", self.show().name(), self.selection.cue + 1);
        let mut body = col()
            .id("control-settings")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .gap_2()
            .child(
                line()
                    .child(btn("‹ Settings", Button::Back))
                    .child(heading("MIDI and OSC")),
            )
            .child(hint(
                "Devices and network ports stay off until you connect them.",
            ))
            .when(!c.status.is_empty(), |d| {
                d.child(
                    div()
                        .text_color(crate::theme::chrome(0xffcf51))
                        .child(c.status.clone()),
                )
            })
            .child(
                line()
                    .child(heading("MIDI"))
                    .child(btn("Scan devices", Button::Scan))
                    .child(btn(
                        if c.settings.presets {
                            "Presets on"
                        } else {
                            "Presets off"
                        },
                        Button::Presets,
                    )),
            );
        for (out, ports, active) in [
            (false, &c.inputs, active_in),
            (true, &c.outputs, active_out),
        ] {
            let device = active.or_else(|| ports.get(c.selected[out as usize]));
            body = body.child(
                line()
                    .child(div().w(px(56.)).child(if out { "Output" } else { "Input" }))
                    .child(fill(
                        device
                            .map(|d| d.name.clone())
                            .unwrap_or_else(|| "No device".into()),
                    ))
                    .when(active.is_none() && ports.len() > 1, |d| {
                        d.child(btn("Cycle", Button::NextDevice(out)))
                    })
                    .when(out && active.is_some(), |d| {
                        d.child(button(
                            cx,
                            format!(
                                "Notes off ({})",
                                c.output.as_ref().map_or(0, io::Output::held)
                            ),
                            Button::Release,
                        ))
                    })
                    .child(btn(
                        if active.is_some() {
                            "Disconnect"
                        } else {
                            "Connect"
                        },
                        Button::Connect(out),
                    )),
            );
        }
        body = body.child(self.midi_output_controls(cx));
        body=body.child(heading("OSC over UDP"))
  .child(hint("Use loopback or a trusted private network. LAN input requires a key of 12 or more characters. OSC sends keys in plain text."))
  .child(line().child(div().w(px(56.)).child("Input"))
  .map(|d|if let Some(port)=&c.receiver{d.child(fill(port.address.to_string()))}
   else{d.child(input(&c.listen)).child(input(&c.secret))})
  .child(btn(if c.receiver.is_some(){"Stop"}else{"Listen"},Button::ToggleOsc(false))))
  .child(line().child(div().w(px(56.)).child("Output"))
  .map(|d|if let Some(port)=&c.sender{d.child(fill(port.address.to_string()))}else{d.child(input(&c.send_to))})
  .child(btn(if c.sender.is_some(){"Disable"}else{"Enable"},Button::ToggleOsc(true))))
  .child(line().child(heading("Input mappings"))
      .child(btn(if c.exact{"MIDI • Exact value"}else{"MIDI • Any value"},Button::ExactValue)))
  .child(hint("Choose an action and click Learn, then press a MIDI key or send an OSC message."))
  .child(line().child(btn("‹",Button::Target(-1))).child(fill(TARGETS[c.target].0)).child(btn("›",Button::Target(1)))
  .child(btn(if c.learning.is_some(){"Cancel learning"}else{"Learn"},Button::Learn)))
  .when(!c.last.is_empty(),|d|d.child(hint(format!("Last input • {}",c.last))))
  .when(TARGETS[c.target].1.is_none(),|d|d.child(hint(selected.clone())));
        for (index, binding) in c.settings.bindings.iter().enumerate() {
            body = body.child(
                line()
                    .child(fill(format!(
                        "{}{} → {}",
                        binding.source,
                        binding
                            .midi_value
                            .map_or(String::new(), |n| format!(" • value {n}")),
                        target_name(&binding.action)
                    )))
                    .child(btn("Remove", Button::Remove(index))),
            );
        }
        body=body.child(heading("Send on slide")).child(hint(selected))
            .child(hint("OSC takes an address followed by arguments. Test sends immediately. Save assigns the message to this slide."))
            .child(line().child(div().w(px(45.)).child("OSC")).child(input(&c.osc_message))
                .child(btn("Test",Button::Send(true))).child(btn("Save",Button::Assign(true))));
        for (index, (slot, msg)) in c.settings.output.iter().enumerate() {
            let desc = match msg {
                Message::Osc(s) => s.clone(),
                Message::Midi(m) => midi::describe(*m),
            };
            body = body.child(
                line()
                    .child(fill(format!(
                        "{} / {} → {}",
                        slot.show,
                        slot.index.saturating_add(1),
                        desc
                    )))
                    .child(btn("Remove", Button::RemoveOutput(index))),
            );
        }
        main.child(body)
    }
}
impl Desk {
    fn midi_output_controls(&self, cx: &Context<Self>) -> Div {
        let c = &self.controls;
        let selected = format!("{} / Slide {}", self.show().name(), self.selection.cue + 1);
        let mut section=col().gap_2().flex_none().w_full()
            .child(line().child(heading("MIDI output")).child(fill(selected)))
            .child(hint("noteon, noteoff or control • channel 1–16 • number and value 0–127. For program, omit the value."))
            .child(line().child(input(&c.midi_message))
                .child(button(cx,"Test now",Button::Send(false)))
                .child(button(cx,"Save to slide",Button::Assign(false))))
            .child(hint("Test sends immediately. Saved messages run on this slide whenever an output is connected."));
        if let Ok(event) = Midi::parse(&value(&c.midi_message, cx)) {
            section = section.child(hint(midi::describe(event)));
        }
        if c.output.is_none() {
            return section;
        }
        if !c.midi.armed.is_empty() {
            section = section.child(
                line()
                    .child(format!("{} imported MIDI cues armed", c.midi.armed.len()))
                    .child(button(cx, "Disarm all", Button::DisarmMidi)),
            );
        }
        if self.locked {
            return section.child(hint("Unlock to review external MIDI messages."));
        }
        if let Some(r) = &c.midi.review {
            let cue = r.cue.is_some();
            let warning = if r.allowed {
                "One matching local API request allowed for 30 seconds. Leave this page to revoke."
            } else if cue {
                "Arming this imported MIDI cue lets each take of this slide control external equipment. Lock or disconnect to disarm."
            } else {
                "Allow any authenticated local API client to send this exact message once within 30 seconds? External equipment may react immediately."
            };
            let mut detail = col()
                .w_full()
                .flex_none()
                .p_2()
                .gap_1()
                .rounded_md()
                .bg(rgb(0x48332c))
                .child(warning)
                .child(format!("Output • {}", r.port.name))
                .child(midi::describe(r.event));
            if r.event.kind == io::Kind::NoteOn && r.event.value > 0 {
                detail = detail.child(hint(
                    "This note stays on until released. Use Notes off to release tracked notes.",
                ));
            }
            return section.child(
                detail.child(
                    line()
                        .child(button(
                            cx,
                            if r.allowed { "Revoke" } else { "Cancel" },
                            Button::RevokeMidi,
                        ))
                        .when(!r.allowed, |d| {
                            d.child(
                                button(
                                    cx,
                                    if cue {
                                        "Arm imported cue"
                                    } else {
                                        "Allow API send once"
                                    },
                                    Button::AllowMidi(r.serial),
                                )
                                .bg(rgb(0x9c2542)),
                            )
                        }),
                ),
            );
        }
        if let Some(event) = c.imported(self.show(), self.selection.cue) {
            let show = &self.project().shows[self.selection.show];
            section = section.child(
                line()
                    .child(fill(format!("Imported • {}", midi::describe(event))))
                    .when(c.approved_cue(show, self.selection.cue).is_none(), |d| {
                        d.child(button(cx, "Review cue…", Button::ReviewMidi(true)))
                    }),
            );
        }
        if self.api_running() {
            section = section.child(
                line()
                    .child(button(cx, "Review API send…", Button::ReviewMidi(false)))
                    .child(fill("Use the message above once, without saving it.")),
            );
        }
        section
    }
}
