//! A metronome item is a read-only view of the operator's shared clock.
//! A document can start a visual pulse. Only an explicit local command
//! may open a CPAL device, and neither playback nor authorization is saved.
use crate::{
    Desk, Field, field, home,
    show::{Cue, Show, id, string},
    value,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use std::{
    cell::RefCell,
    io::Read,
    sync::Arc,
    time::{Duration, Instant},
};

mod audio;
#[cfg(test)]
mod tests;
mod view;
pub(crate) use view::render;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Settings {
    tempo: u16,
    beats: u8,
    accent: u16,
    secondary: u16,
    wood: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            tempo: 120,
            beats: 4,
            accent: 200,
            secondary: 175,
            wood: false,
        }
    }
}
impl Settings {
    fn validate(self) -> Result<Self> {
        ensure!(
            (1..=320).contains(&self.tempo),
            "Enter a tempo from 1 to 320 BPM"
        );
        ensure!(
            (1..=16).contains(&self.beats),
            "Choose 1 to 16 beats per bar"
        );
        ensure!(
            self.accent <= 500 && self.secondary <= 500,
            "Click levels must be between 0 and 500%"
        );
        Ok(self)
    }
    fn load() -> Option<Self> {
        let f = std::fs::File::open(home().join("metronome.json")).ok()?;
        let mut bytes = Vec::new();
        f.take(4097).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 4096 {
            return None;
        }
        serde_json::from_slice::<Self>(&bytes).ok()?.validate().ok()
    }
}
#[derive(Default, Clone)]
struct Clock {
    settings: Settings,
    start: Option<Instant>,
    audio: Option<Arc<audio::Anchor>>,
}
thread_local! {
    // GPUI paints all operator, audience and stage windows on the same UI
    // thread. A cue snapshot stays frozen while its pulse keeps moving.
    static CLOCK: RefCell<Clock> = RefCell::new(Clock::default());
}
#[derive(Clone, Copy)]
struct Beat {
    number: u8,
    count: u8,
    position: f32,
}
impl Clock {
    fn at(&self, now: Instant) -> Beat {
        let count = self.settings.beats;
        let idle = Beat {
            number: 0,
            count,
            position: 0.5,
        };
        let Some(start) = self.start else { return idle };
        let start = self.audio.as_ref().and_then(|a| a.start()).unwrap_or(start);
        let Some(elapsed) = now.checked_duration_since(start) else {
            return idle;
        };
        // Integer beat boundaries avoid drift and keep the downbeat exact.
        const MINUTE: u128 = 60_000_000_000;
        let ticks = elapsed.as_nanos() * u128::from(self.settings.tempo);
        let index = ticks / MINUTE;
        let number = (index % u128::from(count)) as u8 + 1;
        let f = (ticks % MINUTE) as f32 / MINUTE as f32;
        // Continue alternating left/right through odd-length bars.
        let position = if index % 2 == 0 { f } else { 1. - f };
        Beat {
            number,
            count,
            position,
        }
    }
}
#[derive(Default)]
struct Taps {
    previous: Option<Instant>,
    intervals: std::collections::VecDeque<Duration>,
}
impl Taps {
    fn record(&mut self, now: Instant) -> Option<u16> {
        let then = self.previous?;
        let gap = now.saturating_duration_since(then);
        if gap < Duration::from_millis(150) {
            return None;
        }
        self.previous = Some(now);
        if gap > Duration::from_secs(3) {
            self.intervals.clear();
            return None;
        }
        if self.intervals.len() == 5 {
            self.intervals.pop_front();
        }
        self.intervals.push_back(gap);
        let mut sorted = self.intervals.make_contiguous().to_vec();
        sorted.sort_unstable();
        let i = sorted.len() / 2;
        let avg = (sorted[i].as_secs_f64() + sorted[(sorted.len() - 1) / 2].as_secs_f64()) * 0.5;
        Some((60. / avg).round().clamp(1., 320.) as u16)
    }
    fn tap(&mut self, now: Instant) -> Option<u16> {
        if self.previous.is_none() {
            self.previous = Some(now);
            return None;
        }
        self.record(now)
    }
}
fn numeric(v: &V) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
}
fn metadata(show: &Show) -> Option<u16> {
    let meta = show.data["meta"].as_object()?;
    meta.iter()
        .filter(|(k, _)| k.to_ascii_lowercase().contains("bpm"))
        .find_map(|(_, v)| {
            let n = numeric(v)
                .or_else(|| v.as_str()?.split_whitespace().next()?.parse().ok())?
                .floor();
            (1.0..=320.0).contains(&n).then_some(n as u16)
        })
}
fn dedicated(row: &V) -> bool {
    crate::macros::immediate(row)
        && row["triggers"]
            .as_array()
            .is_some_and(|v| v.len() == 1 && v[0] == "start_metronome")
}
fn write_link(rows: &mut Vec<V>, s: Settings, mode: Option<bool>) -> Result<()> {
    if let Some(use_metadata) = mode {
        // Preserve the original ID, action order and any unknown fields
        // when the operator edits a FreeShow drag-and-drop action.
        let i = if let Some(i) = rows.iter().rposition(dedicated) {
            i
        } else {
            ensure!(rows.len() < 128, "Too many actions on this slide");
            rows.push(json!({"id":id(),"triggers":["start_metronome"]}));
            rows.len() - 1
        };
        let values = &mut rows[i]["actionValues"];
        ensure!(
            values.is_null() || values.is_object(),
            "Invalid action values"
        );
        let v = &mut values["start_metronome"];
        ensure!(v.is_null() || v.is_object(), "Invalid metronome action");
        v["tempo"] = json!(s.tempo);
        v["beats"] = json!(s.beats);
        v["metadataBPM"] = json!(use_metadata);
    } else {
        let i = rows
            .iter()
            .rposition(dedicated)
            .context("This slide has no standalone metronome link")?;
        rows.remove(i);
    }
    Ok(())
}
fn action(show: &Show, cue: &Cue, mut settings: Settings) -> Option<Settings> {
    let actions = &show.options(cue)["actions"]["slideActions"];
    let rows = actions.as_array()?;
    if rows.len() > 128 {
        return None;
    }
    let mut started = false;
    for row in rows.iter().filter(|row| crate::macros::immediate(row)) {
        for trigger in row["triggers"].as_array()?.iter() {
            let key = string(trigger);
            match key.split(':').next()? {
                "clear_audio" => started = false,
                "start_metronome" => {
                    let args = &row["actionValues"][key];
                    if !(args.is_null() || args.is_object()) {
                        return None;
                    }
                    if args["metadataBPM"] == true {
                        settings.tempo = metadata(show).unwrap_or(120);
                    } else if !args["tempo"].is_null() {
                        settings.tempo = numeric(&args["tempo"])?.round() as u16;
                    }
                    if !args["beats"].is_null() {
                        settings.beats = numeric(&args["beats"])?.round() as u8;
                    }
                    settings.validate().ok()?;
                    started = true;
                }
                _ => {}
            }
        }
    }
    started.then_some(settings)
}
pub(crate) fn item() -> V {
    json!({"id":id(),"type":"metronome","style":"left:480px;top:840px;width:960px;height:160px;color:#ffffff;"})
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Start,
    Stop,
    Clicks,
    Mute,
    Tap,
    Metadata,
    Set,
    Tempo(i16),
    Beats(i8),
    Volume(bool, i16),
    Wood,
    Save,
}
pub(crate) struct Panel {
    tempo: Field,
    clock: Clock,
    taps: Taps,
    stream: Option<audio::Stream>,
}
impl Panel {
    pub(crate) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let settings = Settings::load().unwrap_or_default();
        let clock = Clock {
            settings,
            ..Default::default()
        };
        CLOCK.replace(clock.clone());
        Self {
            tempo: field("", "BPM", 1, w, cx),
            clock,
            taps: Taps::default(),
            stream: None,
        }
    }
    fn publish(&self) {
        CLOCK.replace(self.clock.clone());
    }
    fn mute(&mut self) {
        // Transfer the current audio phase to the monotonic visual clock.
        if let Some(anchor) = self.clock.audio.take().and_then(|a| a.start()) {
            self.clock.start = Some(anchor);
        }
        self.stream = None;
    }
    pub(crate) fn stop(&mut self) {
        self.mute();
        self.clock.start = None;
        self.taps = Default::default();
        self.publish();
    }
    fn play_silent(&mut self, settings: Settings) {
        self.mute();
        self.clock.settings = settings;
        self.clock.start = Some(Instant::now());
        self.taps = Default::default();
        self.publish();
    }
    pub(crate) fn attach(
        &self,
        show: &mut Show,
        cue: &Cue,
        use_metadata: Option<bool>,
    ) -> Result<()> {
        let entry = &mut show.order()[cue.index];
        ensure!(entry.is_object(), "Cannot edit this layout");
        if cue.child {
            ensure!(
                entry["children"].is_null() || entry["children"].is_object(),
                "Invalid child layout"
            );
        }
        let opts = if cue.child {
            &mut entry["children"][&cue.id]
        } else {
            entry
        };
        ensure!(opts.is_null() || opts.is_object(), "Invalid slide options");
        ensure!(
            opts["actions"].is_null() || opts["actions"].is_object(),
            "Invalid actions"
        );
        let rows = &mut opts["actions"]["slideActions"];
        if rows.is_null() {
            *rows = json!([]);
        }
        let rows = rows.as_array_mut().context("Invalid slide actions")?;
        write_link(rows, self.clock.settings, use_metadata)
    }
}
impl Desk {
    pub(crate) fn api_metronome(
        &mut self,
        tempo: Option<u16>,
        beats: Option<u8>,
        from_metadata: bool,
    ) -> Result<()> {
        let mut settings = self.metronome.clock.settings;
        if from_metadata {
            settings.tempo = metadata(self.show()).unwrap_or(120);
        } else if let Some(n) = tempo {
            settings.tempo = n;
        }
        if let Some(n) = beats {
            settings.beats = n;
        }
        settings.validate()?;
        if settings == self.metronome.clock.settings && self.metronome.clock.start.is_some() {
            return Ok(());
        }
        // Only the local operator can enable click playback. Preserve their
        // choice while updating a running clock.
        if let Some(stream) = self.metronome.stream.as_mut() {
            stream.update(settings, true);
            self.metronome.clock.settings = settings;
            self.metronome.taps = Default::default();
            self.metronome.clock.start = Some(Instant::now());
            self.metronome.publish();
        } else {
            self.metronome.play_silent(settings);
        }
        Ok(())
    }
    pub(crate) fn metronome_take(&mut self, n: usize) {
        if let Some(settings) = action(
            self.show(),
            &self.show().cues[n],
            self.metronome.clock.settings,
        ) {
            self.metronome.play_silent(settings);
        }
    }
    pub(crate) fn metronome_poll(&mut self) -> bool {
        if self.metronome.stream.as_ref().is_some_and(|s| s.failed()) {
            self.metronome.mute();
            self.metronome.publish();
            self.status = "Metronome audio disconnected. Visual beats continue.".into();
            return true;
        }
        false
    }
    pub(crate) fn metronome_command(
        &mut self,
        op: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        ensure!(
            !self.locked || matches!(op, Stop | Mute),
            "Unlock output first"
        );
        let bpm = metadata(self.show());
        let panel = &mut self.metronome;
        let mut s = panel.clock.settings;
        let mut restart = false;
        match op {
            Start => {
                panel.play_silent(s);
                return Ok(());
            }
            Stop => {
                panel.stop();
                return Ok(());
            }
            Clicks => {
                ensure!(panel.stream.is_none(), "Clicks already enabled");
                let stream = audio::Stream::open(s)?;
                panel.clock.start = Some(Instant::now());
                panel.clock.audio = Some(stream.anchor.clone());
                panel.stream = Some(stream);
            }
            Mute => panel.mute(),
            Set => {
                s.tempo = value(&panel.tempo, cx)
                    .trim()
                    .parse()
                    .context("Enter a whole BPM from 1 to 320")?;
                s.validate()?;
                panel.tempo.update(cx, |f, cx| f.set_value("", w, cx));
            }
            Tempo(n) => s.tempo = s.tempo.saturating_add_signed(n).clamp(1, 320),
            Beats(n) => s.beats = s.beats.saturating_add_signed(n).clamp(1, 16),
            Tap => {
                if let Some(n) = panel.taps.tap(Instant::now()) {
                    s.tempo = n;
                    restart = true;
                } else {
                    self.status = "Tap again in time with the beat".into();
                }
            }
            Metadata => s.tempo = bpm.context("No valid BPM field in the selected show")?,
            Volume(high, n) => {
                let v = if high {
                    &mut s.accent
                } else {
                    &mut s.secondary
                };
                *v = v.saturating_add_signed(n).min(500);
            }
            Wood => s.wood = !s.wood,
            Save => {
                crate::show::save(&home().join("metronome.json"), &serde_json::to_vec(&s)?)?;
                self.status = "Saved metronome defaults for this profile".into();
            }
        }
        restart |= s.tempo != panel.clock.settings.tempo || s.beats != panel.clock.settings.beats;
        if !matches!(op, Tap) && restart {
            panel.taps = Default::default();
        }
        if restart && panel.clock.start.is_some() {
            panel.clock.start = Some(Instant::now());
        }
        if let Some(stream) = panel.stream.as_mut() {
            stream.update(s, restart);
        }
        panel.clock.settings = s;
        panel.publish();
        Ok(())
    }
}
