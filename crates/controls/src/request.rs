//! FreeShow's send_midi payload represents a single MIDI channel message.
//! Parsing never enumerates, selects or opens devices.
use super::{Kind, Midi};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiRequest {
    pub output: Option<String>,
    pub event: Midi,
}
impl MidiRequest {
    pub fn parse(data: &Value) -> Result<Self> {
        let object = data.as_object().context("Expected a MIDI message")?;
        ensure!(
            data["action"] == "send_midi"
                && object.keys().all(|k| matches!(
                    k.as_str(),
                    "action" | "output" | "type" | "values" | "defaultValues"
                ))
                && data.get("defaultValues").is_none_or(|v| v == false),
            "Invalid MIDI request fields"
        );
        let output = object
            .get("output")
            .map(|label| -> Result<String> {
                let s = label.as_str().context("Expected output name")?;
                ensure!(
                    !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control),
                    "Invalid output name"
                );
                Ok(s.to_owned())
            })
            .transpose()?;
        let kind = match object.get("type") {
            None => Kind::NoteOn,
            Some(k) if k == "noteon" => Kind::NoteOn,
            Some(k) if k == "noteoff" => Kind::NoteOff,
            Some(k) if k == "control" => Kind::Control,
            _ => anyhow::bail!("Expected noteon, noteoff or control"),
        };
        let values = data["values"].as_object().context("Expected MIDI values")?;
        let (number, value) = kind.keys();
        ensure!(values.len() == 3, "Expected three MIDI fields");
        let read = |key: &str| {
            values
                .get(key)
                .and_then(Value::as_u64)
                .and_then(|n| u8::try_from(n).ok())
                .context("Expected integer MIDI fields")
        };
        let event = Midi {
            kind,
            channel: read("channel")?,
            number: read(number)?,
            value: read(value)?,
        };
        event.bytes()?;
        Ok(Self { output, event })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Binding, Device, Output, Signal};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn real_messages_pass_through_same_port_writer_and_release_only_held_notes() {
        let tape = Arc::new(Mutex::new(Vec::new()));
        let sink = tape.clone();
        let mut out = Output::with_writer(
            Device {
                id: "dummy".into(),
                name: "Test".into(),
            },
            move |packet| {
                sink.lock().unwrap().push(packet.to_vec());
                Ok(())
            },
        );
        for req in [
            json!({"action":"send_midi","type":"control","values":{"controller":119,"channel":1,"value":0}}),
            json!({"action":"send_midi","output":"Test","type":"noteon","values":{"channel":16,"note":45,"velocity":87}}),
            json!({"action":"send_midi","type":"noteoff","values":{"channel":16,"note":45,"velocity":12}}),
            json!({"action":"send_midi","values":{"channel":3,"note":0,"velocity":127}}),
            json!({"action":"send_midi","values":{"channel":3,"note":0,"velocity":0}}),
            json!({"action":"send_midi","values":{"channel":4,"note":127,"velocity":1}}),
        ] {
            out.send(MidiRequest::parse(&req).unwrap().event).unwrap();
        }
        assert_eq!(out.held(), 1);
        drop(out);
        assert_eq!(
            tape.lock().unwrap().as_slice(),
            &[
                [0xb0u8, 119, 0],
                [0x9f, 45, 87],
                [0x8f, 45, 12],
                [0x92, 0, 127],
                [0x92, 0, 0],
                [0x93, 127, 1],
                [0x83, 127, 0]
            ]
        );
    }
    #[test]
    fn malformed_fields_never_turn_into_a_default_message() {
        let valid = json!({"action":"send_midi","values":{"channel":16,"note":0,"velocity":1}});
        for bad in [
            json!(0),
            json!(-1),
            json!(17),
            json!(256),
            json!(1.5),
            json!("1"),
            json!(true),
            Value::Null,
        ] {
            let mut req = valid.clone();
            req["values"]["channel"] = bad;
            assert!(MidiRequest::parse(&req).is_err());
        }
        for patch in [
            json!({"type":"program"}),
            json!({"type":"control"}),
            json!({"type":"sysex"}),
            json!({"output":" \n"}),
            json!({"output":false}),
            json!({"output":"x".repeat(257)}),
            json!({"raw":[0x90,1,2]}),
            json!({"defaultValues":true}),
            json!({"values":null}),
            json!({"values":{"channel":1,"note":128,"velocity":1}}),
            json!({"values":{"channel":1,"note":0,"velocity":-1}}),
            json!({"values":{"channel":1,"note":1,"velocity":44,"controller":1}}),
        ] {
            let mut req = valid.clone();
            req.as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(MidiRequest::parse(&req).is_err());
        }
    }
    #[test]
    fn failed_transmissions_do_not_add_held_notes_and_failed_releases_retry() {
        let mut n = 0;
        let mut out = Output::with_writer(
            Device {
                id: "x".into(),
                name: "Dummy".into(),
            },
            move |_| {
                n += 1;
                ensure!(n % 2 == 0, "Simulated failure");
                Ok(())
            },
        );
        let e = Midi::parse("noteon 1 12 100").unwrap();
        assert!(out.send(e).is_err());
        assert_eq!(out.held(), 0);
        out.send(e).unwrap();
        assert!(out.release().is_err());
        assert_eq!(out.held(), 1);
        out.release().unwrap();
        assert_eq!(out.held(), 0);
    }
    #[test]
    fn exact_value_takes_priority_over_old_wildcard_and_zero_is_distinct() {
        let signal = |v| Signal::midi("pedal", Midi::decode(&[0xb1, 11, v]).unwrap());
        let source = signal(0).source;
        let old: Binding =
            serde_json::from_value(json!({"source":source,"action":"Previous"})).unwrap();
        let exact = Binding {
            source,
            midi_value: Some(0),
            action: Action::Next,
        };
        for map in [[old.clone(), exact.clone()], [exact, old]] {
            assert_eq!(signal(0).resolve(&map, false), Some(Action::Next));
            assert_eq!(signal(127).resolve(&map, false), Some(Action::Previous));
        }
    }
}
