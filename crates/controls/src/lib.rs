//! Native control surfaces. No open devices or network listeners until selected
//! by the operator. The presentation application owns all action dispatch.
mod midi;
pub mod spotify;
mod request;
pub use request::MidiRequest;
// Dedicated timecode ports use the same MIDI backend.
pub use midir;
mod osc;

pub use midi::{Device, Input, Kind, Midi, Output, discover};
pub use osc::{Listener, Sender, format_message};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Action {
    Next,
    Previous,
    NextShow,
    PreviousShow,
    NextGroup,
    GoTo(usize),
    ProjectItem(usize),
    Show {
        key: String,
        start: bool,
    },
    NamedShow(String),
    Group(String),
    NamedSlide(String),
    ClearAll,
    ClearSlide,
    ClearOverlays,
    ClearBackground,
    ClearAudio,
    ClearNextTimer,
    ClearDrawing,
    StopTimers,
    StartTimer,
    Timer {
        action: String,
        key: String,
    },
    Overlay(usize),
    VideoToggle,
    VideoLoop,
    VideoMute,
    VideoSeek(u64),
    AudioPause,
    AudioResume,
    AudioSeek(u64),
    AudioVolume(u8),
    AudioMute,
    Countdown(u64),
    // Learned route saved against a particular project entry. Validate
    // both index and identity in the application before presenting.
    Cue {
        show: String,
        layout: String,
        slide: String,
        index: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Midi {
        device: String,
        kind: Kind,
        channel: u8,
        number: u8,
    },
    Osc(String),
}
impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Midi {
                device,
                kind,
                channel,
                number,
            } => write!(f, "{device} • {kind} {number} • Ch {channel}"),
            Self::Osc(path) => f.write_str(path),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Binding {
    pub source: Source,
    /// Omitted on older maps and wildcard learning. Zero is a real value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub midi_value: Option<u8>,
    pub action: Action,
}
#[derive(Clone, Debug)]
pub struct Signal {
    pub source: Source,
    pub action: Option<Action>,
    pub midi: Option<Midi>,
}
impl Signal {
    pub fn midi(device: &str, event: Midi) -> Self {
        let Midi {
            channel,
            kind,
            number,
            ..
        } = event;
        Self {
            source: Source::Midi {
                device: device.into(),
                kind,
                channel,
                number,
            },
            action: event.preset(),
            midi: Some(event),
        }
    }
    pub fn resolve(&self, bindings: &[Binding], midi_presets: bool) -> Option<Action> {
        bindings
            .iter()
            .filter(|b| b.source == self.source)
            .filter(|b| b.midi_value.is_none() || b.midi_value == self.midi.map(|m| m.value))
            .max_by_key(|b| b.midi_value.is_some())
            .map(|b| b.action.clone())
            .or_else(|| {
                if self.midi.is_none() || midi_presets {
                    self.action.clone()
                } else {
                    None
                }
            })
    }
}

/// FreeShow slide-specific MIDI triggers can occur on either the layout
/// entry or its child. Read both legacy channel numbering and newer actions.
pub fn matches_action(action: &Value, device: &str, event: Midi) -> bool {
    if action["enabled"] == false || action["midiEnabled"] == false {
        return false;
    }
    let legacy = action["midi"].is_null() && action["values"].is_object();
    let midi = if legacy { action } else { &action["midi"] };
    if let Some(input) = midi["input"].as_str()
        && !input.is_empty()
        && input != device
    {
        return false;
    }
    let Some(kind) = midi["type"].as_str().and_then(Kind::parse) else {
        return false;
    };
    let values = &midi["values"];
    let Some(channel) = values["channel"].as_u64() else {
        return false;
    };
    if channel.checked_add(u64::from(legacy)) != Some(event.channel as u64) || event.kind != kind {
        return false;
    }
    let (key, value) = kind.keys();
    if values[key].as_u64() != Some(event.number as u64) {
        return false;
    }
    match &values[value] {
        Value::Null => true,
        v => matches!(v.as_i64(),Some(n) if n==-1 || n==event.value as i64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn custom_mapping_has_priority_and_matches_device() {
        let event = Midi::decode(&[0x90, 0, 127]).unwrap();
        let signal = Signal::midi("A", event);
        let bindings = [Binding {
            source: signal.source.clone(),
            midi_value: None,
            action: Action::Previous,
        }];
        assert_eq!(signal.resolve(&bindings, true), Some(Action::Previous));
        assert_eq!(
            Signal::midi("B", event).resolve(&bindings, true),
            Some(Action::Next)
        );
        assert_eq!(signal.resolve(&[], false), None);
        assert_eq!(signal.resolve(&bindings, false), Some(Action::Previous));
    }
    #[test]
    fn accepts_old_and_current_channels() {
        let event = Midi::decode(&[0xb2, 36, 127]).unwrap();
        let old = json!({"type":"control","input":"Controller","values":{"channel":2,"controller":36,"value":-1}});
        let mut new = json!({"midi":{"type":"control","input":"Controller","values":{"channel":3,"controller":36,"value":127}}});
        assert!(matches_action(&old, "Controller", event));
        assert!(matches_action(&new, "Controller", event));
        assert!(!matches_action(&old, "A", event));
        new["midi"]["values"]["value"] = json!(3);
        assert!(!matches_action(&new, "Controller", event));
        new["midi"]["values"]["value"] = json!(-1);
        new["enabled"] = json!(false);
        assert!(!matches_action(&new, "Controller", event));
    }
}
