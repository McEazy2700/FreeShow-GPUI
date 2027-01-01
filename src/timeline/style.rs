use super::{
    Arc, Cue, Result, V, ensure,
    sequence::{MAX, at},
    string,
};
use anyhow::Context;
use std::collections::BTreeMap;
pub const PROPERTIES: &[&str] = &["left", "top", "width", "height", "font-size"];

#[derive(Debug)]
struct Frame {
    time: u64,
    value: f64,
    curve: [f64; 4],
}
#[derive(Debug, Default)]
pub struct Styles(BTreeMap<(usize, usize), Vec<Frame>>, u64);
impl Styles {
    pub fn build(raw: &[V]) -> Result<Self> {
        Self::parse(raw, true)
    }
    pub fn visual(raw: &[V]) -> Result<Self> {
        Self::parse(raw, false)
    }
    fn parse(raw: &[V], strict: bool) -> Result<Self> {
        ensure!(raw.len() <= 10000, "Too many keyframes");
        let mut style = Self::default();
        let mut count = 0;
        for a in raw {
            let d = &a["data"];
            if a["type"] != "style" {
                ensure!(!strict, "Invalid keyframe");
                continue;
            }
            let Some(key) = PROPERTIES.iter().position(|&p| p == string(&d["key"])) else {
                ensure!(!strict, "Unsupported keyframe property");
                continue;
            };
            ensure!(
                a["time"]
                    .as_f64()
                    .is_some_and(|n| (0.0..=MAX as f64).contains(&n)),
                "Invalid keyframe time"
            );
            let duration = a["duration"].as_f64().unwrap_or(0.);
            ensure!(
                (0.0..=(MAX - at(a)) as f64 / 1000.).contains(&duration),
                "Invalid keyframe duration"
            );
            let value = d["value"]
                .as_f64()
                .or_else(|| {
                    let token = d["value"].as_str()?.trim();
                    token.strip_suffix("px").unwrap_or(token).parse().ok()
                })
                .filter(|n| n.is_finite() && n.abs() <= 1_000_000.)
                .context("Expected a numeric keyframe")?;
            let e = &a["easing"];
            let get = |name: &str, default: f64| e[name].as_f64().unwrap_or(default).clamp(0., 1.);
            let curve = [
                get("x1", 0.58),
                get("y1", 1.),
                get("x2", 0.42),
                get("y2", 0.),
            ];
            let default = [V::from(0)];
            let indexes = if d["indexes"].is_null() {
                default.as_slice()
            } else {
                d["indexes"]
                    .as_array()
                    .context("Invalid keyframe targets")?
                    .as_slice()
            };
            for item in indexes {
                style.1 = style.1.max(at(a) + (duration * 1000.).round() as u64);
                count += 1;
                ensure!(count <= 10000, "Too many animation tracks");
                style
                    .0
                    .entry((item.as_u64().context("Invalid item index")? as usize, key))
                    .or_default()
                    .push(Frame {
                        time: at(a),
                        value,
                        curve,
                    });
                ensure!(style.0.len() <= 256, "Too many animation tracks");
            }
        }
        for frames in style.0.values_mut() {
            frames.sort_by_key(|f| f.time);
        }
        ensure!(!style.0.is_empty(), "Add keyframes before playing");
        Ok(style)
    }
    pub fn moving(&self) -> bool {
        self.0
            .values()
            .any(|frames| frames.windows(2).any(|pair| pair[0].value != pair[1].value))
    }
    pub fn end(&self) -> u64 {
        self.1
    }
    pub fn scales_text(&self) -> bool {
        self.0.keys().any(|&(_, key)| key == 4)
    }
    pub fn apply(&self, slide: &mut Arc<Cue>, time: u64, source: Option<&Cue>) -> bool {
        let mut changed = false;
        for (&(item, key), frames) in &self.0 {
            let Ok(index) = slide.layers.binary_search_by_key(&item, |layer| layer.item) else {
                continue;
            };
            let n = frames.partition_point(|f| f.time <= time);
            let value = if n == 0 {
                frames[0].value
            } else if n == frames.len() {
                frames[n - 1].value
            } else {
                let (a, b) = (&frames[n - 1], &frames[n]);
                let t = (time - a.time) as f64 / (b.time - a.time) as f64;
                let k = ease(t, a.curve[2], a.curve[3], b.curve[0], b.curve[1]);
                a.value * (1. - k) + b.value * k
            } as f32;
            let current = &slide.layers[index];
            let old = if key == 4 {
                current.size
            } else {
                current.bounds[key]
            };
            let new = match key {
                0 | 1 => value.clamp(-4000., 4000.),
                2 | 3 => value.clamp(1., 4000.),
                _ => value.clamp(1., 400.),
            };
            if old != new {
                changed = true;
                let layers = Arc::make_mut(&mut Arc::make_mut(slide).layers);
                let layer = &mut layers[index];
                if key == 4 {
                    // Scaling the previous frame compounds rounding and the
                    // minimum/maximum point size clamps on mixed-size runs.
                    let base = source
                        .and_then(|cue| {
                            // Timed items can expire earlier in the stack.
                            // A visual index then points to a different item
                            // in the unscaled snapshot, even with identical text.
                            cue.layers
                                .get(index)
                                .filter(|l| l.item == item)
                                .or_else(|| cue.layers.iter().find(|l| l.item == item))
                        })
                        .filter(|l| l.text == layer.text)
                        .unwrap_or(layer);
                    layer.rich = base.rich.for_output(
                        new / base.size.max(1.),
                        None,
                        None,
                        None,
                        false,
                        None,
                    );
                    layer.size = new;
                } else {
                    layer.bounds[key] = new;
                    if key >= 2 {
                        layer.rich = layer.rich.prefix(layer.text.len());
                    }
                }
            }
        }
        changed
    }
}

