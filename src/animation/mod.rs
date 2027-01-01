//! Native item animation. All displays use the same monotonic take timestamp.
//! A scrolling layer or an active transition schedules its own repaint.
mod editor;
mod expiry;
mod marquee;
pub(crate) mod spin;
#[cfg(test)]
mod tests;
mod view;

use crate::{
    Screen,
    transition::{Pose, Take, Transition},
};
use serde_json::Value;
use std::time::Instant;

pub use editor::{Action, Draft};
pub(crate) use expiry::Expiry;
pub use marquee::Marquee;
pub use spin::rotated;
pub(crate) use spin::{warm, warming};

const KINDS: [&str; 8] = [
    "none",
    "fade",
    "crossfade",
    "slide",
    "scale",
    "blur",
    "spin",
    "fly",
];
const PHASES: [&str; 3] = ["in", "out", "between"];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Phases {
    pub base: Option<Transition>,
    pub parts: [Option<Transition>; 3],
}
impl Phases {
    pub fn read(raw: &Value) -> Option<Self> {
        if !raw.is_object() {
            return None;
        }
        let parse = |v: &Value| {
            let mut t = Transition::part(v, false);
            // Local item defaults have no extra fade-in lag.
            if v["fadeInOffset"].is_null() {
                t.offset = 0;
            }
            if t.kind == "spin" {
                spin::warm();
            }
            t
        };
        let base = raw["type"].is_string().then(|| parse(raw));
        let parts = PHASES.map(|phase| raw[phase].is_object().then(|| parse(&raw[phase])));
        Some(Self { base, parts })
    }
    pub fn choose(self, enter: bool, between: bool) -> Option<Transition> {
        let edge = self.parts[usize::from(!enter)];
        if between {
            self.parts[2].or(self.base).or(edge)
        } else {
            edge.or(self.base)
        }
    }
}

/// Rotation::draw uses the rotated bounding box for text and panel art.
/// Keep stills on their ordinary raster path to avoid decoding and caching
/// a new image for each animation frame.
pub(crate) fn turn(layer: &crate::Layer, spin: f32) -> Option<(crate::rotation::Rotation, f32)> {
    if spin.abs() < 0.01 || layer.image.is_some() {
        return layer.rotation.map(|r| (r, 0.));
    }
    let base = layer
        .rotation
        .or_else(|| crate::rotation::Rotation::editable("", layer))?;
    let angle = base.degrees() + spin;
    let turn = base.at(angle);
    // Preserve sub-hundredth text angles, even when crossing zero.
    let extra = if angle.abs() < 0.01 {
        360.
    } else {
        angle - turn.degrees()
    };
    Some((turn, extra))
}

pub fn samples(p: Pose, scale: f32) -> impl Iterator<Item = (f32, f32, f32)> {
    // Approximate a soft lens with a small separable Gaussian kernel. Alpha
    // compensates for the renderer's source-over blend at each sample.
    const WEIGHTS: [f32; 9] = [1., 2., 1., 2., 4., 2., 1., 2., 1.];
    let radius = p.blur * scale;
    let blur = radius > 0.12;
    let mut remaining = 1.;
    (0..if blur { 9 } else { 1 }).map(move |i| {
        if !blur {
            return (0., 0., p.opacity);
        }
        let weight = p.opacity * WEIGHTS[i] / 16.;
        let alpha = weight / remaining;
        remaining -= weight;
        (
            (i % 3) as f32 * radius - radius,
            (i / 3) as f32 * radius - radius,
            alpha.clamp(0., 1.),
        )
    })
}

#[derive(Clone, Copy)]
pub struct Visibility {
    pub change: Take,
    pub enter: bool,
}
impl Screen {
    // A manual text clear has no incoming slide, so it uses the individual
    // out transitions. A full blackout and independent output masks stay immediate.
    pub fn toggle_text(&mut self) {
        self.hide_text = !self.hide_text;
        let enter = !self.hide_text;
        self.item_visibility = None;
        let Some(c) = &self.current else {
            return;
        };
        let cut = Transition::read(&serde_json::json!({"type":"none"}), false);
        let item_end = c
            .layers
            .iter()
            .filter_map(|l| l.timing.as_ref())
            .map(|t| t.end(cut, enter, false))
            .max()
            .unwrap_or(0);
        if item_end > 0 {
            let prior_ms = self.change.map_or(u32::MAX, |c| c.elapsed());
            self.item_visibility = Some(Visibility {
                enter,
                change: Take {
                    start: Instant::now(),
                    text: cut,
                    media: cut,
                    item_end,
                    between: false,
                    prior_ms,
                },
            });
            self.change = None;
            self.previous = None;
        }
    }
    pub fn visibility_changing(&self) -> bool {
        let Some(v) = self.item_visibility else {
            return false;
        };
        let ms = v.change.elapsed();
        self.current.as_ref().is_some_and(|c| {
            c.layers
                .iter()
                .filter_map(|l| l.timing.as_ref())
                .any(|t| t.changing(v.change.text, ms, v.enter, false))
        })
    }
}
