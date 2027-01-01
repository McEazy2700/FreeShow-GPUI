use crate::Action;
use anyhow::{Context, Result, ensure};
use midir::{MidiInput, MidiInputConnection, MidiOutput};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    sync::mpsc::{Receiver, sync_channel},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    NoteOn,
    NoteOff,
    Control,
    Program,
}
impl Kind {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "noteon" => Self::NoteOn,
            "noteoff" => Self::NoteOff,
            "control" | "cc" => Self::Control,
            "program" | "programchange" => Self::Program,
            _ => return None,
        })
    }
    pub(super) fn keys(self) -> (&'static str, &'static str) {
        match self {
            Self::Control => ("controller", "value"),
            Self::Program => ("program", "value"),
            _ => ("note", "velocity"),
        }
    }
}
impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoteOn => "Note on",
            Self::NoteOff => "Note off",
            Self::Control => "CC",
            Self::Program => "Program",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Midi {
    pub kind: Kind,
    pub channel: u8,
    pub number: u8,
    pub value: u8,
}
impl Midi {
    pub fn decode(raw: &[u8]) -> Option<Self> {
        let (&status, data) = raw.split_first()?;
        if data.iter().any(|&n| n >= 128) {
            return None;
        }
        let channel = (status & 0xf) + 1;
        let kind = match (status >> 4, data) {
            (0x9, [_, 0]) | (0x8, [_, _]) => Kind::NoteOff,
            (0x9, [_, _]) => Kind::NoteOn,
            (0xb, [_, _]) => Kind::Control,
            (0xc, [_]) => Kind::Program,
            _ => return None,
        };
        Some(Self {
            kind,
            channel,
            number: data[0],
            value: data.get(1).copied().unwrap_or(0),
        })
    }
    pub fn bytes(self) -> Result<Vec<u8>> {
        let (packet, len) = self.packet()?;
        Ok(packet[..len].to_vec())
    }
    fn packet(self) -> Result<([u8; 3], usize)> {
        ensure!((1..=16).contains(&self.channel), "Channel must be 1–16");
        ensure!(
            self.number <= 127 && self.value <= 127,
            "MIDI values must be 0–127"
        );
        let ch = self.channel - 1;
        Ok(match self.kind {
            Kind::NoteOn => ([0x90 | ch, self.number, self.value], 3),
            Kind::NoteOff => ([0x80 | ch, self.number, self.value], 3),
            Kind::Control => ([0xb0 | ch, self.number, self.value], 3),
            Kind::Program => ([0xc0 | ch, self.number, 0], 2),
        })
    }
    pub fn parse(command: &str) -> Result<Self> {
        let mut words = command.split_ascii_whitespace();
        let kind = words
            .next()
            .and_then(Kind::parse)
            .context("Use noteon, noteoff, control or program")?;
        let channel = words.next().context("Missing MIDI channel")?.parse()?;
        let number = words
            .next()
            .context("Missing note or controller")?
            .parse()?;
        let value = if kind == Kind::Program {
            0
        } else {
            words.next().context("Missing MIDI value")?.parse()?
        };
        ensure!(words.next().is_none(), "Too many MIDI values");
        let event = Self {
            kind,
            channel,
            number,
            value,
        };
        event.packet()?;
        Ok(event)
    }
    pub fn from_show(data: &Value) -> Option<Self> {
        if data["enabled"] == false || data["midiEnabled"] == false {
            return None;
        }
        let v = if data["midi"].is_object() {
            &data["midi"]
        } else {
            data
        };
        let kind = Kind::parse(v["type"].as_str()?)?;
        let (key, field) = kind.keys();
        let num = |name: &str| u8::try_from(v["values"][name].as_u64()?).ok();
        let event = Self {
            kind,
            channel: num("channel")?,
            number: num(key)?,
            value: if kind == Kind::Program {
                0
            } else {
                num(field)?
            },
        };
        event.packet().ok()?;
        Some(event)
    }
    pub fn preset(self) -> Option<Action> {
        if self.kind != Kind::NoteOn || self.value == 0 {
            return None;
        }
        let index = self.value.saturating_sub(1) as usize;
        Some(match (self.channel, self.number) {
            (1, 0) => Action::Next,
            (1, 1) => Action::Previous,
            (1, 2) => Action::NextShow,
            (1, 3) => Action::PreviousShow,
            (1, 4) => Action::NextGroup,
            (3, 0) => Action::ClearAll,
            (3, 1) => Action::ClearBackground,
            (3, 2) => Action::ClearSlide,
            (3, 3) => Action::ClearOverlays,
            (3, 4) => Action::ClearAudio,
            (3, 5) => Action::ClearNextTimer,
            (5, 1) => Action::ProjectItem(index),
            (5, 2) => Action::GoTo(index),
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}
pub fn discover() -> Result<(Vec<Device>, Vec<Device>)> {
    let input = MidiInput::new("FreeShow scan")?;
    let output = MidiOutput::new("FreeShow scan")?;
    Ok((
        input
            .ports()
            .iter()
            .filter_map(|p| {
                Some(Device {
                    id: p.id(),
                    name: input.port_name(p).ok()?,
                })
            })
            .collect(),
        output
            .ports()
            .iter()
            .filter_map(|p| {
                Some(Device {
                    id: p.id(),
                    name: output.port_name(p).ok()?,
                })
            })
            .collect(),
    ))
}

pub struct Input {
    _connection: MidiInputConnection<()>,
    events: Receiver<Midi>,
    pub device: Device,
}
impl Input {
    pub fn open(device: &Device) -> Result<Self> {
        let input = MidiInput::new("FreeShow input")?;
        let port = input
            .ports()
            .into_iter()
            .find(|p| p.id() == device.id && input.port_name(p).ok().as_ref() == Some(&device.name))
            .context("MIDI input disconnected. Scan again.")?;
        let (tx, events) = sync_channel(64);
        let connection = input
            .connect(
                &port,
                "FreeShow",
                move |_, bytes, _| {
                    if let Some(e) = Midi::decode(bytes) {
                        let _ = tx.try_send(e);
                    }
                },
                (),
            )
            .map_err(|e| anyhow::anyhow!("Cannot open MIDI input: {e}"))?;
        Ok(Self {
            _connection: connection,
            events,
            device: device.clone(),
        })
    }
    pub fn poll(&self) -> Option<Midi> {
        self.events.try_recv().ok()
    }
}
type WritePacket = Box<dyn FnMut(&[u8]) -> Result<()> + Send>;
pub struct Output {
    write: WritePacket,
    pub device: Device,
    held: BTreeSet<(u8, u8)>,
}
impl Output {
    pub fn open(device: &Device) -> Result<Self> {
        let output = MidiOutput::new("FreeShow output")?;
        let port = output
            .ports()
            .into_iter()
            .find(|p| {
                p.id() == device.id && output.port_name(p).ok().as_ref() == Some(&device.name)
            })
            .context("MIDI output disconnected. Scan again.")?;
        let mut connection = output
            .connect(&port, "FreeShow")
            .map_err(|e| anyhow::anyhow!("Cannot open MIDI output: {e}"))?;
        Ok(Self::with_writer(device.clone(), move |packet| {
            connection.send(packet)?;
            Ok(())
        }))
    }
    /// Route through the same validation, encoding and held-note logic with
    /// an in-process packet writer. The writer receives one message per call.
    pub fn with_writer(
        device: Device,
        write: impl FnMut(&[u8]) -> Result<()> + Send + 'static,
    ) -> Self {
        Self {
            write: Box::new(write),
            device,
            held: Default::default(),
        }
    }
    pub fn send(&mut self, m: Midi) -> Result<()> {
        let (packet, len) = m.packet()?;
        (self.write)(&packet[..len])?;
        let key = (m.channel, m.number);
        match (m.kind, m.value) {
            (Kind::NoteOn, 0) | (Kind::NoteOff, _) => {
                self.held.remove(&key);
            }
            (Kind::NoteOn, _) => {
                self.held.insert(key);
            }
            _ => {}
        }
        Ok(())
    }
    pub fn held(&self) -> usize {
        self.held.len()
    }
    pub fn release(&mut self) -> Result<()> {
        // Never send a global panic on channels owned by other software.
        // Keep failed releases tracked for a retry on Notes off or close.
        self.held
            .retain(|&(channel, note)| (self.write)(&[0x80 | (channel - 1), note, 0]).is_err());
        ensure!(
            self.held.is_empty(),
            "Some notes could not be released. Check the output device."
        );
        Ok(())
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_channel_and_data_extreme_round_trips() {
        for channel in 1..=16 {
            for kind in [Kind::NoteOn, Kind::NoteOff, Kind::Control, Kind::Program] {
                for number in [0, 1, 64, 127] {
                    for value in [0, 1, 64, 127] {
                        let event = Midi {
                            kind,
                            channel,
                            number,
                            value,
                        };
                        let decoded = Midi::decode(&event.bytes().unwrap()).unwrap();
                        let expected = match (kind, value) {
                            (Kind::NoteOn, 0) => Midi {
                                kind: Kind::NoteOff,
                                ..event
                            },
                            (Kind::Program, _) => Midi { value: 0, ..event },
                            _ => event,
                        };
                        assert_eq!(decoded, expected);
                    }
                }
            }
        }
    }
    #[test]
    fn does_not_treat_release_as_advance() {
        assert_eq!(Midi::decode(&[0x90, 0, 0]).unwrap().preset(), None);
        assert_eq!(
            Midi::decode(&[0x90, 0, 127]).unwrap().preset(),
            Some(Action::Next)
        );
        assert_eq!(
            Midi::decode(&[0x94, 2, 1]).unwrap().preset(),
            Some(Action::GoTo(0))
        );
        assert_eq!(
            Midi::decode(&[0x94, 2, 127]).unwrap().preset(),
            Some(Action::GoTo(126))
        );
        assert_eq!(
            Midi::decode(&[0x92, 5, 127]).unwrap().preset(),
            Some(Action::ClearNextTimer)
        );
    }
    #[test]
    fn show_outputs_use_the_configured_channels_and_reject_invalid_values() {
        let mut data =
            serde_json::json!({"type":"noteon","values":{"channel":16,"note":10,"velocity":126}});
        let event = Midi::from_show(&data).unwrap();
        assert_eq!(event.bytes().unwrap(), [0x9f, 10, 126]);
        assert_eq!(
            Midi::from_show(&serde_json::json!({"midi":data})),
            Some(event)
        );
        data["enabled"] = false.into();
        assert!(Midi::from_show(&data).is_none());
        data["enabled"] = true.into();
        for invalid in [-1, 128, 256] {
            data["values"]["velocity"] = invalid.into();
            assert!(Midi::from_show(&data).is_none());
        }
        assert_eq!(
            Midi::parse("program 2 127").unwrap().bytes().unwrap(),
            [0xc1, 127]
        );
    }
    #[test]
    fn rejects_bad_messages() {
        for raw in [
            &[][..],
            &[0xf8],
            &[0x90, 20],
            &[0x90, 128, 1],
            &[0xc0, 22, 0],
            &[0, 1, 1],
        ] {
            assert!(Midi::decode(raw).is_none());
        }
        for line in [
            "control 0 2 1",
            "noteon 17 2 1",
            "noteon 1 1 200",
            "cc 1 12",
            "program 4 2 3",
            "bad",
        ] {
            assert!(Midi::parse(line).is_err());
        }
        assert_eq!(
            Midi::parse("cc 1 12 0").unwrap().bytes().unwrap(),
            vec![0xb0, 12, 0]
        );
    }
}