fn ease(t: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let bezier = |u: f64, a: f64, b: f64| {
        3. * (1. - u).powi(2) * u * a + 3. * (1. - u) * u * u * b + u.powi(3)
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..20 {
        let mid = (lo + hi) / 2.;
        if bezier(mid, x1, x2) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bezier((lo + hi) / 2., y1, y2)
}

#[cfg(test)]
#[test]
fn an_expired_sibling_does_not_change_the_font_keyframe_source() {
    use crate::{Screen, Show, json};
    use std::time::{Duration, Instant};
    let mut show = Show::new("Title", &[("A", "Caption")]);
    let id = show.cues[0].id.clone();
    let slide = &mut show.data["slides"][&id];
    let mut fleeting = crate::show::make_item("Big small");
    fleeting["actions"]["displayDuration"] = json!(0.3);
    let caption = json!({"lines":[{"text":[
        {"value":"Big ","style":"font-size:90px;"},
        {"value":"small","style":"font-size:27px;"}
    ]}]});
    slide["items"] = json!([fleeting, caption]);
    let frame = |time, value| {
        json!({"type":"style","time":time,
        "data":{"key":"font-size","value":value,"indexes":[1]}})
    };
    slide["timeline"] = json!({"actions":[frame(0,1),frame(1000,90)]});
    show.compile().unwrap();
    let original = show.cues[0].layers[1].rich.animation_metrics().unwrap();
    let mut screen = Screen::default();
    screen.take(&show, 0);
    assert_eq!(screen.current.as_ref().unwrap().layers[1].size, 1.);
    assert!(screen.expire_items(Instant::now() + Duration::from_secs(1)));
    screen.manual_slide_time(1000);
    let visible = &screen.current.as_ref().unwrap().layers;
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].item, 1);
    assert_eq!(visible[0].size, 90.);
    assert_eq!(visible[0].rich.animation_metrics().unwrap(), original);
}
