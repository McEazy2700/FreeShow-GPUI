//! Parse FreeShow's CSS gradient stops once. Segment linear ramps at their
//! stops so native two-stop shaders also work for the multi-stop presets.
use super::{P, Turn, polygon};
use crate::decoration::paint;
use gpui::{Background, Rgba, Window, linear_color_stop, linear_gradient};
use std::f32::consts::FRAC_1_SQRT_2;

#[derive(Debug, Clone)]
pub(super) struct Gradient {
    angle: Option<f32>,
    circle: bool,
    stops: Vec<(f32, Rgba)>,
}
fn number(s: &str) -> Option<f32> {
    s.parse::<f32>().ok().filter(|v| v.is_finite())
}
fn stop(s: &str) -> Option<(Option<f32>, Rgba)> {
    if let Some((color, p)) = s.rsplit_once(char::is_whitespace)
        && let Some(v) = p.strip_suffix('%')
    {
        return Some((
            Some((number(v)? / 100.).clamp(0., 1.)),
            paint(color.trim())?,
        ));
    }
    Some((None, paint(s)?))
}
fn angle(s: &str) -> Option<f32> {
    if let Some(v) = s.strip_suffix("deg") {
        return Some(number(v)?.rem_euclid(360.));
    }
    Some(match s {
        "to top" => 0.,
        "to right" => 90.,
        "to bottom" => 180.,
        "to left" => 270.,
        "to top right" | "to right top" => 45.,
        "to bottom right" | "to right bottom" => 135.,
        "to bottom left" | "to left bottom" => 225.,
        "to top left" | "to left top" => 315.,
        _ => return None,
    })
}
impl Gradient {
    pub(super) fn read(raw: &str) -> Option<Self> {
        if raw.len() > 4096 {
            return None;
        }
        let (kind, raw) = raw.split_once('(')?;
        let raw = raw.strip_suffix(')')?;
        let mut params = vec![];
        let mut depth = 0i32;
        let mut start = 0;
        for (i, c) in raw.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 0 => {
                    params.push(raw[start..i].trim());
                    if params.len() > 16 {
                        return None;
                    }
                    start = i + 1;
                }
                _ => (),
            }
            if !(0..=1).contains(&depth) {
                return None;
            }
        }
        if depth != 0 {
            return None;
        }
        params.push(raw[start..].trim());
        let circle = params[0] == "circle";
        let angle = match kind {
            "linear-gradient" => Some(if let Some(a) = angle(params[0]) {
                params.remove(0);
                a
            } else {
                180.
            }),
            "radial-gradient" => {
                if matches!(params[0], "circle" | "ellipse") {
                    params.remove(0);
                }
                None
            }
            _ => return None,
        };
        if !(2..=16).contains(&params.len()) {
            return None;
        }
        let mut stops = vec![];
        let mut run = 0;
        for (i, value) in params.iter().enumerate() {
            let (at, c) = stop(value)?;
            let at = at.or_else(|| {
                if i == 0 {
                    Some(0.)
                } else if i + 1 == params.len() {
                    Some(1.)
                } else {
                    None
                }
            });
            stops.push((0f32, c));
            if let Some(t) = at {
                let from = stops[run].0;
                let t = t.max(from);
                for k in run + 1..i {
                    stops[k].0 = from + (t - from) * (k - run) as f32 / (i - run) as f32;
                }
                stops[i].0 = t;
                run = i;
            }
        }
        Some(Self {
            angle,
            circle,
            stops,
        })
    }
    fn sample(&self, t: f32) -> Rgba {
        let mut before = self.stops[0];
        for &(end, c) in &self.stops[1..] {
            if t < end {
                let k = ((t - before.0) / (end - before.0).max(1e-6)).clamp(0., 1.);
                let f = |a: f32, b: f32| a + (b - a) * k;
                let p = before.1;
                return Rgba {
                    r: f(p.r, c.r),
                    g: f(p.g, c.g),
                    b: f(p.b, c.b),
                    a: f(p.a, c.a),
                };
            }
            before = (end, c);
        }
        before.1
    }
    pub(super) fn print_fill(&self, [w, h]: P, opacity: f32) -> Option<tiny_skia::Shader<'static>> {
        use tiny_skia::{
            Color, GradientStop, LinearGradient, Point, RadialGradient, SpreadMode, Transform,
        };
        let stops = self
            .stops
            .iter()
            .map(|(pos, c)| {
                GradientStop::new(
                    *pos,
                    Color::from_rgba(c.r, c.g, c.b, c.a * opacity).unwrap_or(Color::TRANSPARENT),
                )
            })
            .collect();
        let center = Point::from_xy(w * 0.5, h * 0.5);
        if let Some(deg) = self.angle {
            let rad = deg.to_radians();
            let [x, y] = [rad.sin(), -rad.cos()];
            let span = (w * x.abs() + h * y.abs()) * 0.5;
            LinearGradient::new(
                Point::from_xy(center.x - span * x, center.y - span * y),
                Point::from_xy(center.x + span * x, center.y + span * y),
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            )
        } else {
            let radius = if self.circle {
                w.hypot(h) * 0.5
            } else {
                w * FRAC_1_SQRT_2
            };
            let ts = if self.circle {
                Transform::identity()
            } else {
                Transform::from_scale(1., h / w).post_translate(0., (h - h * h / w) * 0.5)
            };
            RadialGradient::new(center, center, radius, stops, SpreadMode::Pad, ts)
        }
    }

    pub(super) fn draw(
        &self,
        win: &mut Window,
        vertices: &[P],
        origin: P,
        size: P,
        turn: Option<Turn>,
    ) {
        let [w, h] = size;
        let Some(deg) = self.angle else {
            self.radial(win, vertices, origin, size, turn);
            return;
        };
        let rad = deg.to_radians();
        let axis = [rad.sin(), -rad.cos()];
        let span = w * axis[0].abs() + h * axis[1].abs();
        let axis = turn.map_or(axis, |turn| turn.vector(axis));
        let center = [w * 0.5, h * 0.5];
        let threshold = |t: f32| (t - 0.5) * span + dot(axis, center);
        for (index, pair) in self.stops.windows(2).enumerate() {
            let [(t0, first), (t1, last)] = [pair[0], pair[1]];
            let mut region = vertices.to_owned();
            if index > 0 {
                region = clip(&region, [-axis[0], -axis[1]], -threshold(t0));
            }
            if index + 2 < self.stops.len() {
                region = clip(&region, axis, threshold(t1));
            }
            if region.len() < 3 {
                continue;
            }
            let fill = if t1 > t0 {
                shader(
                    &region,
                    axis,
                    [(threshold(t0), first), (threshold(t1), last)],
                )
            } else {
                first.into()
            };
            polygon(win, &region, &[], origin, fill);
        }
    }
    fn radial(&self, win: &mut Window, vertices: &[P], origin: P, [w, h]: P, turn: Option<Turn>) {
        // Separate paths antialias the two edges of a ring independently.
        // On an opaque ramp the seam must blend with the gradient, never the
        // slide behind it. A single underpaint avoids filling every disc.
        if self.stops.iter().all(|(_, c)| c.a == 1.) {
            polygon(win, vertices, &[], origin, self.sample(0.4).into());
        }
        // Nested, disjoint rings keep transparent stops translucent. Both
        // line count and polygon complexity are bounded independently of zoom.
        let [rx, ry] = if self.circle {
            [0.5 * w.hypot(h); 2]
        } else {
            [w * FRAC_1_SQRT_2, h * FRAC_1_SQRT_2]
        };
        let rings = ((w.max(h) / 5.) as usize).clamp(12, 72);
        let mut outer = vertices.to_vec();
        let axes = (0..32)
            .map(|i| {
                let a = i as f32 * std::f32::consts::TAU / 32.;
                let axis = [a.cos() / rx, a.sin() / ry];
                turn.map_or(axis, |turn| turn.vector(axis))
            })
            .collect::<Vec<_>>();
        // Reuse the clipping buffers instead of allocating up to 2304
        // temporary polygons per item, frame and output.
        let mut scratch = Vec::with_capacity(vertices.len() + 32);
        let mut inner = Vec::with_capacity(vertices.len() + 32);
        for n in (0..rings).rev() {
            let r = n as f32 / rings as f32;
            inner.clear();
            if n != 0 {
                inner.extend_from_slice(vertices);
                for axis in &axes {
                    clip_into(
                        &inner,
                        *axis,
                        dot(*axis, [w * 0.5, h * 0.5]) + r,
                        &mut scratch,
                    );
                    std::mem::swap(&mut scratch, &mut inner);
                    if inner.len() > 256 {
                        return;
                    }
                    if inner.len() < 3 {
                        break;
                    }
                }
            }
            let ink = self.sample((n as f32 + 0.5) / rings as f32);
            if ink.a > 0. && inner != outer {
                polygon(win, &outer, &inner, origin, ink.into());
            }
            std::mem::swap(&mut outer, &mut inner);
            if outer.len() < 3 {
                break;
            }
        }
    }
}
fn dot(a: P, b: P) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn clip(pts: &[P], axis: P, limit: f32) -> Vec<P> {
    let mut out = Vec::with_capacity(pts.len() + 2);
    clip_into(pts, axis, limit, &mut out);
    out
}
fn clip_into(pts: &[P], axis: P, limit: f32, out: &mut Vec<P>) {
    out.clear();
    let Some(mut prev) = pts.last().copied() else {
        return;
    };
    let mut a = dot(axis, prev) - limit;
    for &p in pts {
        let b = dot(axis, p) - limit;
        if (a > 0.) != (b > 0.) {
            let u = a / (a - b);
            out.push([
                prev[0] + u * (p[0] - prev[0]),
                prev[1] + u * (p[1] - prev[1]),
            ]);
        }
        if b <= 0. {
            out.push(p);
        }
        prev = p;
        a = b;
    }
}
// GPUI compensates gradient direction for the local path's aspect ratio.
// Invert that transform and project global stop positions into its bounds.
fn shader(poly: &[P], axis: P, stops: [(f32, Rgba); 2]) -> Background {
    let mut lo = poly[0];
    let mut hi = lo;
    for p in poly {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let [w, h] = [(hi[0] - lo[0]).max(0.01), (hi[1] - lo[1]).max(0.01)];
    let d = (axis[0] / w)
        .atan2(-axis[1] / h)
        .to_degrees()
        .rem_euclid(360.);
    let extent = if axis[0].abs() > axis[1].abs() { w } else { h };
    let mid = dot(axis, [(hi[0] + lo[0]) * 0.5, (hi[1] + lo[1]) * 0.5]);
    let [a, b] = stops.map(|(at, c)| linear_color_stop(c, 0.5 + (at - mid) / extent));
    linear_gradient(d, a, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_upstream_stops_without_splitting_rgba_arguments() {
        let ramp=Gradient::read("linear-gradient(120deg,rgba(255,128,212, 1) 0%,rgba(193,47,106, 1) 62%,rgba(167,19,45, 1) 100%)").unwrap();
        assert_eq!(ramp.stops.len(), 3);
        assert_eq!(ramp.sample(0.62), paint("#c12f6a").unwrap());
        assert_eq!(ramp.angle, Some(120.));
        let radial = Gradient::read("radial-gradient(circle,#fff,#000,#fff)").unwrap();
        assert_eq!(radial.stops[1].0, 0.5);
        assert_eq!(radial.sample(0.5), paint("#000").unwrap());
        assert!(Gradient::read("linear-gradient(NaNdeg, #fff, #fff)").is_none());
        assert!(Gradient::read("linear-gradient(url(file), #fff)").is_none());
    }
    #[test]
    fn clipping_a_ramp_preserves_the_common_boundary() {
        let rect = [[0., 0.], [20., 0.], [20., 10.], [0., 10.]];
        let left = clip(&rect, [1., 0.], 7.);
        let right = clip(&rect, [-1., 0.], -7.);
        assert_eq!(left.len(), 4);
        assert_eq!(right.len(), 4);
        assert!((left[1][0] - right[0][0]).abs() < 1e-5);
    }
}
