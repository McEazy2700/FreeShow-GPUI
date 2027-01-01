use super::{Button, Desk, Device, Midi, io, midi};
use crate::Cmd::{Lock, Page};
use gpui::{Context, Window};
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

#[test]
fn preview_and_release_are_explicit() {
    let description = midi::describe(Midi::parse("noteon 16 77 0").unwrap());
    assert!(description.contains("release") && description.contains("9F 4D 00"));
    assert!(midi::describe(Midi::parse("control 1 7 0").unwrap()).contains("B0 07 00"));
}

impl Desk {
    pub(crate) fn exercise_midi_desk(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        secret: &str,
    ) {
        assert!(crate::operator::DATA.get().is_some());
        self.handle(Page("Controls"), w, cx);
        assert!(self.api_running());
        assert!(self.controls.input.is_none() && self.controls.output.is_none());
        assert!(
            self.control_button(Button::ReviewMidi(false), w, cx)
                .is_err()
        );
        let tape = Arc::new(Mutex::new(Vec::new()));
        let sink = tape.clone();
        self.controls.output = Some(io::Output::with_writer(
            Device {
                id: "stub".into(),
                name: "Mock".into(),
            },
            move |bytes| {
                sink.lock().unwrap().push(bytes.to_vec());
                Ok(())
            },
        ));
        let set = |d: &mut Self, s: &str, w: &mut Window, cx: &mut Context<Self>| {
            d.controls
                .midi_message
                .update(cx, |f, cx| f.set_value(s.to_owned(), w, cx));
        };
        let approve = |d: &mut Self, cue: bool, w: &mut Window, cx: &mut Context<Self>| {
            d.control_button(Button::ReviewMidi(cue), w, cx).unwrap();
            let serial = d.controls.midi.review.as_ref().unwrap().serial;
            d.control_button(Button::AllowMidi(serial), w, cx).unwrap();
        };
        let data = json!({"action":"send_midi","type":"control","output":"Mock","values":{"channel":16,"controller":19,"value":127}});
        set(self, "control 16 19 127", w, cx);
        assert!(!self.midi_attempt(&data, Instant::now(), w, cx));
        let prior = Instant::now();
        approve(self, false, w, cx);
        assert!(!self.midi_attempt(&data, prior, w, cx));
        assert!(!self.midi_attempt(&data, Instant::now(), w, cx));
        let mut different = data.clone();
        different["output"] = json!("Other");
        approve(self, false, w, cx);
        assert!(!self.midi_attempt(&different, Instant::now(), w, cx));
        let mut different = data.clone();
        different["values"]["value"] = json!(0);
        approve(self, false, w, cx);
        assert!(!self.midi_attempt(&different, Instant::now(), w, cx));
        approve(self, false, w, cx);
        self.handle(Lock, w, cx);
        self.handle(Lock, w, cx);
        assert!(!self.midi_attempt(&data, Instant::now(), w, cx));
        approve(self, false, w, cx);
        self.handle(Page("Show"), w, cx);
        self.handle(Page("Controls"), w, cx);
        assert!(!self.midi_attempt(&data, Instant::now(), w, cx));
        approve(self, false, w, cx);
        set(self, "control 16 19 12", w, cx);
        assert!(!self.midi_attempt(&data, Instant::now(), w, cx));
        set(self, "control 16 19 127", w, cx);
        approve(self, false, w, cx);
        self.control_button(Button::RevokeMidi, w, cx).unwrap();
        assert!(!self.midi_attempt(&data, Instant::now(), w, cx));
        assert!(tape.lock().unwrap().is_empty());
        approve(self, false, w, cx);
        assert!(self.api_request(&data, w, cx).is_err());
        self.midi_post(&data, w, cx, secret);
        assert!(!self.midi_attempt(&data, Instant::now(), w, cx));
        assert_eq!(tape.lock().unwrap().as_slice(), &[vec![0xbf, 19, 127]]);

        // The approved cue follows a specific show instance and occurrence.
        // Another document with the same public IDs has no permission.
        let i = self.selection.show;
        let n = self.selection.cue;
        let original = self.project().shows[i].clone();
        let mut copy = (*original).clone();
        copy.data["midi"]["event"] = json!({"midi":{"output":"Mock","type":"noteon","values":{"channel":10,"note":39,"velocity":1}}});
        let index = copy.cues[n].index;
        copy.order()[index]["actions"]["sendMidi"] = json!("event");
        let document = Arc::new(copy);
        self.selection.project.shows[i] = document.clone();
        self.emit_controls(n);
        assert_eq!(tape.lock().unwrap().len(), 1);
        approve(self, true, w, cx);
        self.controls.incoming = true;
        self.emit_controls(n);
        self.controls.incoming = false;
        self.selection.project.shows[i] = Arc::new((*document).clone());
        self.emit_controls(n);
        assert_eq!(tape.lock().unwrap().len(), 1);
        self.selection.project.shows[i] = document;
        self.emit_controls(n);
        assert_eq!(tape.lock().unwrap()[1], [0x99, 39, 1]);
        self.control_button(Button::DisarmMidi, w, cx).unwrap();
        self.emit_controls(n);
        assert_eq!(tape.lock().unwrap().len(), 2);
        self.selection.project.shows[i] = original;
        approve(self, false, w, cx);
        self.control_button(Button::Connect(true), w, cx).unwrap(); // disconnect the stub
        assert!(!self.midi_attempt(&data, Instant::now(), w, cx));
        assert!(self.controls.output.is_none() && self.controls.midi.review.is_none());
        assert_eq!(tape.lock().unwrap()[2], [0x89, 39, 0]);
        assert_eq!(tape.lock().unwrap().len(), 3);
        set(self, "control 1 7 100", w, cx);
        self.controls.status.clear();
        self.handle(Page("Show"), w, cx);
    }
}
