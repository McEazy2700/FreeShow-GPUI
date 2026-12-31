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
pub struct Styles(BTreeMap<(usize, usize), Vec<Frame>>);
impl Styles {
    pub fn build(raw: &[V]) -> Result<Self> {
        let mut style = Self::default();
        let mut count = 0;
        for a in raw {
            let d = &a["data"];
            ensure!(a["type"] == "style" && at(a) <= MAX, "Invalid keyframe");
            let key = PROPERTIES
                .iter()
                .position(|&p| p == string(&d["key"]))
                .context("Unsupported keyframe property")?;
            let value = d["value"].as_f64().context("Expected a numeric keyframe")?;
            let e = &a["easing"];
            let get = |name: &str, default: f64| e[name].as_f64().unwrap_or(default).clamp(0., 1.);
            let curve = [
                get("x1", 0.58),
                get("y1", 1.),
                get("x2", 0.42),
                get("y2", 0.),
            ];
            for item in d["indexes"].as_array().context("Keyframe has no target")? {
                count += 1;
                ensure!(
                    count <= 10000 && style.0.len() <= 256,
                    "Too many animation tracks"
                );
                style
                    .0
                    .entry((item.as_u64().context("Invalid item index")? as usize, key))
                    .or_default()
                    .push(Frame {
                        time: at(a),
                        value,
                        curve,
                    });
            }
        }
        for frames in style.0.values_mut() {
            frames.sort_by_key(|f| f.time);
        }
        ensure!(!style.0.is_empty(), "Add keyframes before playing");
        Ok(style)
    }
    pub fn end(&self) -> u64 {
        self.0
            .values()
            .filter_map(|v| v.last().map(|f| f.time))
            .max()
            .unwrap_or(0)
    }
    pub fn apply(&self, slide: &mut Arc<Cue>, time: u64) {
        if self.0.is_empty() {
            return;
        }
        let layers = Arc::make_mut(&mut Arc::make_mut(slide).layers);
        for (&(item, key), frames) in &self.0 {
            let Some(layer) = layers.iter_mut().find(|l| l.item == item) else {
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
            let dest = if key == 4 {
                &mut layer.size
            } else {
                &mut layer.bounds[key]
            };
            let new = match key {
                0 | 1 => value.clamp(-4000., 4000.),
                2 | 3 => value.clamp(1., 4000.),
                _ => value.clamp(1., 400.),
            };
            if *dest != new {
                *dest = new;
                if key >= 2 {
                    layer.rich = layer.rich.prefix(layer.text.len());
                }
            }
        }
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
