//! Persist the platform's stable monitor identity, never its current order.
//! The first two slots are the primary audience and stage respectively.
use crate::stage::Target;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const STAGE: usize = 1;
pub const MAX_OUTPUTS: usize = 16;
pub const SIZES: [[u16; 2]; 5] = [
    [640, 360],
    [800, 450],
    [960, 540],
    [1280, 720],
    [1920, 1080],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Auto,
    Windowed,
    Fullscreen,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placement {
    pub monitor: Option<String>,
    pub mode: Mode,
    pub size: [u16; 2],
}
impl Default for Placement {
    fn default() -> Self {
        Self {
            monitor: None,
            mode: Mode::Auto,
            size: [800, 450],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Text,
    Media,
    Message,
    Timer,
    Drawing,
}
impl Layer {
    pub const ALL: [Self; 5] = [
        Self::Text,
        Self::Media,
        Self::Message,
        Self::Timer,
        Self::Drawing,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "Slide text",
            Self::Media => "Background & media",
            Self::Message => "Overlays",
            Self::Timer => "Timers",
            Self::Drawing => "Drawing",
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hidden {
    pub text: bool,
    pub media: bool,
    pub message: bool,
    pub timer: bool,
    pub drawing: bool,
}
impl Hidden {
    pub fn hidden(&self, layer: Layer) -> bool {
        match layer {
            Layer::Text => self.text,
            Layer::Media => self.media,
            Layer::Message => self.message,
            Layer::Timer => self.timer,
            Layer::Drawing => self.drawing,
        }
    }
    pub fn toggle(&mut self, layer: Layer) {
        let hidden = match layer {
            Layer::Text => &mut self.text,
            Layer::Media => &mut self.media,
            Layer::Message => &mut self.message,
            Layer::Timer => &mut self.timer,
            Layer::Drawing => &mut self.drawing,
        };
        *hidden = !*hidden;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    // Slots 0 and 1 retain their original audience and operator stage
    // roles. Extra outputs have permanent IDs for remote addressing.
    pub routing_id: Option<String>,
    pub stage: Option<Target>,
    pub scene_id: Option<String>,
    pub placement: Placement,
    pub hidden: Hidden,
    pub style: crate::styles::Style,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config(pub Vec<Profile>);
impl Default for Config {
    fn default() -> Self {
        Self(vec![Profile::default(); 2])
    }
}
impl Config {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (2..=MAX_OUTPUTS).contains(&self.0.len()),
            "Expected 2 to {MAX_OUTPUTS} output profiles"
        );
        let mut keys = std::collections::HashSet::new();
        for (i, p) in self.0.iter().enumerate() {
            if let Some(id) = &p.routing_id {
                ensure!(
                    i > STAGE
                        && id.len() == 32
                        && id.bytes().all(|c| c.is_ascii_hexdigit())
                        && keys.insert(id),
                    "Invalid display ID"
                );
            }
            if let Some(target) = &p.stage {
                ensure!(
                    i >= STAGE && p.scene_id.is_none(),
                    "Invalid stage display binding"
                );
                target.validate()?;
            }
            if let Some(id) = &p.scene_id {
                ensure!(
                    id.starts_with("gpui:") && id.len() <= 128 && keys.insert(id),
                    "Invalid scene output binding"
                );
            }
            p.style.validate()?;
            let [w, h] = p.placement.size;
            ensure!(
                (320..=8192).contains(&w) && (180..=8192).contains(&h),
                "Window width must be 320–8192 and height 180–8192"
            );
            ensure!(
                p.placement
                    .monitor
                    .as_ref()
                    .is_none_or(|s| !s.is_empty() && s.len() <= 128),
                "Invalid display identifier"
            );
        }
        Ok(())
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;
        crate::show::save(path, &serde_json::to_vec(self)?)
    }
    pub fn load(path: &Path, legacy: Option<usize>, devices: &[Device]) -> Result<Self> {
        let config: Config = match std::fs::read(path) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut config = Self::default();
                config.0[0].placement.monitor =
                    legacy.and_then(|i| devices.get(i)).map(|d| d.key.clone());
                config
            }
            Err(e) => return Err(e.into()),
        };
        config.validate()?;
        Ok(config)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub key: String,
    pub bounds: [i32; 4],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub key: String,
    pub fullscreen: bool,
    pub requested: Placement,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Closed,
    Open(Binding),
    Suspended(Binding),
}
impl State {
    pub fn binding(&self) -> Option<&Binding> {
        match self {
            Self::Closed => None,
            Self::Open(b) | Self::Suspended(b) => Some(b),
        }
    }
    // A user close cancels the route. A missing monitor suspends it until
    // the same identity comes back, even if a different screen takes its slot.
    pub fn reconcile(&self, devices: &[Device], live: bool) -> Self {
        let Some(b) = self.binding() else {
            return Self::Closed;
        };
        if !devices.iter().any(|d| d.key == b.key) {
            return Self::Suspended(b.clone());
        }
        if live || matches!(self, Self::Suspended(_)) {
            Self::Open(b.clone())
        } else {
            Self::Closed
        }
    }
}

impl Config {
    pub fn target(&self, i: usize) -> Option<&Target> {
        if i == STAGE {
            self.0.get(i)?.stage.as_ref().or(Some(&Target::Follow))
        } else {
            self.0.get(i)?.stage.as_ref()
        }
    }
    pub fn title(&self, i: usize) -> String {
        if i == 0 {
            return "Audience".into();
        }
        if i == STAGE {
            return "Stage".into();
        }
        let stage = self.target(i).is_some();
        let rank = (0..=i)
            .filter(|&n| self.target(n).is_some() == stage)
            .count();
        if stage {
            format!("Stage {rank}")
        } else {
            format!("Audience {rank}")
        }
    }
    pub fn resolve(
        &self,
        i: usize,
        devices: &[Device],
        operator: Option<&str>,
        states: &[State],
    ) -> Result<Binding> {
        let request = &self.0[i].placement;
        let local = operator
            .filter(|id| devices.iter().any(|d| d.key == *id))
            .or_else(|| devices.first().map(|d| d.key.as_str()));
        let target = if let Some(target) = &request.monitor {
            Some(target.as_str())
        } else if self.target(i).is_some() {
            local
        } else {
            // Automatic audience routing never claims the explicitly assigned stage.
            devices
                .iter()
                .find(|d| {
                    Some(d.key.as_str()) != local
                        && !self.0.iter().enumerate().any(|(n, p)| {
                            self.target(n).is_some() && p.placement.monitor.as_ref() == Some(&d.key)
                        })
                        && !states
                            .iter()
                            .enumerate()
                            .any(|(n, s)| n != i && s.binding().is_some_and(|b| b.key == d.key))
                })
                .map(|d| d.key.as_str())
                .or(local)
        };
        let key = target.ok_or_else(|| anyhow::anyhow!("No display is connected"))?;
        ensure!(
            devices.iter().any(|d| d.key == key),
            "{} display disconnected. Select a connected display",
            self.title(i)
        );
        let fullscreen = match request.mode {
            Mode::Fullscreen => true,
            Mode::Windowed => false,
            Mode::Auto => Some(key) != local,
        };
        let binding = Binding {
            key: key.to_owned(),
            fullscreen,
            requested: request.clone(),
        };
        self.check_conflicts(i, &binding, states)?;
        Ok(binding)
    }
    pub fn check_conflicts(&self, i: usize, target: &Binding, states: &[State]) -> Result<()> {
        for (n, state) in states.iter().enumerate() {
            if n != i
                && let State::Open(other) = state
                && other.key == target.key
            {
                ensure!(
                    !target.fullscreen && !other.fullscreen,
                    "{} is already on this display. Choose another display or use windowed mode for both",
                    self.title(n)
                );
            }
        }
        Ok(())
    }
}
pub fn window_rect(display: [i32; 4], size: [u16; 2], slot: usize) -> [i32; 4] {
    let [x, y, w, h] = display;
    let width = w.max(1).min(i32::from(size[0]));
    let height = h.max(1).min(i32::from(size[1]));
    let shift = ((slot.saturating_sub(1) % 7) as i32) * 24;
    let left = (w - width).max(0);
    let top = (h - height).max(0);
    [
        x.saturating_add((left / 2 + shift).min(left)),
        y.saturating_add((top / 2 + shift).min(top)),
        width,
        height,
    ]
}
