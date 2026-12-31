//! Stage geometry is always in 1920 × 1080 design coordinates, independently
//! of editor zoom, monitor DPI and the stage window's aspect ratio.
use super::options::{Labels, Options};
use crate::show::{Layer, color, id};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

pub const MAX_ITEMS: usize = 64;
pub const MAX_LAYOUTS: usize = 128;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Current,
    Next,
    Notes,
    NextNotes,
    Group,
    NextGroup,
    Timer,
    Clock,
    Metronome,
    Position,
    Output,
    Label,
    Message,
    Chat,
    Title,
}
impl Kind {
    pub const ALL: [Self; 15] = [
        Self::Current,
        Self::Next,
        Self::Notes,
        Self::NextNotes,
        Self::Group,
        Self::NextGroup,
        Self::Timer,
        Self::Clock,
        Self::Metronome,
        Self::Position,
        Self::Output,
        Self::Label,
        Self::Message,
        Self::Chat,
        Self::Title,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Current => "Current text",
            Self::Next => "Next text",
            Self::Notes => "Notes",
            Self::NextNotes => "Next notes",
            Self::Group => "Group",
            Self::NextGroup => "Next group",
            Self::Timer => "Timer",
            Self::Clock => "Clock",
            Self::Metronome => "Metronome",
            Self::Position => "Progress",
            Self::Output => "Output",
            Self::Label => "Text",
            Self::Message => "Message",
            Self::Chat => "Stage chat",
            Self::Title => "Show title",
        }
    }
    fn export(self) -> (&'static str, i32, &'static str) {
        use Kind::*;
        match self {
            Current => ("slide_text", 0, ""),
            Next => ("slide_text", 1, ""),
            Notes => ("slide_notes", 0, ""),
            NextNotes => ("slide_notes", 1, ""),
            Group => ("text", 0, "{slide_group}"),
            NextGroup => ("text", 1, "{slide_group_next}"),
            Clock => ("clock", 0, ""),
            Metronome => ("metronome", 0, ""),
            Timer => ("timer", 0, ""),
            Position => ("slide_tracker", 0, ""),
            Output => ("current_output", 0, ""),
            Message => ("text", 0, "{message}"),
            Chat => ("chat", 0, ""),
            Title => ("text", 0, "{show_name}"),
            Label => ("text", 0, ""),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect(pub [i32; 4]);
impl Rect {
    pub fn fit(self) -> Self {
        let [x, y, w, h] = self.0;
        let w = w.clamp(64, 1920);
        let h = h.clamp(36, 1080);
        Self([x.clamp(0, 1920 - w), y.clamp(0, 1080 - h), w, h])
    }
    pub fn drag(self, delta: [f32; 2], resize: bool, snap: bool) -> Self {
        let [x, y, w, h] = self.0;
        let step = if snap { 20. } else { 1. };
        let change = |pos: i32, d: f32| (((pos as f32 + d) / step).round() * step) as i32;
        if resize {
            Self([
                x,
                y,
                change(w, delta[0]).clamp(64, 1920 - x),
                change(h, delta[1]).clamp(36, 1080 - y),
            ])
        } else {
            Self([change(x, delta[0]), change(y, delta[1]), w, h]).fit()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    #[serde(default)]
    pub(super) options: Options,
    #[serde(default)]
    pub chords: crate::chords::Style,
    pub kind: Kind,
    pub rect: Rect,
    pub size: u16,
    pub bold: bool,
    pub fg: u32,
    pub align: String,
    pub visible: bool,
    pub label: String,
    #[serde(default)]
    pub timer: Option<String>,
}
impl Item {
    pub fn new(kind: Kind) -> Self {
        let (rect, size, fg) = match kind {
            Kind::Current => ([40, 130, 1840, 450], 108, 0xfefefe),
            Kind::Next => ([40, 728, 1840, 308], 76, 0xbbbdcb),
            Kind::Notes | Kind::NextNotes => ([40, 594, 1840, 116], 48, 0xffdc88),
            Kind::Clock => ([1450, 24, 430, 88], 64, 0x70e6a0),
            Kind::Timer => ([1000, 24, 430, 88], 64, 0x70e6a0),
            Kind::Group | Kind::NextGroup | Kind::Title => ([40, 24, 860, 88], 64, 0x70e6a0),
            Kind::Chat => ([60, 760, 1800, 270], 54, 0xffdc88),
            Kind::Output => ([480, 270, 960, 540], 48, 0xffffff),
            _ => ([480, 460, 960, 160], 64, 0xffffff),
        };
        Self {
            kind,
            rect: Rect(rect),
            options: Options::default(),
            size,
            bold: false,
            fg,
            align: "center".to_owned(),
            visible: true,
            chords: crate::chords::Style::default(),
            timer: None,
            label: if kind == Kind::Label {
                "Text".into()
            } else {
                String::new()
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    #[serde(default)]
    pub(super) labels: Labels,
    pub name: String,
    pub background: u32,
    pub items: Vec<Item>,
}
impl Default for Layout {
    fn default() -> Self {
        use Kind::*;
        Self {
            name: "Confidence".into(),
            labels: Labels::default(),
            background: 0x050509,
            items: [Group, Timer, Clock, Current, Notes, Next]
                .into_iter()
                .map(Item::new)
                .collect(),
        }
    }
}
impl Layout {
    pub fn has_output(&self) -> bool {
        self.items.iter().any(|i| {
            i.visible
                && (i.kind == Kind::Output
                    || i.kind == Kind::Current && i.offset() == 0 && i.options.media)
        })
    }
    pub fn split() -> Self {
        use Kind::*;
        let mut items = [Clock, Group, Current, Next, Output, Notes]
            .into_iter()
            .map(Item::new)
            .collect::<Vec<_>>();
        for (i, rect) in [
            [40, 148, 900, 540],
            [980, 148, 900, 540],
            [40, 710, 576, 324],
            [660, 710, 1220, 324],
        ]
        .into_iter()
        .enumerate()
        {
            items[i + 2].rect = Rect(rect);
        }
        Self {
            name: "Side by side".into(),
            items,
            ..Default::default()
        }
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty() && self.name.len() <= 256,
            "Enter a stage name up to 256 bytes"
        );
        ensure!(
            (1..=MAX_ITEMS).contains(&self.items.len()),
            "A stage requires 1–{MAX_ITEMS} items"
        );
        ensure!(
            self.labels.color <= 0xffffff && self.background <= 0xffffff,
            "Invalid stage background"
        );
        for item in &self.items {
            ensure!(
                item.rect.fit() == item.rect,
                "Stage item extends outside the layout"
            );
            ensure!(
                (12..=400).contains(&item.size) && item.fg <= 0xffffff,
                "Invalid stage typography"
            );
            ensure!(
                matches!(item.align.as_str(), "left" | "right" | "center"),
                "Invalid text alignment"
            );
            item.options.validate()?;
            ensure!(item.label.len() <= 8192, "Stage text is too long");
        }
        Ok(())
    }
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut doc = json!({"id":id(),"name":self.name,"settings":{"color":format!("#{:06x}",self.background),"resolution":{"width":1920,"height":1080}},"items":{}});
        self.labels.write(&mut doc["settings"]);
        let mut order = vec![];
        for item in &self.items {
            let key = id();
            let [x, y, w, h] = item.rect.0;
            let (kind, offset, expr) = item.kind.export();
            let weight = if item.bold { "bold" } else { "normal" };
            let style = format!(
                "left: {x}px;top: {y}px;width: {w}px;height: {h}px;font-size: {}px;color: #{:06x};font-weight: {weight};",
                item.size, item.fg
            );
            let vertical = match item.options.vertical {
                -1 => "flex-start",
                1 => "flex-end",
                _ => "center",
            };
            let align = format!("text-align: {};align-items: {vertical};", item.align);
            let offset = item.options.offset.map_or(offset, i32::from);
            let mut entry = json!({"type":kind,"slideOffset":offset,"enabled":item.visible,"style":style,"align":align});
            entry["alignX"] = json!(item.align);
            item.options.write(&mut entry);
            if kind == "slide_text" {
                entry["chords"] = item.chords.write();
            }
            if kind == "timer"
                && let Some(id) = &item.timer
            {
                entry["timer"] = json!({"id":id});
            }
            if item.kind == Kind::Label
                && let Some(key) = item
                    .label
                    .strip_prefix("{#var:")
                    .and_then(|v| v.strip_suffix('}'))
                && !key.is_empty()
                && key.len() <= 230
                && !key.contains(['{', '}', '|', '?'])
                && !key.chars().any(char::is_control)
            {
                entry["type"] = json!("variable");
                entry["variable"] = json!({"id": key});
            } else if kind == "text" {
                let text = if item.kind == Kind::Label {
                    item.label.as_str()
                } else {
                    expr
                };
                entry["lines"] = Value::Array(
                    text.split('\n')
                        .map(|s| json!({"align":"","text":[{"style":"","value":s}]}))
                        .collect(),
                );
                if item.kind == Kind::Label {
                    entry["literal"] = json!(true);
                }
            }
            doc["items"][&key] = entry;
            order.push(key);
        }
        doc["itemOrder"] = json!(order);
        Ok(serde_json::to_vec(&doc)?)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() <= 2_000_000, "Stage layout exceeds 2 MB");
        let doc: Value = serde_json::from_slice(bytes)?;
        let settings = &doc["settings"];
        let size = |key: &str, default: f64| {
            settings["resolution"][key]
                .as_f64()
                .unwrap_or(default)
                .clamp(1., 32768.)
        };
        let sx = 1920. / size("width", 1920.);
        let sy = 1080. / size("height", 1080.);
        let raw = doc["items"]
            .as_object()
            .context("Expected a FreeShow stage layout (.fsstage)")?;
        ensure!(raw.len() <= MAX_ITEMS, "Too many stage items");
        let mut keys = vec![];
        for key in doc["itemOrder"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain(raw.keys().map(String::as_str))
        {
            if raw.contains_key(key) && !keys.contains(&key) {
                keys.push(key)
            }
        }
        let mut items = vec![];
        for key in keys {
            let v = &raw[key];
            if !v.is_object() {
                anyhow::bail!("Invalid stage item")
            }
            // Legacy stage files encoded the binding in the item ID.
            let mut legacy;
            let v = if let Some(id) = key
                .strip_prefix("variables#")
                .filter(|_| v["type"].is_null())
            {
                legacy = v.clone();
                legacy["type"] = json!("variable");
                legacy["variable"] = json!({"id":id});
                &legacy
            } else {
                v
            };
            let layer = Layer::read(0, v);
            let tag = v["type"].as_str().unwrap_or(key);
            let offset = if v["slideOffset"].is_null() {
                0
            } else {
                v["slideOffset"]
                    .as_i64()
                    .or_else(|| v["slideOffset"].as_str()?.parse().ok())
                    .context("Invalid stage offset")?
            };
            use Kind::*;
            let kind = match (tag, offset) {
                ("slide_text", 1) => Next,
                ("slide_text", _) => Current,
                ("slide_notes", 1) => NextNotes,
                ("slide_notes", _) => Notes,
                ("slide_tracker", _) => Position,
                ("timer", _) => Timer,
                ("variable", _) if crate::variables::linked_item(v).is_some() => Label,
                ("clock", _) => Clock,
                ("metronome", _) => Metronome,
                ("current_output", _) => Output,
                ("chat", _) => Chat,
                ("text", _) if v["literal"] == true => Label,
                ("text", _) => match layer.text.as_str() {
                    "{slide_group}" => Group,
                    "{slide_group_next}" => NextGroup,
                    "{show_name}" => Title,
                    "{message}" => Message,
                    _ => Label,
                },
                _ => anyhow::bail!("Unsupported stage item {tag} with offset {offset}"),
            };
            let [x, y, w, h] = layer.bounds;
            let scale = |v: f32, k: f64| (v as f64 * k).round() as i32;
            // A percentage is already relative to the full stage. Pixel
            // coordinates, in contrast, follow the original canvas scale.
            let dimension = |key: &str, fallback: f32, axis: f64, k: f64| {
                let style = v["style"].as_str().unwrap_or("");
                if let Some(raw) = crate::show::css(style, key) {
                    if let Some(p) = raw.strip_suffix('%')
                        && let Ok(n) = p.parse::<f64>()
                        && n.is_finite()
                    {
                        return (n * axis / 100.).round() as i32;
                    }
                    if let Ok(n) = raw.trim_end_matches("px").parse::<f64>()
                        && n.is_finite()
                    {
                        return (n * k).round() as i32;
                    }
                }
                fallback.round() as i32
            };
            let rect = Rect([
                dimension("left", x, 1920., sx),
                dimension("top", y, 1080., sy),
                dimension("width", w, 1920., sx),
                dimension("height", h, 1080., sy),
            ])
            .fit();
            items.push(Item {
                kind,
                rect,
                options: Options::read(v, kind, offset)?,
                chords: crate::chords::Style::read(v),
                visible: v["enabled"] != false,
                timer: v["timer"]["id"]
                    .as_str()
                    .filter(|id| kind == Timer && !id.is_empty())
                    .map(str::to_owned),
                fg: layer.fg,
                size: scale(layer.size, sy).clamp(12, 400) as u16,
                bold: layer.bold,
                align: match v["alignX"].as_str().unwrap_or(layer.align.as_str()) {
                    "left" => "left",
                    "right" => "right",
                    _ => "center",
                }
                .into(),
                label: if kind == Label {
                    layer.text
                } else {
                    String::new()
                },
            });
        }
        let layout = Self {
            labels: Labels::read(settings),
            name: doc["name"].as_str().unwrap_or("Imported").into(),
            background: color(settings["color"].as_str().unwrap_or(""), 0),
            items,
        };
        layout.validate()?;
        Ok(layout)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Book {
    /// Local references survive edits, renames and reordering. Imported files
    /// never get to choose their display binding or take over an existing ID.
    #[serde(default)]
    pub keys: Vec<String>,
    pub active: Option<usize>,
    pub layouts: Vec<Arc<Layout>>,
}
impl Book {
    pub fn assign_keys(&mut self) {
        while self.keys.len() < self.layouts.len() {
            self.keys.push(id());
        }
    }
    pub fn pinned(&self, key: &str) -> Option<&Arc<Layout>> {
        self.keys
            .iter()
            .position(|k| k == key)
            .and_then(|i| self.layouts.get(i))
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            self.layouts.len() <= MAX_LAYOUTS,
            "Save up to {MAX_LAYOUTS} stage layouts"
        );
        ensure!(
            self.active.is_none_or(|n| n < self.layouts.len()),
            "Active stage layout missing"
        );
        ensure!(
            self.keys.is_empty() || self.keys.len() == self.layouts.len(),
            "Invalid stage references"
        );
        let mut seen = std::collections::HashSet::new();
        for key in &self.keys {
            ensure!(
                key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()) && seen.insert(key),
                "Invalid stage layout identifier"
            );
        }
        for l in &self.layouts {
            l.validate()?;
        }
        Ok(())
    }
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut book: Self = serde_json::from_slice(&bytes)?;
        book.validate()?;
        book.assign_keys();
        Ok(book)
    }
    pub fn write(&self, path: &Path) -> Result<()> {
        self.validate()?;
        crate::show::save(path, &serde_json::to_vec(self)?)
    }
    pub fn remove(&mut self, i: usize) -> Result<()> {
        ensure!(i < self.layouts.len(), "Stage layout missing");
        self.layouts.remove(i);
        if i < self.keys.len() {
            self.keys.remove(i);
        }
        self.active = self.active.and_then(|n| {
            if n == i {
                None
            } else if n > i {
                Some(n - 1)
            } else {
                Some(n)
            }
        });
        Ok(())
    }
}
