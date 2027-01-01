use super::{
    Arc, Cue, Result, V, ensure,
    sequence::{MAX, at},
    string,
};
use anyhow::Context;
use std::collections::BTreeMap;
pub const PROPERTIES: &[&str] = &[
    "left",
    "top",
    "width",
    "height",
    "font-size",
    "rotate",
    "opacity",
];
const FONT: usize = 4;
const ROTATE: usize = 5;
const OPACITY: usize = 6;

/// Unitless values match FreeShow. The editor additionally accepts explicit
/// slide units, including percentages for opacity and design dimensions.
pub(super) fn number(property: &str, token: &str) -> Option<f64> {
    let token = token.trim();
    let (num, scale) = if let Some(percent) = token.strip_suffix('%') {
        (
            percent,
            match property {
                "left" | "width" => 19.2,
                "top" | "height" => 10.8,
                "opacity" => 0.01,
                _ => return None,
            },
        )
    } else {
        let unit = match property {
            "rotate" => "deg",
            "opacity" => "%",
            _ => "px",
        };
        (token.strip_suffix(unit).unwrap_or(token), 1.)
    };
    let value = num.trim().parse::<f64>().ok()? * scale;
    (value.is_finite() && value.abs() <= 1_000_000.).then_some(value)
}

pub(super) fn handles(row: &V) -> [f64; 4] {
    let e = &row["easing"];
    let get = |name: &str, default: f64, x: bool| {
        let value = e[name].as_f64().unwrap_or(default);
        if x {
            value.clamp(0., 1.)
        } else {
            value.clamp(-2., 2.)
        }
    };
    [
        get("x1", 0.58, true),
        get("y1", 1., false),
        get("x2", 0.42, true),
        get("y2", 0., false),
    ]
}

/// Use only native vectors for moving rotations. A new raster for each
/// angle would repeatedly decode photographs on the projection path.
pub(super) fn rotation(layer: &crate::Layer) -> Option<crate::rotation::Rotation> {
    if layer.image.is_some() {
        return None;
    }
    layer
        .rotation
        .or_else(|| crate::rotation::Rotation::editable("", layer))
}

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
                .or_else(|| number(PROPERTIES[key], d["value"].as_str()?))
                .filter(|n| n.is_finite() && n.abs() <= 1_000_000.)
                .context("Expected a numeric keyframe")?;
            let curve = handles(a);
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
    pub fn uses_source(&self) -> bool {
        self.0.keys().any(|&(_, key)| key == FONT || key == ROTATE)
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
            if key == ROTATE {
                let authored = source
                    .and_then(|cue| {
                        cue.layers
                            .get(index)
                            .filter(|l| l.item == item)
                            .or_else(|| cue.layers.iter().find(|l| l.item == item))
                    })
                    .unwrap_or(current);
                let Some(base) = rotation(authored) else {
                    continue;
                };
                let angle = base.at(value).visible();
                if angle != current.rotation {
                    if angle.is_some() && !current.text.is_empty() {
                        crate::animation::warm();
                    }
                    Arc::make_mut(&mut Arc::make_mut(slide).layers)[index].rotation = angle;
                    changed = true;
                }
                continue;
            }
            if key == OPACITY {
                let opacity = value.clamp(0., 1.);
                if current.panel.as_ref().map_or(1., |p| p.opacity) != opacity {
                    let layer = &mut Arc::make_mut(&mut Arc::make_mut(slide).layers)[index];
                    let panel = layer.panel.get_or_insert_with(|| {
                        crate::decoration::Panel::read("opacity:1;", layer.bounds)
                            .expect("constant opacity panel")
                    });
                    Arc::make_mut(panel).opacity = opacity;
                    changed = true;
                }
                continue;
            }
            let old = if key == FONT {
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
                if key == FONT {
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

pub(super) fn ease(t: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    if t <= 0. || t >= 1. || (x1 == y1 && x2 == y2) {
        return t.clamp(0., 1.);
    }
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
