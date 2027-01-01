//! Vector decoration shared by slides, text boxes, overlays and templates.
//! Numeric coordinates only. No URLs, SVG, DOM or external resource loading.
mod editor;
mod gradient;
#[cfg(test)]
mod tests;
use crate::{rotation::Turn, show::css};
pub(crate) use editor::{Action, append, box_name, order, powerpoint};
use gpui::{Background, Div, PathBuilder, Rgba, Window, canvas, point, prelude::*, px};
use gradient::Gradient;
use std::{
    f32::consts::{FRAC_PI_2, PI, TAU},
    sync::Arc,
};
type P = [f32; 2];
#[derive(Clone, Debug)]
enum Shape {
    Rect([f32; 4]),
    Ellipse([f32; 4]),
    Polygon(Vec<P>),
}
fn relative(value: &str, axis: f32) -> Option<f32> {
    let v = if let Some(s) = value.strip_suffix('%') {
        s.parse::<f32>().ok()? / 100.
    } else {
        value.trim_end_matches("px").parse::<f32>().ok()? / axis
    };
    v.is_finite().then_some(v.clamp(0., 1.))
}
fn pair(text: &str, w: f32, h: f32) -> Option<P> {
    let mut words = text.split_ascii_whitespace();
    let p = [relative(words.next()?, w)?, relative(words.next()?, h)?];
    words.next().is_none().then_some(p)
}
impl Shape {
    fn read(raw: &str, w: f32, h: f32) -> Option<Self> {
        if raw.len() > 4096 || !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
            return None;
        }
        let (kind, params) = raw.strip_suffix(')')?.split_once('(')?;
        match kind {
            "polygon" => {
                let mut points = vec![];
                for entry in params.split(',') {
                    if points.len() == 64 {
                        return None;
                    }
                    let p = pair(entry, w, h)?;
                    if points.last() != Some(&p) {
                        points.push(p);
                    }
                }
                if points.first() == points.last() {
                    points.pop();
                }
                (points.len() >= 3).then_some(Self::Polygon(points))
            }
            "ellipse" | "circle" => {
                let (radius, center) = params.split_once(" at ").unwrap_or((params, "50% 50%"));
                let [cx, cy] = pair(center, w, h)?;
                let [x, y] = if kind == "circle" {
                    let axis = w.hypot(h) / 2f32.sqrt();
                    let r = if radius.is_empty() {
                        w.min(h) * 0.5
                    } else {
                        relative(radius, axis)? * axis
                    };
                    [r / w, r / h]
                } else if radius.is_empty() {
                    [0.5, 0.5]
                } else {
                    pair(radius, w, h)?
                };
                (x > 0. && y > 0.).then_some(Self::Ellipse([cx, cy, x, y]))
            }
            _ => None,
        }
    }
    fn points(&self, [w, h]: P, scale: f32, inset: f32) -> Vec<P> {
        let width = w - 2. * inset;
        let height = h - 2. * inset;
        if width <= 0. || height <= 0. {
            return vec![];
        }
        match self {
            Self::Rect(corners) => {
                let mut out = vec![];
                let steps = (width.min(height) / 15.).ceil().clamp(4., 20.) as usize;
                for (i, r) in corners.iter().enumerate() {
                    let r = (r * scale - inset).clamp(0., width.min(height) * 0.5);
                    let x = inset + if i == 0 || i == 3 { r } else { width - r };
                    let y = inset + if i < 2 { r } else { height - r };
                    if r < 0.01 {
                        out.push([x, y]);
                        continue;
                    }
                    for j in 0..=steps {
                        let a = PI + (i as f32 + j as f32 / steps as f32) * FRAC_PI_2;
                        out.push([x + r * a.cos(), y + r * a.sin()]);
                    }
                }
                out
            }
            Self::Ellipse([cx, cy, x, y]) => {
                let steps = ((w + h) * 0.20).ceil().clamp(32., 160.) as usize;
                (0..steps)
                    .map(|i| {
                        let a = TAU * i as f32 / steps as f32;
                        [
                            inset + width * (cx + x * a.cos()),
                            inset + height * (cy + y * a.sin()),
                        ]
                    })
                    .collect()
            }
            Self::Polygon(pts) => pts
                .iter()
                .map(|[x, y]| [inset + x * width, inset + y * height])
                .collect(),
        }
    }
}
fn add(path: &mut PathBuilder, poly: &[P], origin: P, reverse: bool) {
    for i in 0..poly.len() {
        let [x, y] = poly[if reverse { poly.len() - i - 1 } else { i }];
        let p = point(px(origin[0] + x), px(origin[1] + y));
        if i == 0 {
            path.move_to(p)
        } else {
            path.line_to(p)
        }
    }
    path.close();
}
fn polygon(win: &mut Window, outer: &[P], inner: &[P], origin: P, fill: Background) {
    if outer.len() < 3 {
        return;
    }
    let mut path = PathBuilder::fill();
    add(&mut path, outer, origin, false);
    if inner.len() >= 3 {
        add(&mut path, inner, origin, true);
    }
    if let Ok(path) = path.build() {
        win.paint_path(path, fill);
    }
}

