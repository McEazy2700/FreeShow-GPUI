use super::{Action, Clock, Settings, Taps, action, metadata};
use crate::{Cmd, Desk, show::Show, widget::Widget};
use serde_json::json;
use std::time::{Duration, Instant};

#[test]
fn silent_state_downbeats_and_odd_meter_have_a_continuous_sweep() {
    let start = Instant::now();
    let mut clock = Clock::default();
    let idle = clock.at(start);
    assert_eq!((idle.number, idle.count, idle.position), (0, 4, 0.5));
    clock.start = Some(start);
    clock.settings.beats = 3;
    let at = |ms| clock.at(start + Duration::from_millis(ms));
    for (ms, number, position) in [
        (0, 1, 0.),
        (250, 1, 0.5),
        (500, 2, 1.),
        (1000, 3, 0.),
        (1500, 1, 1.),
        (3000, 1, 0.),
        (3_600_000, 1, 0.),
    ] {
        let b = at(ms);
        assert_eq!((b.number, b.position), (number, position));
    }
}
#[test]
fn tap_median_ignores_accidental_double_clicks_and_pauses() {
    let start = Instant::now();
    let mut t = Taps::default();
    let mut tap = |ms| t.tap(start + Duration::from_millis(ms));
    assert_eq!(tap(0), None);
    assert_eq!(tap(75), None);
    assert_eq!(tap(500), Some(120));
    assert_eq!(tap(1000), Some(120));
    assert_eq!(tap(1650), Some(120));
    assert_eq!(tap(5000), None);
    assert_eq!(tap(6000), Some(60));
}
#[test]
fn invalid_settings_are_rejected_and_playback_is_not_serialized() {
    let settings = Settings::default();
    for s in [
        Settings {
            tempo: 321,
            ..settings
        },
        Settings {
            tempo: 0,
            ..settings
        },
        Settings {
            beats: 0,
            ..settings
        },
        Settings {
            beats: 17,
            ..settings
        },
        Settings {
            accent: 501,
            ..settings
        },
    ] {
        assert!(s.validate().is_err());
    }
    let prefs = serde_json::to_value(settings).unwrap();
    assert_eq!(
        prefs,
        json!({"tempo":120,"beats":4,"accent":200,"secondary":175,"wood":false})
    );
}
#[test]
fn native_item_round_trip_preserves_opaque_options_without_editable_text() {
    let mut show = Show::new("Count in", &[("Intro", "Cue")]);
    let key = show.cues[0].id.clone();
    show.data["slides"][key]["items"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"pulse","type":"metronome","privateFutureOption":123}));
    let raw = String::from_utf8(show.export().unwrap()).unwrap();
    let parsed = Show::parse(&raw).unwrap();
    let layer = &parsed.cues[0].layers[1];
    assert!(matches!(layer.widget.as_deref(), Some(Widget::Metronome)));
    assert!(!layer.editable);
    assert_eq!(parsed.export().unwrap(), raw.as_bytes());
}
#[test]
fn metadata_and_repeated_keys_drive_only_native_clock_parameters() {
    let mut s = Show::new("Tempo", &[("Intro", "")]);
    s.data["meta"]["Tempo (bPm)"] = json!("99.9 BPM");
    assert_eq!(metadata(&s), Some(99));
    s.order()[0]["actions"] = json!({"slideActions":[{"triggers":["start_metronome","start_metronome:1"],"actionValues":{
        "start_metronome":{"tempo":121,"beats":7},
        "start_metronome:1":{"metadataBPM":true,"accentVolume":5,"clickSound":"custom","playing":true}
    }}]});
    let got = action(&s, &s.cues[0], Settings::default()).unwrap();
    assert_eq!(
        got,
        Settings {
            tempo: 99,
            beats: 7,
            ..Settings::default()
        }
    );
    s.order()[0]["actions"]["slideActions"][0]["triggers"] =
        json!(["start_metronome", "clear_audio"]);
    assert!(action(&s, &s.cues[0], Settings::default()).is_none());
}
#[test]
fn guarded_actions_and_malformed_bpm_never_start() {
    let mut s = Show::new("Tempo", &[("Intro", "")]);
    for row in [
        json!({"triggers":["start_metronome"],"enabled":false}),
        json!({"triggers":["start_metronome"],"conditions":{"test":true}}),
        json!({"triggers":["wait","start_metronome"]}),
        json!({"triggers":["start_metronome"],"actionValues":{"start_metronome":{"beats":18}}}),
        json!({"triggers":["start_metronome"],"actionValues":{"start_metronome":{"tempo":"NaN"}}}),
        json!({"triggers":["start_metronome"],"actionValues":{"start_metronome":{"tempo":0}}}),
    ] {
        s.order()[0]["actions"] = json!({"slideActions":[row]});
        assert!(action(&s, &s.cues[0], Settings::default()).is_none());
    }
}

