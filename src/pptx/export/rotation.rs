//! PowerPoint turns a shape about its center. Move that center to the
//! point the CSS source pivot would rotate it to, leaving extents intact.
use super::super::placement::UNITS;
use super::{Layer, Work, css, xfrm};
use crate::rotation::Rotation;

#[derive(Clone, Copy)]
pub(super) struct Orientation {
    pivot: [f64; 2],
    units: i32,
}
impl Orientation {
    pub fn read(layer: &Layer, style: &str, work: &mut Work) -> Option<Self> {
        if !style.contains("rotat") && !style.contains("transform") {
            return None;
        }
        let transform = css(style, "transform").filter(|s| *s != "none");
        let rotate = css(style, "rotate").filter(|s| !matches!(*s, "none" | "0"));
        if transform.is_none() && rotate.is_none() {
            return None;
        }
        let Some(turn) = layer.rotation.or_else(|| Rotation::editable(style, layer)) else {
            work.warn("unsupported transforms omitted");
            return None;
        };
        // The renderer validates supported transforms and CSS units. Keep
        // an imported rotation's original 1/60000 degree precision, even
        // when f32 normalization would round it across a full turn.
        let precise = match (transform, rotate) {
            (Some(t), None) => t.strip_prefix("rotate(").and_then(|s| s.strip_suffix(')')),
            (None, Some(r)) => Some(r),
            _ => None,
        }
        .and_then(|s| s.trim().strip_suffix("deg"))
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite() && v.abs() <= 360000.);
        let angle = precise
            .unwrap_or_else(|| f64::from(turn.degrees()))
            .rem_euclid(360.);
        let units = (angle * UNITS).round() as i32 % 21_600_000;
        if units == 0 {
            return None;
        }
        let [x, y, w, h] = layer.bounds;
        let [ox, oy] = turn.origin(w, h);
        Some(Self {
            pivot: [f64::from(x) + f64::from(ox), f64::from(y) + f64::from(oy)],
            units,
        })
    }
}

pub(super) fn drawing(bounds: [f32; 4], turn: Option<Orientation>) -> String {
    let Some(Orientation {
        pivot: [px, py],
        units,
    }) = turn
    else {
        return format!("<a:xfrm>{}</a:xfrm>", xfrm(bounds));
    };
    let [x, y, w, h] = bounds.map(f64::from);
    let (s, c) = (f64::from(units) / UNITS).to_radians().sin_cos();
    let (dx, dy) = (x + w * 0.5 - px, y + h * 0.5 - py);
    let x = px + c * dx - s * dy - w * 0.5;
    let y = py + s * dx + c * dy - h * 0.5;
    let values = xfrm([x as f32, y as f32, w as f32, h as f32]);
    format!(r#"<a:xfrm rot="{units}">{values}</a:xfrm>"#)
}