#[derive(Clone, Debug, Copy, PartialEq)]
enum Border {
    Solid,
    Dashed,
    Dotted,
    Double,
    Inset,
    Outset,
    Groove,
    Ridge,
}
impl Border {
    fn read(s: &str) -> Self {
        match s {
            "dotted" => Self::Dotted,
            "dashed" => Self::Dashed,
            "double" => Self::Double,
            "inset" => Self::Inset,
            "outset" => Self::Outset,
            "groove" => Self::Groove,
            "ridge" => Self::Ridge,
            _ => Self::Solid,
        }
    }
}
fn relief(c: Rgba, reverse: bool) -> Background {
    let shade = |v: f32, k: f32| v * (1. - k.abs()) + k.max(0.);
    let tint = |k| Rgba {
        r: shade(c.r, k),
        g: shade(c.g, k),
        b: shade(c.b, k),
        a: c.a,
    };
    gpui::linear_gradient(
        if reverse { 315. } else { 135. },
        gpui::linear_color_stop(tint(-0.53), 0.35),
        gpui::linear_color_stop(tint(0.5), 0.65),
    )
}

#[derive(Clone, Debug)]
pub(crate) struct Art {
    shape: Shape,
    border: Border,
    fill: Option<Rgba>,
    gradient: Option<Gradient>,
    stroke: Option<(f32, Rgba)>,
}
impl Art {
    pub(crate) fn read(
        style: &str,
        bounds: [f32; 4],
        corners: [f32; 4],
        fill: Option<Rgba>,
        stroke: Option<(f32, Rgba)>,
    ) -> Option<Arc<Self>> {
        let [_, _, w, h] = bounds;
        let clip = css(style, "clip-path").and_then(|v| Shape::read(v, w, h));
        let ellipse = css(style, "border-radius").is_some_and(|v| v == "50%" || v == "100%")
            && corners.iter().all(|r| *r == w.min(h) * 0.5);
        let border = css(style, "border-style")
            .map(Border::read)
            .unwrap_or_else(|| {
                css(style, "border")
                    .into_iter()
                    .flat_map(str::split_whitespace)
                    .map(Border::read)
                    .find(|b| *b != Border::Solid)
                    .unwrap_or(Border::Solid)
            });
        let gradient = ["background-image", "background", "background-color"]
            .iter()
            .filter_map(|k| css(style, k))
            .find_map(Gradient::read);
        if !ellipse
            && clip.is_none()
            && gradient.is_none()
            && (border == Border::Solid || stroke.is_none())
        {
            return None;
        }
        let shape = clip.unwrap_or(if ellipse {
            Shape::Ellipse([0.5; 4])
        } else {
            Shape::Rect(corners)
        });
        Some(Arc::new(Self {
            shape,
            border,
            fill,
            gradient,
            stroke,
        }))
    }
    pub(crate) fn rounded_path(size: [f32; 2], radii: [f32; 4]) -> Vec<[f32; 2]> {
        Shape::Rect(radii).points(size, 1., 0.)
    }
    pub(crate) fn print_path(&self, size: [f32; 2]) -> Vec<[f32; 2]> {
        self.shape.points(size, 1., 0.)
    }
    pub(crate) fn print_fill(
        &self,
        size: [f32; 2],
        opacity: f32,
    ) -> Option<tiny_skia::Shader<'static>> {
        self.gradient.as_ref()?.print_fill(size, opacity)
    }
    pub(crate) fn shaped(&self) -> bool {
        !matches!(self.shape, Shape::Rect(_))
    }
    fn paint(&self, win: &mut Window, origin: P, size: P, scale: f32, turn: Option<Turn>) {
        if size[0] < 0.1 || size[1] < 0.1 || !size.iter().all(|n| n.is_finite() && *n <= 100000.) {
            return;
        }
        let mut points = self.shape.points(size, scale, 0.);
        if let Some(turn) = turn {
            turn.points(&mut points, size);
        }
        if let Some(g) = &self.gradient {
            g.draw(win, &points, origin, size, turn)
        } else if let Some(c) = self.fill
            && c.a > 0.
        {
            polygon(win, &points, &[], origin, c.into());
        }
        let Some((width, ink)) = self.stroke else {
            return;
        };
        let width = (width * scale).min(size[0].min(size[1]) * 0.48);
        if width <= 0.01 || ink.a <= 0. {
            return;
        }
        let mut line = |inset: f32, width: f32, shade: Background| {
            let mut pts = self.shape.points(size, scale, inset);
            if let Some(turn) = turn {
                turn.points(&mut pts, size);
            }
            if pts.len() < 3 {
                return;
            }
            let mut path = PathBuilder::stroke(px(width));
            if matches!(self.border, Border::Dashed | Border::Dotted) {
                let perimeter = pts
                    .iter()
                    .zip(pts.iter().cycle().skip(1))
                    .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
                    .sum::<f32>();
                let unit = width.max(0.65).max(perimeter / 1200.);
                let dash = if self.border == Border::Dashed {
                    [3. * unit, 2. * unit]
                } else {
                    [unit, unit]
                };
                path = path.dash_array(&dash.map(px));
            }
            add(&mut path, &pts, origin, false);
            if let Ok(path) = path.build() {
                win.paint_path(path, shade);
            }
        };
        match self.border {
            Border::Double if width >= 2. => {
                line(width / 6., width / 3., ink.into());
                line(width * 5. / 6., width / 3., ink.into());
            }
            Border::Inset | Border::Outset => line(
                width * 0.5,
                width,
                relief(ink, self.border == Border::Outset),
            ),
            Border::Ridge | Border::Groove => {
                line(
                    width * 0.25,
                    width * 0.5,
                    relief(ink, self.border == Border::Ridge),
                );
                line(
                    width * 0.75,
                    width * 0.5,
                    relief(ink, self.border == Border::Groove),
                );
            }
            _ => line(width * 0.5, width, ink.into()),
        }
    }
    pub(crate) fn draw(self: &Arc<Self>, d: Div, scale: f32) -> Div {
        let art = self.clone();
        d.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, win, _| {
                    let origin = [bounds.origin.x.into(), bounds.origin.y.into()];
                    let size = [bounds.size.width.into(), bounds.size.height.into()];
                    art.paint(win, origin, size, scale, None);
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }
    pub(crate) fn shadow(
        self: &Arc<Self>,
        outer: Div,
        [x, y, w, h]: [f32; 4],
        scale: f32,
        ([dx, dy, blur, spread], color): ([f32; 4], Rgba),
        opacity: f32,
    ) -> Div {
        let art = self.clone();
        outer.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, win, _| {
                    let origin = [
                        f32::from(bounds.origin.x) + dx * scale,
                        f32::from(bounds.origin.y) + dy * scale,
                    ];
                    let n = (blur * scale * 0.5).ceil().clamp(1., 10.) as usize;
                    let alpha = 1. - (1. - color.a * opacity).clamp(0., 1.).powf(1. / n as f32);
                    for i in 0..n {
                        let delta = spread + blur * ((i as f32 + 0.5) / n as f32 - 0.5);
                        let pts = art.shape.points([w, h], scale, -delta * scale);
                        polygon(win, &pts, &[], origin, Rgba { a: alpha, ..color }.into());
                    }
                },
            )
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h)),
        )
    }
}

