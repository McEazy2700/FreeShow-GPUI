//! One monotonic clock per take. Both GPUI windows sample the same start time.
//! No delayed work can overwrite a more recent take.
use serde_json::Value;
use std::{f32::consts::PI, time::Instant};

pub const KINDS: [&str; 5] = ["none", "fade", "crossfade", "slide", "scale"];
pub const EASINGS: [&str; 7] = [
    "linear", "sine", "cubic", "circ", "back", "elastic", "bounce",
];
pub const DIRECTIONS: [&str; 4] = ["left_right", "right_left", "bottom_top", "top_bottom"];
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transition {
    pub kind: &'static str,
    pub easing: &'static str,
    pub direction: &'static str,
    pub duration: u32,
    pub offset: u32,
    delay: u32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub opacity: f32,
    pub blur: f32,
    pub rotation: f32,
    pub scale: f32,
    pub left: f32,
    pub top: f32,
}
impl Pose {
    pub const REST: Self = Self {
        opacity: 1.,
        blur: 0.,
        rotation: 0.,
        scale: 1.,
        left: 0.,
        top: 0.,
    };
}
fn pick(list: &[&'static str], v: &Value, default: &'static str) -> &'static str {
    list.iter()
        .copied()
        .find(|s| v.as_str() == Some(s))
        .unwrap_or(default)
}
pub fn cycle(list: &[&'static str], v: &str) -> &'static str {
    list[(list.iter().position(|s| *s == v).unwrap_or(list.len() - 1) + 1) % list.len()]
}
fn number(v: &Value, default: u32, limit: u32) -> u32 {
    v.as_f64()
        .map_or(default, |n| n.round().clamp(0., limit as f64) as u32)
}
impl Transition {
    pub fn read(data: &Value, media: bool) -> Self {
        let v = if data["between"].is_object() {
            &data["between"]
        } else if data["in"].is_object() {
            &data["in"]
        } else {
            data
        };
        Self::part(v, media)
    }
    pub fn part(v: &Value, media: bool) -> Self {
        let kind = match v["type"].as_str() {
            Some("fly") => "fly",
            Some("spin") => "spin",
            Some("blur") => "blur",
            _ => pick(&KINDS, &v["type"], "fade"),
        };
        let duration = number(&v["duration"], if media { 800 } else { 500 }, 60000);
        Self {
            kind,
            duration,
            offset: number(
                &v["fadeInOffset"],
                if media || kind == "crossfade" { 0 } else { 50 },
                100,
            ),
            delay: number(&v["delay"], 0, 60000),
            easing: pick(&EASINGS, &v["easing"], "sine"),
            direction: pick(&DIRECTIONS, &v["custom"]["direction"], "left_right"),
        }
    }
    fn lag(self) -> u32 {
        self.duration * self.offset / 100
    }
    pub fn total(self) -> u32 {
        if self.kind == "none" || self.duration == 0 {
            0
        } else {
            self.delay + self.duration + self.lag()
        }
    }
    pub fn poses(self, ms: u32) -> (Option<Pose>, Option<Pose>) {
        if ms >= self.total() {
            return (None, Some(Pose::REST));
        }
        let progress = |delay| ((ms.saturating_sub(delay) as f32) / self.duration as f32).min(1.);
        let pose = |t: f32| {
            let t = ease(self.easing, t);
            let opacity = t.clamp(0., 1.);
            let mut pose = Pose {
                opacity,
                ..Pose::REST
            };
            match self.kind {
                "spin" => pose.rotation = t * 360.,
                "blur" => pose.blur = (1. - opacity) * 5.,
                "slide" | "fly" => {
                    if self.kind == "slide" {
                        pose.opacity = 1.;
                    }
                    match self.direction {
                        "right_left" => pose.left = 1. - t,
                        "bottom_top" => pose.top = 1. - t,
                        "top_bottom" => pose.top = t - 1.,
                        _ => pose.left = t - 1.,
                    }
                }
                "scale" => pose.scale = t.max(0.001),
                _ => {}
            }
            pose
        };
        let out = 1. - progress(self.delay);
        let incoming = progress(self.delay + self.lag());
        (
            (out > 0.).then(|| pose(out)),
            (incoming > 0.).then(|| pose(incoming)),
        )
    }
}

/// Session defaults apply only where this layout occurrence did not
/// supply its own transition. Explicit cuts and phase settings are retained.
pub(crate) fn for_take(
    show: &crate::Show,
    cue: &crate::Cue,
    defaults: [Option<Transition>; 2],
) -> [Transition; 2] {
    let mut selected = show.transitions(cue);
    let options = show.options(cue);
    for (i, key) in ["transition", "mediaTransition"].into_iter().enumerate() {
        if let Some(default) = defaults[i]
            && options[key].as_object().is_none_or(|v| v.is_empty())
        {
            selected[i] = default;
        }
    }
    selected
}
fn ease(id: &str, t: f32) -> f32 {
    if t <= 0. || t >= 1. {
        return t.clamp(0., 1.);
    }
    let bounce_out = |mut x: f32| {
        let d = 2.75;
        let base = if x < 1. / d {
            0.
        } else if x < 2. / d {
            x -= 1.5 / d;
            0.75
        } else if x < 2.5 / d {
            x -= 2.25 / d;
            0.9375
        } else {
            x -= 2.625 / d;
            0.984375
        };
        7.5625 * x * x + base
    };
    let x = 2. * t.min(1. - t);
    let y = match id {
        "sine" => return (1. - (PI * t).cos()) / 2.,
        "cubic" => x * x * x,
        "circ" => 1. - (1. - x * x).sqrt(),
        "back" => x * x * (3.5949094 * x - 2.5949094),
        "elastic" => -2f32.powf(10. * x - 10.) * ((10. * x - 10.75) * (2. * PI / 3.)).sin(),
        "bounce" => 1. - bounce_out(1. - x),
        _ => x,
    } / 2.;
    if t < 0.5 { y } else { 1. - y }
}
#[derive(Debug, Clone, Copy)]
pub struct Take {
    pub item_end: u32,
    pub prior_ms: u32,
    pub between: bool,
    pub start: Instant,
    pub text: Transition,
    pub media: Transition,
}
impl Take {
    pub fn elapsed(self) -> u32 {
        self.start.elapsed().as_millis().min(u32::MAX as u128) as u32
    }
    pub fn active(self) -> bool {
        self.elapsed() < self.text.total().max(self.media.total()).max(self.item_end)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn timing_and_offsets() {
        let fade = Transition::read(&Value::Null, false);
        assert_eq!(fade.total(), 750);
        assert_eq!(fade.poses(0), (Some(Pose::REST), None));
        assert_eq!(fade.poses(250).1, None);
        assert!(fade.poses(375).0.is_some() && fade.poses(375).1.is_some());
        assert_eq!(fade.poses(750), (None, Some(Pose::REST)));
        assert_eq!(
            Transition::read(&json!({"type":"none"}), false).poses(0),
            (None, Some(Pose::REST))
        );
        assert_eq!(Transition::read(&json!({"duration":0}), false).total(), 0);
        assert_eq!(
            Transition::read(
                &json!({"between":{"type":"fade","duration":800,"fadeInOffset":0,"delay":10}}),
                false
            )
            .total(),
            810
        );
    }
    #[test]
    fn curves_and_directions() {
        for name in EASINGS {
            assert_eq!(ease(name, 0.), 0.);
            assert_eq!(ease(name, 1.), 1.);
            for i in 0..100 {
                let x = i as f32 / 100.;
                assert!((ease(name, x) + ease(name, 1. - x) - 1.).abs() < 0.001);
            }
        }
        for direction in DIRECTIONS {
            let t = Transition::read(
                &json!({"type":"slide","custom":{"direction":direction},"duration":200,"fadeInOffset":0}),
                false,
            );
            let p = t.poses(100).1.unwrap();
            assert!((p.left.abs() + p.top.abs() - 0.5).abs() < 0.001);
            assert_eq!(p.opacity, 1.);
        }
    }
}