impl Desk {
    pub(crate) fn exercise_metro(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        assert!(crate::operator::DATA.get().is_some());
        match step {
            0 => {
                if self.locked {
                    self.handle(Cmd::Lock, w, cx);
                }
                self.handle(Cmd::New, w, cx);
                self.handle(Cmd::Widget("metronome"), w, cx);
                assert!(
                    self.cue()
                        .layers
                        .iter()
                        .any(|l| matches!(l.widget.as_deref(), Some(Widget::Metronome))),
                    "{}",
                    self.status
                );
                self.handle(Cmd::Page("Show"), w, cx);
                self.handle(Cmd::Drawer("Metronome"), w, cx);
                self.handle(Cmd::Metro(Action::Start), w, cx);
                assert!(self.metronome.clock.start.is_some());
            }
            1 => {
                self.metronome
                    .tempo
                    .update(cx, |v, cx| v.set_value("153", w, cx));
                self.handle(Cmd::Metro(Action::Set), w, cx);
                self.handle(Cmd::Metro(Action::Beats(-1)), w, cx);
                self.handle(Cmd::MetroCue(Some(false)), w, cx);
                self.handle(Cmd::Metro(Action::Stop), w, cx);
                self.handle(Cmd::Metro(Action::Tempo(-10)), w, cx);
                assert_eq!(self.metronome.clock.settings.tempo, 143);
                self.handle(Cmd::Take(0), w, cx);
                assert_eq!(self.metronome.clock.settings.tempo, 153);
                assert!(self.metronome.clock.start.is_some() && self.metronome.stream.is_none());
            }
            _ => {
                self.handle(Cmd::Clear("Audio"), w, cx);
                assert!(self.metronome.clock.start.is_none());
                self.handle(Cmd::MetroCue(None), w, cx);
                assert!(action(self.show(), self.cue(), Settings::default()).is_none());
                self.handle(Cmd::RemoveWidget(1), w, cx);
                assert!(
                    !self
                        .cue()
                        .layers
                        .iter()
                        .any(|l| matches!(l.widget.as_deref(), Some(Widget::Metronome)))
                );
                self.handle(Cmd::Remove, w, cx);
                self.handle(Cmd::Drawer("Metronome"), w, cx);
            }
        }
    }
}

#[test]
fn linked_actions_keep_ids_extensions_and_order_without_overwriting_other_steps() {
    let mut rows = vec![
        json!({"id":"old","triggers":["start_metronome"],"actionValues":{"start_metronome":{"tempo":87,"future":{"key":1}}}}),
        json!({"triggers":["start_metronome","clear_audio"]}),
        json!({"triggers":["start_metronome"],"enabled":false}),
    ];
    let rest = rows[1..].to_vec();
    super::write_link(&mut rows, Settings::default(), Some(true)).unwrap();
    assert_eq!(rows[0]["id"], "old");
    let v = &rows[0]["actionValues"]["start_metronome"];
    assert_eq!(v["future"]["key"], 1);
    assert_eq!(v["tempo"], 120);
    assert_eq!(v["metadataBPM"], true);
    super::write_link(&mut rows, Settings::default(), None).unwrap();
    assert_eq!(rows, rest);
    assert!(super::write_link(&mut rows, Settings::default(), None).is_err());
    super::write_link(&mut rows, Settings::default(), Some(false)).unwrap();
    assert_eq!(rows.last().unwrap()["triggers"], json!(["start_metronome"]));
}