pub(crate) fn inset(
    d: Div,
    scale: f32,
    corners: [f32; 4],
    ([dx, dy, blur, spread], color): ([f32; 4], Rgba),
    art: Option<Arc<Art>>,
) -> Div {
    d.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, win, _| {
                let origin = [bounds.origin.x.into(), bounds.origin.y.into()];
                let size = [bounds.size.width.into(), bounds.size.height.into()];
                let rect = Shape::Rect(corners);
                let shape = art.as_ref().map_or(&rect, |a| &a.shape);
                let n = (blur * scale * 0.5).ceil().clamp(1., 10.) as usize;
                let alpha = 1. - (1. - color.a).clamp(0., 1.).powf(1. / n as f32);
                let pts = shape.points(size, scale, 0.);
                for i in 0..n {
                    let p = ((i as f32 + 0.5) / n as f32 - 0.5) * blur;
                    let width = (spread + p) * scale;
                    let limits = [
                        (width + dx * scale).max(0.),
                        (width + dy * scale).max(0.),
                        (width - dx * scale).max(0.),
                        (width - dy * scale).max(0.),
                    ];
                    let [l, t, r, b] = limits;
                    let mut inner = shape.points([size[0] - l - r, size[1] - t - b], scale, 0.);
                    for v in &mut inner {
                        v[0] += l;
                        v[1] += t;
                    }
                    polygon(win, &pts, &inner, origin, Rgba { a: alpha, ..color }.into());
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}

// Use the same shape, dash, gradient and border code as ordinary panels.
// The child canvas covers the rotated extents, while its points keep the
// original aspect ratio and are rotated around the center in device pixels.
pub(crate) fn rotated(
    panel: Div,
    style: &Arc<crate::decoration::Panel>,
    size: P,
    scale: f32,
    turn: Turn,
) -> Div {
    let style = style.clone();
    panel.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, win, _| {
                let origin = [
                    f32::from(bounds.origin.x) + (f32::from(bounds.size.width) - size[0]) * 0.5,
                    f32::from(bounds.origin.y) + (f32::from(bounds.size.height) - size[1]) * 0.5,
                ];
                let rectangle = Art {
                    shape: Shape::Rect(style.corners),
                    border: Border::Solid,
                    fill: style.fill,
                    gradient: None,
                    stroke: style.stroke,
                };
                let art = style.art.as_deref().unwrap_or(&rectangle);
                if !style.inset
                    && let Some(([dx, dy, blur, spread], color)) = style.shadow
                {
                    let [dx, dy] = turn.vector([dx * scale, dy * scale]);
                    let shadow = [origin[0] + dx, origin[1] + dy];
                    let n = (blur * scale * 0.5).ceil().clamp(1., 10.) as usize;
                    let a = 1. - (1. - color.a).clamp(0., 1.).powf(1. / n as f32);
                    for i in 0..n {
                        let delta = spread + blur * ((i as f32 + 0.5) / n as f32 - 0.5);
                        let mut points = art.shape.points(size, scale, -delta * scale);
                        turn.points(&mut points, size);
                        polygon(win, &points, &[], shadow, Rgba { a, ..color }.into());
                    }
                }
                art.paint(win, origin, size, scale, Some(turn));
            },
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}
