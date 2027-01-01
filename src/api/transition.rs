//! Session playback overrides shared by local controls and the transport API.
//! Neither action edits a show or starts a show/project timeline.
use super::{Desk, Scope};
use crate::transition::{DIRECTIONS, EASINGS, Transition};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use serde_json::Value;
use std::time::Instant;

#[derive(Debug, Copy, Clone, PartialEq)]
pub(crate) struct Rate(pub(super) f64);
impl Default for Rate {
    fn default() -> Self {
        Self(1.)
    }
}
impl Rate {
    pub(super) fn checked(value: f64) -> Result<Self> {
        ensure!(
            (-10.0..=10.).contains(&value),
            "Use a slide speed between −10 and 10"
        );
        Ok(Self(value))
    }
    pub(super) fn label(self) -> String {
        format!("{:.1}%", self.0 * 100.).replace(".0%", "%")
    }
    pub(super) fn advance(
        self,
        base: f64,
        delta: std::time::Duration,
        end: u64,
        looping: bool,
    ) -> f64 {
        let pos = base + delta.as_secs_f64() * 1000. * self.0;
        if looping && end > 0 && self.0 != 0. {
            pos.rem_euclid(end as f64)
        } else {
            pos.clamp(0., end as f64)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PlaybackStyle {
    Transition { media: bool, value: Transition },
    Speed(Rate),
}
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Defaults {
    pub(crate) transitions: [Option<Transition>; 2],
    pub(crate) speed: Rate,
}

impl PlaybackStyle {
    pub(crate) fn parse(data: &Value) -> Result<Self> {
        match data["action"].as_str() {
            Some("change_slide_timeline_speed") => {
                let v = match &data["value"] {
                    Value::Null => 1.,
                    n => n.as_f64().context("Use a numeric speed multiplier")?,
                };
                return Ok(Self::Speed(Rate::checked(v)?));
            }
            Some("change_transition") => {}
            _ => anyhow::bail!("Unknown playback setting"),
        }
        let media = match data.get("id") {
            None => false,
            Some(id) if id == "text" => false,
            Some(id) if id == "media" => true,
            _ => anyhow::bail!("Choose text or media"),
        };
        if let Some(kind) = data.get("type") {
            ensure!(
                matches!(
                    kind.as_str(),
                    Some(
                        "none" | "fade" | "crossfade" | "slide" | "scale" | "spin" | "fly" | "blur"
                    )
                ),
                "Unknown transition"
            );
        }
        if let Some(easing) = data.get("easing") {
            ensure!(EASINGS.iter().any(|&v| easing == v), "Unknown easing");
        }
        if let Some(custom) = data.get("custom") {
            ensure!(
                custom.is_object() && DIRECTIONS.iter().any(|&v| custom["direction"] == v),
                "Invalid slide direction"
            );
        }
        for (key, max) in [
            ("duration", 60_000.),
            ("delay", 60_000.),
            ("fadeInOffset", 100.),
        ] {
            if let Some(value) = data.get(key) {
                ensure!(
                    value.as_f64().is_some_and(|x| (0.0..=max).contains(&x)),
                    "Invalid transition {key}"
                );
            }
        }
        let mut value = Transition::part(data, media);
        // FreeShow updateTransition defaults to 500ms for both IDs, unlike
        // the stock 800ms media transition used before a command arrives.
        if data.get("duration").is_none() {
            value.duration = 500;
        }
        Ok(Self::Transition { media, value })
    }
}

impl Desk {
    pub(crate) fn api_playback_style(
        &mut self,
        setting: PlaybackStyle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            !self.locked && self.page != "Edit",
            "Unlock output and leave Edit first"
        );
        match setting {
            PlaybackStyle::Transition { media, value } => {
                self.timeline.defaults.transitions[usize::from(media)] = Some(value);
                self.status = format!(
                    "{} transition • {} • {} ms",
                    if media { "Media" } else { "Text" },
                    value.kind,
                    value.duration
                );
            }
            PlaybackStyle::Speed(rate) => {
                let now = Instant::now();
                let t = &mut self.timeline;
                let manual = t.scope == Scope::Slide && t.origin.is_some();
                if manual {
                    // Re-anchor with the previous speed. Never scale the
                    // elapsed portion again when the speed changes.
                    t.pos = t.elapsed_at(now);
                    t.origin = Some((now, t.pos));
                }
                t.defaults.speed = rate;
                self.screen.change_slide_speed(rate, now);
                self.status = format!("Slide animation speed • {}", rate.label());
                if manual && rate.0 != 0. {
                    self.start_timeline_task(w, cx);
                }
            }
        }
        Ok(())
    }
}
