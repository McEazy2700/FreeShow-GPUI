//! A connected port is a local choice. Each API permission is for one
//! exact channel message. Imported cues require separate session approval.
use super::{Button, Desk, Device, Midi, Panel, Show, io, value};
use crate::recording::Grant;
use anyhow::{Context as _, Result, ensure};
use gpui::{App, Context};
use std::{
    sync::{Arc, Weak},
    time::Instant,
};

#[derive(Default)]
pub(super) struct Access {
    pub review: Option<Review>,
    serial: u64,
    pub armed: Vec<Cue>,
}
pub(super) struct Cue {
    show: Weak<Show>,
    index: usize,
    event: Midi,
}
impl Cue {
    fn matches(&self, show: &Arc<Show>, index: usize, event: Midi) -> bool {
        self.show.ptr_eq(&Arc::downgrade(show)) && self.index == index && self.event == event
    }
}
pub(super) struct Review {
    pub event: Midi,
    pub port: Device,
    pub serial: u64,
    pub allowed: bool,
    pub cue: Option<Cue>,
    time: Grant<()>,
}
impl Access {
    pub fn clear(&mut self) {
        self.review = None;
        self.armed.clear();
    }
}
pub(super) fn describe(event: Midi) -> String {
    let detail = match event.kind {
        io::Kind::Program => format!("Program {}", event.number),
        io::Kind::Control => format!("CC {} • value {}", event.number, event.value),
        io::Kind::NoteOn if event.value == 0 => {
            format!("Note on {} • velocity 0 (release)", event.number)
        }
        _ => format!("{} {} • velocity {}", event.kind, event.number, event.value),
    };
    let bytes = event
        .bytes()
        .map(|v| {
            v.iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|_| "Invalid".into());
    format!("Ch {} • {detail} • {bytes}", event.channel)
}
impl Panel {
    pub(super) fn imported(&self, s: &Show, i: usize) -> Option<Midi> {
        let port = self.output.as_ref()?;
        let cue = s.cues.get(i)?;
        if cue.disabled {
            return None;
        }
        let action = &s.options(cue)["actions"]["sendMidi"];
        let data = if let Some(key) = action.as_str() {
            if key.is_empty() {
                return None;
            }
            &s.data["midi"][key]
        } else {
            action
        };
        let nested = if data["midi"].is_object() {
            &data["midi"]
        } else {
            data
        };
        let label = nested
            .get("output")
            .or_else(|| data.get("output"))?
            .as_str()?;
        if label.is_empty()
            || label != port.device.name
            || nested["enabled"] == false
            || nested["midiEnabled"] == false
        {
            return None;
        }
        Midi::from_show(data)
    }
    pub(super) fn approved_cue(&self, s: &Arc<Show>, i: usize) -> Option<Midi> {
        if self.midi.armed.is_empty() {
            return None;
        }
        let event = self.imported(s, i)?;
        self.midi
            .armed
            .iter()
            .any(|a| a.matches(s, i, event))
            .then_some(event)
    }
}
impl Desk {
    fn midi_generation(&self, cue: bool) -> Option<u64> {
        if self.locked || self.page != "Controls" || self.controls.output.is_none() {
            return None;
        }
        if cue {
            Some(0)
        } else if self.api_running() {
            Some(self.api_generation())
        } else {
            None
        }
    }
    fn midi_current(&self, r: &Review, cx: &App) -> bool {
        if !r
            .time
            .current(self.midi_generation(r.cue.is_some()), Instant::now())
            || !self
                .controls
                .output
                .as_ref()
                .is_some_and(|p| p.device == r.port)
        {
            return false;
        }
        match &r.cue {
            Some(c) => {
                c.matches(
                    &self.project().shows[self.selection.show],
                    self.selection.cue,
                    r.event,
                ) && self.controls.imported(self.show(), self.selection.cue) == Some(r.event)
            }
            None => Midi::parse(&value(&self.controls.midi_message, cx)).ok() == Some(r.event),
        }
    }
    pub(crate) fn guard_midi(&mut self, cx: &App) -> bool {
        let access = &self.controls.midi;
        if access.review.is_none() && access.armed.is_empty() {
            return false;
        }
        if self.locked || self.controls.output.is_none() {
            self.controls.midi.clear();
            return true;
        }
        if access
            .review
            .as_ref()
            .is_some_and(|r| !self.midi_current(r, cx))
        {
            self.controls.midi.review = None;
            return true;
        }
        false
    }
    pub(super) fn midi_button(&mut self, b: Button, cx: &App) -> Result<()> {
        let old = self.controls.midi.review.take();
        match b {
            Button::ReviewMidi(cue) => {
                let generation=self.midi_generation(cue).context("Unlock the controls, connect an output and enable the API for controller requests")?;
                let port = self
                    .controls
                    .output
                    .as_ref()
                    .context("Connect a MIDI output")?
                    .device
                    .clone();
                let event = if cue {
                    self.controls
                        .imported(self.show(), self.selection.cue)
                        .context("No matching MIDI cue for this device")?
                } else {
                    let event = Midi::parse(&value(&self.controls.midi_message, cx))?;
                    ensure!(
                        event.kind != io::Kind::Program,
                        "Program change is local only"
                    );
                    event
                };
                let cue = cue.then(|| Cue {
                    show: Arc::downgrade(&self.project().shows[self.selection.show]),
                    index: self.selection.cue,
                    event,
                });
                let m = &mut self.controls.midi;
                m.serial = m.serial.wrapping_add(1);
                m.review = Some(Review {
                    port,
                    event,
                    serial: m.serial,
                    allowed: false,
                    cue,
                    time: Grant::new(generation, ()),
                });
            }
            Button::AllowMidi(serial) => {
                let mut r = old.context("Review the MIDI message first")?;
                ensure!(
                    r.serial == serial && !r.allowed && self.midi_current(&r, cx),
                    "MIDI review expired or changed"
                );
                if let Some(cue) = r.cue.take() {
                    let list = &mut self.controls.midi.armed;
                    list.retain(|c| {
                        c.show.strong_count() > 0
                            && !(c.show.ptr_eq(&cue.show) && c.index == cue.index)
                    });
                    ensure!(
                        list.len() < super::MAX_ROUTES,
                        "Disarm a MIDI cue before adding another"
                    );
                    list.push(cue);
                    self.controls.status = "MIDI cue armed until lock, disarm or disconnect".into();
                } else {
                    r.allowed = true;
                    r.time = Grant::new(self.api_generation(), ());
                    self.controls.midi.review = Some(r);
                }
            }
            Button::RevokeMidi => (),
            Button::DisarmMidi => self.controls.midi.clear(),
            _ => anyhow::bail!("Invalid MIDI review"),
        }
        Ok(())
    }

    pub(crate) fn api_send_midi(
        &mut self,
        request: io::MidiRequest,
        queued: Instant,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.controls
                .midi
                .review
                .as_ref()
                .is_some_and(|r| r.allowed),
            "No approved MIDI request"
        );
        let r = self
            .controls
            .midi
            .review
            .take()
            .context("Review the requested MIDI message first")?;
        cx.notify();
        ensure!(
            r.allowed
                && r.cue.is_none()
                && self.midi_current(&r, cx)
                && request.event == r.event
                && request
                    .output
                    .as_ref()
                    .is_none_or(|name| *name == r.port.name),
            "MIDI request does not match the local review"
        );
        r.time
            .redeem(self.api_generation(), queued, Instant::now())?;
        let result = self
            .controls
            .output
            .as_mut()
            .context("Connect the reviewed output")?
            .send(r.event);
        self.controls.status = if result.is_ok() {
            format!("Controller sent • {}", describe(r.event))
        } else {
            "MIDI send failed • Check the output".into()
        };
        result
    }
}
