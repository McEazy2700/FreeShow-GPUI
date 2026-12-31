//! Native FreeShow audio visualizers. Parsed slide values describe graphics
//! only. The local microphone panel exclusively owns capture and consent.
use crate::{Desk, V, show::string};
use gpui::{App, EntityId, Global, Rgba, rgb};
use std::time::{Duration, Instant};
mod editor;
mod render;
#[cfg(test)]
mod tests;
pub(crate) use editor::{Change, apply};

const STYLES: [(&str, &str); 7] = [
    ("bars", "Lines"),
    ("particles", "Particles"),
    ("kaleidoscope", "Kaleidoscope"),
    ("aurora", "Aurora"),
    ("horizon", "Horizon"),
    ("orbit", "Orbit"),
    ("soft-spectrum", "Soft spectrum"),
];
const PALETTES: [(&str, [u32; 6]); 4] = [
    (
        "ocean",
        [0x07111f, 0x10142d, 0x7fe6ff, 0x20ccdd, 0x5b73e7, 0xbe4cb9],
    ),
    (
        "violet",
        [0x0c0a1d, 0x19132b, 0xc2aeff, 0x9169e6, 0x557ee6, 0xcd70d2],
    ),
    (
        "ember",
        [0x1a0d12, 0x251419, 0xffbe82, 0xf57b48, 0xca5269, 0xf2b05d],
    ),
    (
        "forest",
        [0x07140f, 0x10221d, 0x95edc5, 0x40c28f, 0x4197b1, 0x97c26f],
    ),
];
#[derive(Clone, Copy, Debug)]
pub struct Visual {
    kind: usize,
    palette: usize,
    padding: f32,
    ink: Option<Rgba>,
}
impl Visual {
    pub fn read(item: &V) -> Self {
        let v = &item["visualizer"];
        let padding = v["padding"]
            .as_f64()
            .or_else(|| string(&v["padding"]).parse().ok())
            .filter(|n| n.is_finite())
            .unwrap_or(0.);
        Self {
            kind: STYLES.iter().position(|s| s.0 == v["type"]).unwrap_or(0),
            palette: PALETTES
                .iter()
                .position(|p| p.0 == v["palette"])
                .unwrap_or(0),
            padding: padding.clamp(0., 64.) as f32,
            ink: crate::decoration::paint(string(&v["color"])).filter(|c| c.a > 0.),
        }
    }
    fn ambient(self) -> bool {
        self.kind >= 3
    }
}

// Retain only the latest levels. No PCM or OS device handles leave microphone.
// A painted view subscribes once per frame, so invisible slides and closed
// windows cannot keep analysis or animation running.
struct Display {
    viewers: Vec<EntityId>,
    ambient: bool,
    driving: bool,
    start: Instant,
    last: Instant,
    bands: [f32; 128],
}
impl Global for Display {}
impl Default for Display {
    fn default() -> Self {
        let start = Instant::now();
        Self {
            viewers: vec![],
            ambient: false,
            driving: false,
            start,
            last: start,
            bands: [0.; 128],
        }
    }
}
impl Display {
    fn observe(&mut self, id: EntityId, ambient: bool) {
        self.ambient |= ambient;
        if !self.viewers.contains(&id) && self.viewers.len() < 64 {
            self.viewers.push(id);
        }
    }
    fn step(
        &mut self,
        now: Instant,
        drive: bool,
        read: impl FnOnce() -> Option<[f32; 128]>,
    ) -> bool {
        let stop = self.driving && !drive;
        if stop {
            self.bands.fill(0.);
            self.driving = false;
        }
        if self.viewers.is_empty() || !(self.ambient || drive || stop) {
            return false;
        }
        if !stop && now.saturating_duration_since(self.last) < Duration::from_millis(31) {
            return false;
        }
        self.last = now;
        self.driving = drive;
        self.ambient = false;
        if let Some(levels) = drive.then(read).flatten() {
            for (old, new) in self.bands.iter_mut().zip(levels) {
                // Fast attack, slower release. Exact silence clears immediately.
                *old = if new == 0. { 0. } else { new.max(*old * 0.76) };
            }
        } else {
            self.bands.fill(0.);
        }
        true
    }
}

impl Desk {
    pub(crate) fn tick_visualizers(&self, cx: &mut App) -> bool {
        if cx.try_global::<Display>().is_none() {
            return false;
        }
        let now = Instant::now();
        let display = cx.global_mut::<Display>();
        let active = self.microphone.visual_active();
        let animated = !display.viewers.is_empty() && (active || display.ambient);
        if display.step(now, active, || self.microphone.visual_bands(now)) {
            for entity in std::mem::take(&mut display.viewers) {
                cx.notify(entity);
            }
        }
        animated
    }
}
