//! Item delays are seconds in .show documents, transition times are milliseconds.
//! A hide delay starts when the slide leaves, not when it arrives.
use crate::transition::{Pose, Transition};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timing {
    pub delays: [u32; 2],
    pub display_ms: u32,
    pub custom: Option<crate::animation::Phases>,
}
impl Timing {
    pub fn read(v: &Value) -> Self {
        let delay = |k: &str| {
            v[k].as_f64()
                .or_else(|| v[k].as_str()?.trim().parse::<f64>().ok())
                .filter(|n| n.is_finite())
                .map_or(0, |s| (s.clamp(0., 86400.) * 1000.).round() as u32)
        };
        let t = &v["transition"];
        Self {
            delays: [delay("showTimer"), delay("hideTimer")],
            display_ms: delay("displayDuration"),
            custom: crate::animation::Phases::read(t),
        }
    }
    fn settings(self, t: Transition, enter: bool, between: bool) -> (u32, Transition) {
        let index = usize::from(!enter);
        let transition = self
            .custom
            .and_then(|s| s.choose(enter, between))
            .unwrap_or(t);
        (self.delays[index], transition)
    }
    pub fn end(self, t: Transition, enter: bool, between: bool) -> u32 {
        let (delay, t) = self.settings(t, enter, between);
        delay + t.total()
    }
    pub fn pose(self, t: Transition, ms: u32, enter: bool, between: bool) -> Option<Pose> {
        let (delay, t) = self.settings(t, enter, between);
        if ms < delay {
            return (!enter).then_some(Pose::REST);
        }
        let (out, incoming) = t.poses(ms - delay);
        if enter { incoming } else { out }
    }
    pub fn changing(self, t: Transition, ms: u32, enter: bool, between: bool) -> bool {
        let (delay, t) = self.settings(t, enter, between);
        (delay.saturating_sub(130)..delay + t.total()).contains(&ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn cut_with_delay_holds_outgoing_and_defers_incoming() {
        let t = Transition::read(&Value::Null, false);
        let item =
            Timing::read(&json!({"transition":{"type":"none"},"showTimer":1.25,"hideTimer":2}));
        assert_eq!(item.pose(t, 1249, true, true), None);
        assert_eq!(item.pose(t, 1250, true, true), Some(Pose::REST));
        assert_eq!(item.pose(t, 1999, false, true), Some(Pose::REST));
        assert_eq!(item.pose(t, 2000, false, true), None);
        assert!(!item.changing(t, 100, true, true));
    }
    #[test]
    fn item_transition_overrides_slide() {
        let t = Transition::read(&json!({"type":"none"}), false);
        let item = Timing::read(
            &json!({"transition":{"in":{"type":"none"},"between":{"type":"crossfade","duration":800,"easing":"linear"}}}),
        );
        assert_eq!(item.pose(t, 400, true, false), Some(Pose::REST));
        assert_eq!(item.pose(t, 400, true, true).unwrap().opacity, 0.5);
        assert_eq!(item.end(t, true, true), 800);
        assert_eq!(
            Timing::read(&json!({"showTimer":-4,"hideTimer":1e15})).delays,
            [0, 86400000]
        );
    }
}
