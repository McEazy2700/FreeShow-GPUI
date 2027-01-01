//! GPUI control surfaces. Open devices only on request. A single, bounded
//! polling task exists while an input is active. No action can open a file,
//! arm an output, unlock the desk or change the configured destinations.
use super::*;
use freeshow_controls::{self as io, Action as A, Binding, Device, Midi, Signal};
use serde::{Deserialize, Serialize};
mod midi;
mod panel;
#[cfg(test)]
mod tests;

const MAX_ROUTES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Slot {
    show: String,
    layout: String,
    slide: String,
    index: usize,
}
impl Slot {
    fn of(show: &Show, index: usize) -> Self {
        Self {
            show: show.key.clone(),
            layout: show.layout().to_owned(),
            slide: show.cues[index].id.clone(),
            index,
        }
    }
    fn action(&self) -> A {
        A::Cue {
            show: self.show.clone(),
            layout: self.layout.clone(),
            slide: self.slide.clone(),
            index: self.index,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
enum Message {
    Midi(Midi),
    Osc(String),
}
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
struct Settings {
    bindings: Vec<Binding>,
    output: Vec<(Slot, Message)>,
    presets: bool,
}
impl Settings {
    fn read() -> Result<Self> {
        let path = home().join("controls.json");
        if !path.exists() {
            return Ok(Self {
                presets: true,
                ..Self::default()
            });
        }
        ensure!(
            path.metadata()?.len() <= 2 * 1024 * 1024,
            "Control map is too large"
        );
        let data: Self = serde_json::from_slice(&std::fs::read(path)?)?;
        ensure!(
            data.bindings.len() <= MAX_ROUTES && data.output.len() <= MAX_ROUTES,
            "Too many routes"
        );
        ensure!(
            data.bindings.iter().all(|b| b
                .midi_value
                .is_none_or(|v| v <= 127 && matches!(b.source, io::Source::Midi { .. }))),
            "Invalid MIDI mapping value"
        );
        Ok(data)
    }
}
#[derive(Clone, Copy, Debug)]
enum Button {
    Scan,
    NextDevice(bool),
    Connect(bool),
    ToggleOsc(bool),
    Learn,
    Target(i32),
    Remove(usize),
    RemoveOutput(usize),
    Presets,
    Send(bool),
    Assign(bool),
    Release,
    ExactValue,
    ReviewMidi(bool),
    AllowMidi(u64),
    RevokeMidi,
    DisarmMidi,
    Back,
}

pub(super) struct Panel {
    settings: Settings,
    inputs: Vec<Device>,
    outputs: Vec<Device>,
    selected: [usize; 2],
    input: Option<io::Input>,
    output: Option<io::Output>,
    receiver: Option<io::Listener>,
    sender: Option<io::Sender>,
    listen: Field,
    secret: Field,
    send_to: Field,
    midi_message: Field,
    _midi_change: Subscription,
    midi: midi::Access,
    exact: bool,
    osc_message: Field,
    target: usize,
    learning: Option<A>,
    polling: bool,
    incoming: bool,
    last: String,
    status: String,
}
impl Panel {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let (settings, status) = match Settings::read() {
            Ok(s) => (s, String::new()),
            Err(e) => (
                Settings::default(),
                format!("Control map could not load: {e}"),
            ),
        };
        let midi_message = field("control 1 7 100", "type channel number value", 1, w, cx);
        let change = cx.subscribe(
            &midi_message,
            |desk, _, event: &gpui_component::input::InputEvent, cx| {
                if matches!(event, gpui_component::input::InputEvent::Change)
                    && desk.page == "Controls"
                {
                    desk.controls.midi.review = None;
                    cx.notify();
                }
            },
        );
        Self {
            settings,
            status,
            inputs: vec![],
            outputs: vec![],
            selected: [0; 2],
            input: None,
            output: None,
            receiver: None,
            sender: None,
            listen: field("127.0.0.1:5505", "Local IP and port", 1, w, cx),
            secret: cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder("LAN session key")
            }),
            send_to: field("127.0.0.1:8080", "Destination", 1, w, cx),
            midi: Default::default(),
            exact: false,
            midi_message,
            _midi_change: change,
            osc_message: field("/freeshow/slide/next", "/address arguments", 1, w, cx),
            target: 0,
            learning: None,
            polling: false,
            incoming: false,
            last: String::new(),
        }
    }
    fn listening(&self) -> bool {
        self.receiver.is_some() || self.input.is_some()
    }
    fn persist(&mut self, change: impl FnOnce(&mut Settings)) -> Result<()> {
        let mut next = self.settings.clone();
        change(&mut next);
        ensure!(
            next.bindings.len() <= MAX_ROUTES && next.output.len() <= MAX_ROUTES,
            "Remove a mapping before adding another"
        );
        let bytes = serde_json::to_vec_pretty(&next)?;
        ensure!(bytes.len() <= 2 * 1024 * 1024, "Control map is too large");
        save(&home().join("controls.json"), &bytes)?;
        self.settings = next;
        Ok(())
    }
    fn messages(&self) -> Vec<Signal> {
        let mut events = vec![];
        if let Some(input) = &self.input {
            for _ in 0..16 {
                let Some(event) = input.poll() else {
                    break;
                };
                events.push(Signal::midi(&input.device.name, event));
            }
        }
        if let Some(osc) = &self.receiver {
            events.extend(osc.poll());
        }
        events
    }
    fn message(&self, osc: bool, cx: &App) -> Result<Message> {
        if osc {
            let line = value(&self.osc_message, cx);
            io::format_message(&line)?;
            Ok(Message::Osc(line))
        } else {
            Ok(Message::Midi(Midi::parse(&value(&self.midi_message, cx))?))
        }
    }
    fn send(&mut self, message: &Message) -> Result<()> {
        match message {
            Message::Midi(m) => self
                .output
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("Connect a MIDI output first"))?
                .send(*m),
            Message::Osc(line) => self
                .sender
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("Enable OSC output first"))?
                .send(line),
        }
    }
    fn on_take(&mut self, s: &Arc<Show>, index: usize) -> Result<()> {
        if self.incoming || (self.output.is_none() && self.sender.is_none()) {
            return Ok(());
        }
        let imported = self.approved_cue(s, index);
        if let Some(event) = imported {
            self.send(&Message::Midi(event))?;
        }
        if self.settings.output.is_empty() {
            return Ok(());
        }
        let active = Slot::of(s, index);
        let messages = self
            .settings
            .output
            .iter()
            .filter(|(slot, m)| {
                slot == &active
                    && match m {
                        Message::Midi(event) => self.output.is_some() && imported != Some(*event),
                        Message::Osc(_) => self.sender.is_some(),
                    }
            })
            .map(|(_, m)| m.clone())
            .collect::<Vec<_>>();
        for m in messages {
            self.send(&m)?;
        }
        Ok(())
    }
}

