//! A normal take evaluates only the slide's visual style keyframes. It
//! never dispatches commands, loads media, or arms the timeline transport.
use super::{Rate, actions, style::Styles};
use crate::{Cue, Screen, V};
use std::{sync::Arc, time::Instant};

#[derive(Clone)]
pub(crate) struct Live {
    styles: Arc<Styles>,
    source: Option<Arc<Cue>>,
    looping: bool,
    end: u64,
    rate: Rate,
    stamp: Instant,
    position: f64,
    held: bool,
    manual: bool,
}
impl Live {
    pub(crate) fn new(raw: &V, rate: Rate, now: Instant) -> Option<Self> {
        let rows = actions(raw);
        if rows.is_empty() || rows.len() > 10000 {
            return None;
        }
        let styles = Styles::visual(rows).ok()?;
        // A single keyframe or constant loop sets a static pose. No
        // high-frequency timer should keep running for it.
        let end = if styles.moving() { styles.end() } else { 0 };
        Some(Self {
            styles: Arc::new(styles),
            source: None,
            looping: raw["loop"] == true,
            end,
            rate,
            stamp: now,
            position: if rate.0 < 0. { end as f64 } else { 0. },
            held: false,
            manual: false,
        })
    }
    fn moving(&self) -> bool {
        !self.manual
            && !self.held
            && self.rate.0 != 0.
            && self.end > 0
            && (self.looping
                || if self.rate.0 < 0. {
                    self.position > 0.
                } else {
                    self.position < self.end as f64
                })
    }
    fn advance(&mut self, now: Instant) -> bool {
        let before = self.position as u64;
        if self.moving() {
            self.position = self.rate.advance(
                self.position,
                now.saturating_duration_since(self.stamp),
                self.end,
                self.looping,
            );
        }
        self.stamp = now;
        before != self.position as u64
    }
    fn apply(&self, current: &mut Option<Arc<Cue>>) -> bool {
        if let Some(cue) = current {
            return self
                .styles
                .apply(cue, self.position as u64, self.source.as_deref());
        }
        false
    }
}

impl Screen {
    pub(crate) fn slide_moving(&self) -> bool {
        self.slide_animation.as_ref().is_some_and(Live::moving)
    }
    pub(crate) fn hold_slide(&mut self, locked: bool) {
        if let Some(track) = self.slide_animation.as_mut()
            && locked != track.held
        {
            // Freeze the last displayed position; never catch up the wall
            // time spent locked when the operator releases the output.
            track.held = locked;
            track.stamp = Instant::now();
        }
    }
    pub(crate) fn restore_slide_keys(&mut self) {
        if let Some(track) = &mut self.slide_animation {
            // A reveal or dynamic substitution supplies a fresh, unscaled
            // version of the text. Keep font ratios and the original rotation anchor across keyframes.
            if track.styles.uses_source() {
                track.source = self.current.clone();
            }
            track.apply(&mut self.current);
        }
    }
    pub(crate) fn slide_pulse(&mut self, now: Instant) -> bool {
        self.slide_animation
            .as_mut()
            .is_some_and(|track| track.advance(now) && track.apply(&mut self.current))
    }
    pub(super) fn change_slide_speed(&mut self, rate: Rate, now: Instant) {
        self.slide_pulse(now);
        if let Some(track) = self.slide_animation.as_mut() {
            track.rate = rate;
        }
    }
    pub(super) fn manual_slide_time(&mut self, time: u64) {
        if let Some(track) = self.slide_animation.as_mut() {
            track.manual = true;
            track.position = time as f64;
            track.apply(&mut self.current);
        }
    }
}
