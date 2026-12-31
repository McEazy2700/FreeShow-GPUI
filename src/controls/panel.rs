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
                        d.child(btn("Notes off", Button::Release))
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
        body=body.child(heading("OSC over UDP"))
  .child(hint("Use loopback or a trusted private network. LAN input requires a key of 12 or more characters. OSC sends keys in plain text."))
  .child(line().child(div().w(px(56.)).child("Input"))
  .map(|d|if let Some(port)=&c.receiver{d.child(fill(port.address.to_string()))}
   else{d.child(input(&c.listen)).child(input(&c.secret))})
  .child(btn(if c.receiver.is_some(){"Stop"}else{"Listen"},Button::ToggleOsc(false))))
  .child(line().child(div().w(px(56.)).child("Output"))
  .map(|d|if let Some(port)=&c.sender{d.child(fill(port.address.to_string()))}else{d.child(input(&c.send_to))})
  .child(btn(if c.sender.is_some(){"Disable"}else{"Enable"},Button::ToggleOsc(true))))
  .child(heading("Input mappings"))
  .child(hint("Choose an action and click Learn, then press a MIDI key or send an OSC message."))
  .child(line().child(btn("‹",Button::Target(-1))).child(fill(TARGETS[c.target].0)).child(btn("›",Button::Target(1)))
  .child(btn(if c.learning.is_some(){"Cancel learning"}else{"Learn"},Button::Learn)))
  .when(!c.last.is_empty(),|d|d.child(hint(format!("Last input • {}",c.last))))
  .when(TARGETS[c.target].1.is_none(),|d|d.child(hint(selected.clone())));
        for (index, binding) in c.settings.bindings.iter().enumerate() {
            body = body.child(
                line()
                    .child(fill(format!(
                        "{} → {}",
                        binding.source,
                        target_name(&binding.action)
                    )))
                    .child(btn("Remove", Button::Remove(index))),
            );
        }
        body=body.child(heading("Send on slide")).child(hint(selected))
   .child(hint("MIDI takes type, channel, number and value. OSC takes an address followed by arguments."))
   .child(hint("Test sends immediately. Save assigns the message to this slide for manual playback."));
        for (osc, field) in [(false, &c.midi_message), (true, &c.osc_message)] {
            body = body.child(
                line()
                    .child(div().w(px(45.)).child(if osc { "OSC" } else { "MIDI" }))
                    .child(input(field))
                    .child(btn("Test", Button::Send(osc)))
                    .child(btn("Save", Button::Assign(osc))),
            );
        }
        for (index, (slot, msg)) in c.settings.output.iter().enumerate() {
            let desc = match msg {
                Message::Osc(s) => s.clone(),
                Message::Midi(m) => {
                    format!("{} {} • Ch {} • {}", m.kind, m.number, m.channel, m.value)
                }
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
