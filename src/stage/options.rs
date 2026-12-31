//! Stage-specific item options. Keep numeric offsets in enabled-cue space,
//! independent of the editor's physical slide indices.
use super::layout::{Item, Kind, Layout};
use crate::{
    V, json,
    show::{color, css},
    string,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub(super) struct Options {
    pub offset: Option<i16>,
    pub lines: u16,
    pub number: u16,
    pub invert: bool,
    pub keep_style: bool,
    pub media: bool,
    pub fixed: bool,
    pub vertical: i8,
    pub panel: Option<u32>,
    pub clock: V,
    pub tracker: V,
    pub label: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Labels {
    pub enabled: bool,
    pub empty: bool,
    pub color: u32,
}
impl Default for Labels {
    fn default() -> Self {
        Self {
            enabled: false,
            empty: false,
            color: 0xbbbdcb,
        }
    }
}
impl Labels {
    pub fn read(s: &V) -> Self {
        Self {
            enabled: s["labels"] == true,
            empty: s["showLabelIfEmptySlide"] == true,
            color: color(string(&s["labelColor"]), Self::default().color),
        }
    }
    pub fn write(&self, s: &mut V) {
        s["labels"] = json!(self.enabled);
        s["showLabelIfEmptySlide"] = json!(self.empty);
        s["labelColor"] = json!(format!("#{:06x}", self.color));
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Change {
    Offset(i16),
    Box(i16),
    Lines(i16),
    Invert,
    KeepStyle,
    Media,
    Fit,
    Vertical,
    Panel,
    Clock,
    Tracker,
    Short,
    Child,
    Project,
    Accent,
}
#[derive(Clone, Copy, Debug)]
pub enum Header {
    Labels,
    Empty,
    Color,
}
fn next_color(current: u32) -> u32 {
    let choices = [0xbbbdcb, 0xffdc88, 0x70e6a0, 0xff4c88, 0xffffff, 0x6abfff];
    choices
        .iter()
        .position(|c| *c == current)
        .and_then(|i| choices.get(i + 1))
        .copied()
        .unwrap_or(choices[0])
}
impl Layout {
    pub fn header(&mut self, op: Header) {
        match op {
            Header::Labels => self.labels.enabled ^= true,
            Header::Empty => self.labels.empty ^= true,
            Header::Color => self.labels.color = next_color(self.labels.color),
        }
    }
}
impl Options {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.offset.is_none_or(|v| v.unsigned_abs() <= 1000)
                && self.lines <= 1000
                && self.number <= 1000
                && self.vertical.unsigned_abs() <= 1,
            "Invalid stage text options"
        );
        ensure!(
            self.panel.is_none_or(|c| c <= 0xffffff) && self.label.len() <= 1024,
            "Invalid stage label"
        );
        for v in [&self.tracker, &self.clock] {
            ensure!(
                v.is_null() || v.is_object() && serde_json::to_vec(v)?.len() <= 16384,
                "Invalid stage widget settings"
            );
        }
        Ok(())
    }
    pub fn read(v: &V, kind: Kind, offset: i64) -> Result<Self> {
        let mut opts = Self::default();
        if matches!(
            kind,
            Kind::Next | Kind::NextNotes | Kind::Notes | Kind::Current
        ) {
            ensure!(
                (-1000..=1000).contains(&offset),
                "Slide offset exceeds 1,000"
            );
            opts.offset = (!matches!(offset, 0 | 1)).then_some(offset as i16);
        }
        let integer = |k: &str| -> Result<u16> {
            let n = v[k]
                .as_u64()
                .or_else(|| string(&v[k]).parse().ok())
                .unwrap_or(0);
            ensure!(n <= 1000, "Value too large for {k}");
            Ok(n as u16)
        };
        opts.lines = integer("lineCount")?;
        opts.number = integer("itemNumber")?;
        opts.invert = v["invertItems"] == true;
        opts.keep_style = v["keepStyle"] == true;
        opts.media = v["includeMedia"] == true;
        opts.fixed = v["textFit"] == "none";
        let align = string(&v["align"]);
        opts.vertical = match css(align, "align-items").unwrap_or(align) {
            "start" | "top" | "flex-start" => -1,
            "end" | "bottom" | "flex-end" => 1,
            _ => 0,
        };
        let style = string(&v["style"]);
        opts.panel = css(style, "background-color")
            .or_else(|| css(style, "background"))
            .map(|v| color(v, u32::MAX))
            .filter(|c| *c <= 0xffffff);
        opts.label = string(&v["label"]).to_owned();
        if kind == Kind::Clock {
            opts.clock = v["clock"].clone();
        }
        if kind == Kind::Position {
            opts.tracker = v["tracker"].clone();
        }
        opts.validate()?;
        Ok(opts)
    }
    pub fn write(&self, entry: &mut V) {
        if let Some(c) = self.panel {
            entry["style"] = json!(format!(
                "{}background-color: #{c:06x};",
                string(&entry["style"])
            ));
        }
        if self.fixed {
            entry["textFit"] = json!("none");
        }
        if !self.clock.is_null() {
            entry["clock"] = self.clock.clone();
        }
        if !self.tracker.is_null() {
            entry["tracker"] = self.tracker.clone();
        }
        if !self.label.is_empty() {
            entry["label"] = json!(self.label);
        }
        if entry["type"] == "slide_text" {
            entry["itemNumber"] = json!(self.number);
            entry["lineCount"] = json!(self.lines);
            entry["invertItems"] = json!(self.invert);
            entry["keepStyle"] = json!(self.keep_style);
            entry["includeMedia"] = json!(self.media);
        }
    }
    pub fn clock_name(&self) -> &'static str {
        if self.clock["type"] == "analog" {
            "Analog"
        } else if self.clock["type"] == "custom" {
            "Custom"
        } else if !matches!(string(&self.clock["dateFormat"]), "" | "none") {
            "Date"
        } else if !self.clock.is_null() && self.clock["seconds"] != true {
            "Hours & minutes"
        } else {
            "Seconds"
        }
    }
    pub fn tracker_name(&self) -> &'static str {
        match string(&self.tracker["type"]) {
            "bar" => "Bar",
            "group" => "Groups",
            "project" => "Project",
            _ => "Number",
        }
    }
    pub fn accent(&self) -> u32 {
        color(string(&self.tracker["accent"]), 0x70e6a0)
    }
    pub fn vertical_name(&self) -> &'static str {
        match self.vertical {
            -1 => "Top",
            1 => "Bottom",
            _ => "Middle",
        }
    }
}
impl Item {
    pub fn offset(&self) -> i16 {
        self.options
            .offset
            .unwrap_or_else(|| i16::from(matches!(self.kind, Kind::Next | Kind::NextNotes)))
    }
    pub fn name(&self) -> String {
        if !self.options.label.is_empty() {
            return self.options.label.clone();
        }
        if let Some(offset) = self.options.offset {
            let subject = if matches!(self.kind, Kind::Current | Kind::Next) {
                "Text"
            } else {
                "Notes"
            };
            format!("{subject} {offset:+}")
        } else {
            self.kind.name().into()
        }
    }
    pub fn change(&mut self, op: Change) {
        use Change::*;
        let old = self.offset();
        let o = &mut self.options;
        match op {
            Offset(n) => {
                let offset = old.saturating_add(n).clamp(-1000, 1000);
                self.kind = match (self.kind, offset == 1) {
                    (Kind::Notes | Kind::NextNotes, true) => Kind::NextNotes,
                    (Kind::Notes | Kind::NextNotes, false) => Kind::Notes,
                    (_, true) => Kind::Next,
                    (_, false) => Kind::Current,
                };
                o.offset = (!matches!(offset, 0 | 1)).then_some(offset);
            }
            Box(n) => o.number = o.number.saturating_add_signed(n).min(1000),
            Lines(n) => o.lines = o.lines.saturating_add_signed(n).min(1000),
            Invert => o.invert ^= true,
            KeepStyle => o.keep_style ^= true,
            Media => o.media ^= true,
            Fit => o.fixed ^= true,
            Vertical => o.vertical = if o.vertical == 1 { -1 } else { o.vertical + 1 },
            Panel => {
                o.panel = match o.panel {
                    None => Some(0x000000),
                    Some(0) => Some(0x19223a),
                    Some(0x19223a) => Some(0x41253d),
                    _ => None,
                }
            }
            Clock => {
                o.clock = match o.clock_name() {
                    "Seconds" => json!({"seconds":false}),
                    "Hours & minutes" => json!({"type":"analog","seconds":true}),
                    "Analog" => json!({"dateFormat":"DD/MM/YYYY","showTime":true}),
                    _ => V::Null,
                }
            }
            Tracker => {
                o.tracker["type"] = json!(match o.tracker_name() {
                    "Number" => "bar",
                    "Bar" => "group",
                    "Groups" => "project",
                    _ => "number",
                })
            }
            Short => o.tracker["oneLetter"] = json!(o.tracker["oneLetter"] != true),
            Child => o.tracker["childProgress"] = json!(o.tracker["childProgress"] != true),
            Accent => o.tracker["accent"] = json!(format!("#{:06x}", next_color(o.accent()))),
            Project => {
                o.tracker["projectMetadata"] = json!(match string(&o.tracker["projectMetadata"]) {
                    "name" => "artist",
                    "artist" => "author",
                    "author" => "key",
                    "key" => "bpm",
                    "bpm" => "name",
                    _ => "artist",
                })
            }
        }
    }
}
