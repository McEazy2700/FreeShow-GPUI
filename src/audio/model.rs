//! Playlist preferences mirror FreeShow's audioPlaylists map. A separate
//! entry per song makes repeated files with different cue ranges independent.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub const LIMIT: usize = 4096;
pub const MAX_TIME: u64 = 86_400_000;
pub type Lists = BTreeMap<String, Playlist>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Cue {
    pub name: String,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    pub fade_in_ms: u64,
    pub fade_out_ms: u64,
    pub level: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects: Option<super::effects::Applied>,
}
impl Default for Cue {
    fn default() -> Self {
        Self {
            name: String::new(),
            start_ms: 0,
            end_ms: None,
            fade_in_ms: 0,
            fade_out_ms: 0,
            level: 100,
            effects: None,
        }
    }
}
impl Cue {
    pub fn validate(&self) -> Result<()> {
        if let Some(active) = &self.effects {
            active.validate()?;
        }
        ensure!(
            self.start_ms < MAX_TIME
                && self
                    .end_ms
                    .is_none_or(|end| end > self.start_ms && end <= MAX_TIME),
            "Out must follow In within 24 hours"
        );
        ensure!(
            self.fade_in_ms <= 60000 && self.fade_out_ms <= 60000,
            "Fades must be 0–60 seconds"
        );
        ensure!(self.level <= 100, "Use 0–100 percent");
        ensure!(self.name.len() <= 512, "Cue name is too long");
        Ok(())
    }
    pub fn end(&self, duration: u64) -> Option<u64> {
        let known = (duration > 0).then_some(duration);
        match (self.end_ms, known) {
            (Some(a), Some(b)) => Some(a.min(b)),
            _ => self.end_ms.or(known),
        }
    }
    pub fn gain(&self, volume: u8, pos: u64, end: Option<u64>, cross: u64) -> u8 {
        let scale = |ms: u64, span: u64| {
            if span == 0 {
                1.
            } else {
                (ms as f64 / span as f64).min(1.)
            }
        };
        let attack = scale(
            pos.saturating_sub(self.start_ms),
            self.fade_in_ms.max(cross),
        );
        let release = end.map_or(1., |e| scale(e.saturating_sub(pos), self.fade_out_ms));
        (self.level as f64 * volume as f64 * 0.01 * attack.min(release)).round() as u8
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Playlist {
    pub name: String,
    pub songs: Vec<PathBuf>,
    pub mode: String,
    #[serde(rename = "loop")]
    pub looping: bool,
    pub auto_next: bool,
    pub crossfade: f64,
    pub volume: f64,
    pub gpui_cues: Vec<Cue>,
    // Granted only to the current deck snapshot. Never accept stamps from a file.
    #[serde(skip)]
    pub(super) reviewed: Option<std::sync::Arc<[super::playback::Stamp]>>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
impl Default for Playlist {
    fn default() -> Self {
        Self {
            name: "New playlist".into(),
            songs: vec![],
            mode: "default".into(),
            looping: true,
            auto_next: true,
            crossfade: 0.,
            volume: 1.,
            gpui_cues: vec![],
            reviewed: None,
            extra: Default::default(),
        }
    }
}
impl Playlist {
    pub fn prepare(&mut self) -> Result<()> {
        ensure!(
            self.songs.len() <= LIMIT && self.gpui_cues.len() <= self.songs.len(),
            "Invalid playlist size"
        );
        ensure!(
            (0.0..=1.0).contains(&self.volume) && (0.0..=60.0).contains(&self.crossfade),
            "Invalid playlist levels"
        );
        ensure!(
            !self.name.trim().is_empty() && self.name.len() <= 512,
            "Enter a playlist name"
        );
        self.gpui_cues.resize(self.songs.len(), Cue::default());
        for cue in &self.gpui_cues {
            cue.validate()?;
        }
        Ok(())
    }
    pub fn level(&self) -> u8 {
        (self.volume * 100.).round() as u8
    }
    pub fn cross_ms(&self) -> u64 {
        (self.crossfade * 1000.).round() as u64
    }
    pub fn title(&self, i: usize) -> String {
        let cue = &self.gpui_cues[i];
        if cue.name.is_empty() {
            filename(&self.songs[i])
        } else {
            cue.name.clone()
        }
    }
    pub fn shift(&mut self, i: usize, delta: isize) -> Result<()> {
        let target = i.saturating_add_signed(delta);
        ensure!(
            i < self.songs.len() && target < self.songs.len(),
            "End of playlist"
        );
        self.songs.swap(i, target);
        self.gpui_cues.swap(i, target);
        Ok(())
    }
    pub fn insert(&mut self, path: PathBuf) {
        self.songs.push(path);
        self.gpui_cues.push(Cue::default());
    }
}
pub fn filename(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
pub fn seconds(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
pub fn millis(text: &str) -> Result<u64> {
    let raw = text.trim().parse::<f64>()?;
    ensure!(
        (0.0..=86400.).contains(&raw),
        "Time must be 0–86400 seconds"
    );
    Ok((raw * 1000.).round() as u64)
}
pub fn matches(path: &Path, name: &str, needle: &str) -> bool {
    needle.is_empty()
        || name.to_lowercase().contains(needle)
        || filename(path).to_lowercase().contains(needle)
}