impl Desk {
    pub(super) fn emit_controls(&mut self, index: usize) {
        let show = &self.selection.project.shows[self.selection.show];
        if let Err(e) = self.controls.on_take(show, index) {
            self.status = format!("Control output failed • {e}");
        }
    }
    fn control_button(
        &mut self,
        button: Button,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.controls.status.clear();
        if matches!(
            button,
            Button::ReviewMidi(_) | Button::AllowMidi(_) | Button::RevokeMidi | Button::DisarmMidi
        ) {
            return self.midi_button(button, cx);
        }
        self.controls.midi.review = None;
        let slot = Slot::of(self.show(), self.selection.cue);
        let c = &mut self.controls;
        match button {
            Button::Back => {
                c.learning = None;
                self.handle(Page("Settings"), w, cx);
                return Ok(());
            }
            Button::ReviewMidi(_)
            | Button::AllowMidi(_)
            | Button::RevokeMidi
            | Button::DisarmMidi => unreachable!(),
            Button::ExactValue => {
                c.learning = None;
                c.exact = !c.exact;
            }
            Button::Scan => {
                let (inputs, outputs) = io::discover()?;
                c.inputs = inputs;
                c.outputs = outputs;
                c.selected = [0; 2];
                c.status = format!("{} inputs • {} outputs", c.inputs.len(), c.outputs.len());
            }
            Button::NextDevice(out) => {
                let ports = if out { &c.outputs } else { &c.inputs };
                ensure!(!ports.is_empty(), "Scan MIDI devices first");
                c.selected[out as usize] = (c.selected[out as usize] + 1) % ports.len();
            }
            Button::Connect(false) => {
                if c.input.take().is_none() {
                    ensure!(!self.locked, "Output is locked");
                    let device = c
                        .inputs
                        .get(c.selected[0])
                        .ok_or_else(|| anyhow::anyhow!("Scan and select a MIDI input"))?;
                    c.input = Some(io::Input::open(device)?);
                }
            }
            Button::Connect(true) => {
                c.midi.clear();
                if let Some(mut output) = c.output.take() {
                    output.release()?;
                } else {
                    ensure!(!self.locked, "Output is locked");
                    let device = c
                        .outputs
                        .get(c.selected[1])
                        .ok_or_else(|| anyhow::anyhow!("Scan and select a MIDI output"))?;
                    c.output = Some(io::Output::open(device)?);
                }
            }
            Button::ToggleOsc(false) => {
                if c.receiver.take().is_none() {
                    let receiver =
                        io::Listener::open(&value(&c.listen, cx), &value(&c.secret, cx))?;
                    ensure!(
                        c.sender
                            .as_ref()
                            .is_none_or(|s| s.address != receiver.address),
                        "Choose separate OSC input and output addresses"
                    );
                    c.receiver = Some(receiver);
                }
            }
            Button::ToggleOsc(true) => {
                if c.sender.take().is_none() {
                    let sender = io::Sender::open(&value(&c.send_to, cx))?;
                    ensure!(
                        c.receiver
                            .as_ref()
                            .is_none_or(|r| r.address != sender.address),
                        "Choose separate OSC input and output addresses"
                    );
                    c.sender = Some(sender);
                }
            }
            Button::Presets => c.persist(|s| s.presets = !s.presets)?,
            Button::Target(d) => {
                c.learning = None;
                c.target = (c.target as i32 + d).rem_euclid(panel::TARGETS.len() as i32) as usize;
            }
            Button::Learn => {
                if c.learning.take().is_none() {
                    ensure!(c.listening(), "Connect a MIDI or OSC input before learning");
                    c.learning = Some(
                        panel::TARGETS[c.target]
                            .1
                            .clone()
                            .unwrap_or_else(|| slot.action()),
                    );
                }
            }
            Button::Remove(i) => {
                ensure!(i < c.settings.bindings.len(), "Mapping has changed");
                c.persist(|s| {
                    s.bindings.remove(i);
                })?;
            }
            Button::RemoveOutput(i) => {
                ensure!(i < c.settings.output.len(), "Output has changed");
                c.persist(|s| {
                    s.output.remove(i);
                })?;
            }
            Button::Assign(osc) => {
                let message = c.message(osc, cx)?;
                c.persist(|s| {
                    s.output
                        .retain(|(key, old)| *key != slot || matches!(old, Message::Osc(_)) != osc);
                    s.output.push((slot, message));
                })?;
                c.status = "Saved. Connect the output to enable this cue.".into();
            }
            Button::Send(osc) => {
                ensure!(!self.locked, "Output is locked");
                let message = c.message(osc, cx)?;
                c.send(&message)?;
                c.status = "Sent".into();
            }
            Button::Release => {
                if let Some(device) = &mut c.output {
                    device.release()?;
                    c.status = "Tracked notes released".into();
                }
            }
        }
        if !c.listening() {
            c.learning = None;
        }
        if c.listening() && !c.polling {
            c.polling = true;
            cx.spawn_in(w, async move |this, cx| {
                loop {
                    Timer::after(Duration::from_millis(16)).await;
                    if !this
                        .update_in(cx, |d, w, cx| d.poll_controls(w, cx))
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        Ok(())
    }
    fn poll_controls(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.controls.listening() {
            self.controls.polling = false;
            return false;
        }
        if self.page != "Controls" {
            self.controls.learning = None;
        }
        let mut repaint = false;
        for signal in self.controls.messages() {
            let c = &mut self.controls;
            if self.page == "Controls" {
                c.last = if let Some(event) = signal.midi {
                    midi::describe(event)
                } else {
                    signal.source.to_string()
                };
                repaint = true;
            }
            if let Some(action) = c.learning.take() {
                let midi_value = signal
                    .midi
                    .filter(|e| c.exact && e.kind != io::Kind::Program)
                    .map(|e| e.value);
                let result = c.persist(|s| {
                    s.bindings
                        .retain(|b| b.source != signal.source || b.midi_value != midi_value);
                    s.bindings.push(Binding {
                        source: signal.source,
                        midi_value,
                        action,
                    });
                });
                c.status = match result {
                    Ok(()) => "Mapping saved".into(),
                    Err(e) => e.to_string(),
                };
                // Do not also execute packets from the same learning burst.
                break;
            }
            if self.locked || self.page == "Edit" {
                continue;
            }
            let mapped = signal.resolve(&c.settings.bindings, false);
            let action = mapped
                .or_else(|| self.show_midi(&signal))
                .or_else(|| signal.resolve(&[], self.controls.settings.presets));
            let Some(action) = action else {
                continue;
            };
            let event = crate::action_history::Event::signal(&signal.source, &action);
            self.controls.incoming = true;
            let result = self.apply_control(action, w, cx);
            self.controls.incoming = false;
            if let Err(e) = result {
                self.status = e.to_string();
            } else {
                self.macros.history.record(event);
            }
            repaint = true;
        }
        if repaint {
            self.sync(cx);
        }
        true
    }
    fn show_midi(&self, signal: &Signal) -> Option<A> {
        let io::Source::Midi { device, .. } = &signal.source else {
            return None;
        };
        let sample = signal.midi?;
        let show = self.show();
        let actions = show.data["midi"].as_object()?;
        for (key, action) in actions {
            if !io::matches_action(action, device, sample) {
                continue;
            }
            let index = show.cues.iter().position(|cue| {
                !cue.disabled && show.options(cue)["actions"]["receiveMidi"] == key.as_str()
            });
            if let Some(i) = index {
                return Some(A::GoTo(i));
            }
        }
        None
    }
    pub(crate) fn apply_control(
        &mut self,
        action: A,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.locked || self.page == "Edit" {
            return Ok(());
        }
        use freeshow_media::Control as Media;
        let select =
            |i: Option<usize>| i.ok_or_else(|| anyhow::anyhow!("Control target unavailable"));
        let shows = &self.selection.project.shows;
        let cmd = match action {
            A::Next => Move(1),
            A::Previous => Move(-1),
            A::NextShow => Select(self.selection.show.saturating_add(1).min(shows.len() - 1)),
            A::PreviousShow => Select(self.selection.show.saturating_sub(1)),
            A::ProjectItem(i) => Select(i),
            A::NextGroup => {
                let current = self.cue().index;
                Take(select(
                    self.show()
                        .cues
                        .iter()
                        .position(|c| c.index > current && !c.disabled),
                )?)
            }
            A::GoTo(index) => Take(index),
            A::Group(key) => Take(select(
                self.show()
                    .cues
                    .iter()
                    .position(|c| c.id == key && !c.disabled),
            )?),
            A::NamedSlide(name) => {
                Take(select(self.show().cues.iter().position(|c| {
                    c.group.eq_ignore_ascii_case(&name) && !c.disabled
                }))?)
            }
            A::NamedShow(name) => Select(select(
                shows
                    .iter()
                    .position(|s| s.name().eq_ignore_ascii_case(&name)),
            )?),
            A::Show { key, start } => {
                let i = select(shows.iter().position(|s| s.key == key))?;
                if start {
                    let n = select(shows[i].cues.iter().position(|c| !c.disabled))?;
                    self.execute(Select(i), w, cx)?;
                    Take(n)
                } else {
                    Select(i)
                }
            }
            A::Cue {
                show,
                layout,
                slide,
                index,
            } => {
                let i = select(
                    shows
                        .iter()
                        .position(|s| s.key == show && s.layout() == layout),
                )?;
                ensure!(
                    shows[i]
                        .cues
                        .get(index)
                        .is_some_and(|c| c.id == slide && !c.disabled),
                    "Slide moved. Learn the mapping again."
                );
                if i != self.selection.show {
                    self.execute(Select(i), w, cx)?;
                }
                Take(index)
            }
            A::ClearAll => Clear("All"),
            A::ClearSlide => {
                self.screen.hide_text = true;
                return Ok(());
            }
            A::ClearBackground => {
                self.stop_motion(cx);
                self.screen.hide_bg = true;
                return Ok(());
            }
            A::ClearOverlays => Clear("Overlays"),
            A::ClearAudio => Clear("Audio"),
            A::ClearNextTimer => {
                self.screen.advance = None;
                self.advance_on_end = false;
                return Ok(());
            }
            A::ClearDrawing => Erase,
            A::StartTimer => StartTimer,
            A::StopTimers => return self.planner.remote(&mut self.screen, "stop_timers", ""),
            A::Timer { action, key } => {
                return self.planner.remote(&mut self.screen, &action, &key);
            }
            A::Countdown(seconds) => {
                ensure!(seconds <= 86400, "Countdown out of range");
                self.screen.advance =
                    (seconds > 0).then(|| Instant::now() + Duration::from_secs(seconds));
                return Ok(());
            }
            A::Overlay(i) => {
                ensure!(i < self.project().overlays.len(), "Overlay unavailable");
                Overlay(i)
            }
            A::VideoSeek(ms) => Playback(true, Media::Seek(ms)),
            A::VideoToggle | A::VideoLoop | A::VideoMute => {
                let Some(decoder) = &self.decoder else {
                    return Ok(());
                };
                let status = decoder.0.status();
                let command = match action {
                    A::VideoLoop => Media::Repeat(!status.repeat),
                    A::VideoMute => Media::Mute(!status.muted),
                    _ => Media::Pause(!status.paused && !status.ended),
                };
                Playback(true, command)
            }
            A::AudioPause => Playback(false, Media::Pause(true)),
            A::AudioResume => Playback(false, Media::Pause(false)),
            A::AudioSeek(ms) => Playback(false, Media::Seek(ms)),
            A::AudioVolume(v) => Playback(false, Media::Volume(v)),
            A::AudioMute => {
                let Some(player) = &self.player.0 else {
                    return Ok(());
                };
                Playback(false, Media::Mute(!player.status().muted))
            }
        };
        if let Select(i) = cmd {
            ensure!(i < self.project().shows.len(), "Project item unavailable");
        }
        if let Take(i) = cmd {
            ensure!(
                self.show().cues.get(i).is_some_and(|c| !c.disabled),
                "Slide unavailable"
            );
        }
        self.execute(cmd, w, cx)
    }
}

#[cfg(test)]
impl Desk {
    /// GPUI operator exercise. Run only with operator::DATA pointing to a
    /// temporary project and with two enabled slides followed by a disabled one.
    pub(super) fn controls_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use std::net::UdpSocket;
        assert!(crate::operator::DATA.get().is_some());
        self.handle(Page("Controls"), w, cx);
        self.handle(Take(0), w, cx);

        let port = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = port.local_addr().unwrap().to_string();
        drop(port);
        self.controls
            .listen
            .update(cx, |f, cx| f.set_value(addr.clone(), w, cx));
        self.control_button(Button::ToggleOsc(false), w, cx)
            .unwrap();
        let send = io::Sender::open(&addr).unwrap();
        let deliver = |d: &mut Desk, line: &str, w: &mut Window, cx: &mut Context<Desk>| {
            d.controls.last.clear();
            send.send(line).unwrap();
            let deadline = Instant::now() + Duration::from_secs(1);
            loop {
                assert!(d.poll_controls(w, cx));
                if !d.controls.last.is_empty() {
                    break;
                }
                assert!(Instant::now() < deadline, "OSC event missed");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        self.control_button(Button::Learn, w, cx).unwrap();
        deliver(self, "/pedal", w, cx);
        assert_eq!(Settings::read().unwrap().bindings.len(), 1);
        assert_eq!(self.selection.cue, 0);
        self.handle(Lock, w, cx);
        deliver(self, "/pedal", w, cx);
        assert_eq!(self.selection.cue, 0);
        self.handle(Lock, w, cx);
        deliver(self, "/freeshow/slide/2", w, cx);
        assert_eq!(self.selection.cue, 0);
        deliver(self, "/pedal", w, cx);
        assert_eq!(self.selection.cue, 1);

        let capture = UdpSocket::bind("127.0.0.1:0").unwrap();
        capture
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let addr = capture.local_addr().unwrap().to_string();
        self.controls
            .send_to
            .update(cx, |f, cx| f.set_value(addr, w, cx));
        self.control_button(Button::ToggleOsc(true), w, cx).unwrap();
        self.control_button(Button::Assign(true), w, cx).unwrap();
        assert_eq!(Settings::read().unwrap().output.len(), 1);
        self.handle(Take(1), w, cx);
        let mut bytes = [0; 256];
        let n = capture.recv(&mut bytes).unwrap();
        assert_eq!(
            &bytes[..n],
            io::format_message("/freeshow/slide/next").unwrap()
        );
        deliver(self, "/freeshow/slide/1", w, cx);
        capture.set_nonblocking(true).unwrap();
        assert_eq!(
            capture.recv(&mut bytes).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );

        for cmd in [
            Button::ToggleOsc(false),
            Button::ToggleOsc(true),
            Button::Remove(0),
            Button::RemoveOutput(0),
        ] {
            self.control_button(cmd, w, cx).unwrap();
        }
        let stored = Settings::read().unwrap();
        assert!(stored.bindings.is_empty() && stored.output.is_empty());
        self.handle(Page("Edit"), w, cx);
        self.apply_control(A::GoTo(0), w, cx).unwrap();
        assert_eq!(self.selection.cue, 1);
        self.handle(Page("Show"), w, cx);
        self.status.clear();
    }
}
