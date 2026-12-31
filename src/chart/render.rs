use super::{Chart, Kind, Point};
use crate::show::Layer;
use gpui::{
    Bounds, Div, PathBuilder, Rgba, canvas, div, fill, point, prelude::*, px, rgb, rgba, size,
};
use std::f32::consts::TAU;
type XY = (f32, f32);
enum Mark {
    Rect(XY, XY, Rgba),
    Path(Vec<XY>, f32, Rgba),
}
#[derive(Default)]
struct Scene {
    marks: Vec<Mark>,
    labels: Vec<Div>,
}
impl Scene {
    fn label(&mut self, x: f32, y: f32, w: f32, h: f32, caption: &str, ink: Rgba) {
        let n = caption.chars().take(64).count().max(1) as f32;
        let font = h.min(w / (n * 0.66));
        if font < 2. || caption.is_empty() {
            return;
        }
        self.labels.push(
            div()
                .absolute()
                .left(px(x - w / 2.))
                .top(px(y - font * 0.65))
                .w(px(w))
                .h(px(font * 1.3))
                .whitespace_nowrap()
                .text_center()
                .overflow_hidden()
                .text_color(ink)
                .text_size(px(font))
                .line_height(px(font * 1.25))
                .child(caption.chars().take(64).collect::<String>()),
        );
    }
    fn slice(&mut self, c: XY, r: f32, hole: f32, start: f32, delta: f32, color: Rgba) {
        if delta <= 0. || hole >= 1. {
            return;
        }
        let steps = (delta * 24.).ceil().max(3.) as usize;
        let arc = |i: usize, r: f32| {
            let (s, cos) = (start + delta * i as f32 / steps as f32).sin_cos();
            (c.0 + r * s, c.1 - r * cos)
        };
        let mut path: Vec<_> = (0..=steps).map(|i| arc(i, r)).collect();
        if hole > 0. {
            path.extend((0..=steps).rev().map(|i| arc(i, r * hole)));
        } else if delta < TAU {
            path.push(c)
        }
        self.marks.push(Mark::Path(path, 0., color))
    }
    fn pie(&mut self, chart: &Chart, w: f32, h: f32, ink: Rgba) {
        let data = &chart.points;
        let total = data.iter().map(|p| p.value.max(0.)).sum::<f32>();
        let cols = data.len().min(4);
        let rows = data.len().div_ceil(cols);
        let gap = (h * 0.07).min(h * 0.33 / rows as f32);
        let usable = h - gap * rows as f32;
        let c = (w * 0.5, usable * 0.5);
        let r = (w * 0.4).min(usable * 0.45);
        let mut start = 0.;
        for (i, p) in data.iter().enumerate() {
            let part = if total == 0. {
                1. / data.len() as f32
            } else {
                p.value.max(0.) / total
            };
            let delta = TAU * part;
            self.slice(c, r, chart.hole, start, delta, p.ink);
            let mid = start + delta * 0.5;
            let distance = if part >= 0.9999 && chart.hole == 0. {
                0.
            } else {
                r * (0.6 + 0.4 * chart.hole)
            };
            let x = c.0 + distance * mid.sin();
            let y = c.1 - distance * mid.cos();
            let pct = if total == 0. {
                0.
            } else {
                (part * 1000.).round() / 10.
            };
            if part >= 25. / 360. && chart.hole < 0.84 {
                let space = (delta * 0.44).min(0.9) * r;
                let font = (r * 0.13).min((1. - chart.hole) * r * 0.65);
                let both = chart.hole == 0. && !p.name.is_empty();
                if both {
                    self.label(
                        x,
                        y - font * 0.6,
                        space,
                        font * 0.85,
                        &p.name,
                        rgb(0xffffff),
                    );
                }
                self.label(
                    x,
                    y + if both { font * 0.58 } else { 0. },
                    space,
                    font,
                    &format!("{pct}%"),
                    rgb(0xffffff),
                );
            }
            let cell = w / cols as f32;
            let left = cell * (i % cols) as f32;
            let top = usable + gap * (i / cols) as f32;
            let square = (gap * 0.5).min(cell * 0.09);
            self.marks.push(Mark::Rect(
                (left + cell * 0.04, top + gap * 0.5 - square * 0.5),
                (square, square),
                p.ink,
            ));
            self.label(
                left + cell * 0.55,
                top + gap * 0.5,
                cell * 0.80,
                gap * 0.59,
                &format!("{}  {pct}%", p.name),
                ink,
            );
            start += delta;
        }
    }
    fn plot(&mut self, chart: &Chart, w: f32, h: f32, ink: Rgba) {
        let pts = &chart.points;
        let (min, max) = pts
            .iter()
            .fold((0f32, 1f32), |(a, b), p| (a.min(p.value), b.max(p.value)));
        let gap = w * 0.92 / (pts.len() + 1) as f32;
        let bar = (gap * 0.6).min(w * 0.15);
        let axis = |v: f32| h * (0.85 - (v - min) / (max - min) * 0.74);
        let zero = axis(0.);
        let stroke = (h * 0.002).max(0.5);
        let mut line = vec![];
        for i in 0..=4 {
            let y = axis(min + (max - min) * (i as f32 / 4.));
            for j in 0..56 {
                let x = 0.04 * w + (j as f32) * 0.92 * w / 56.;
                self.marks
                    .push(Mark::Rect((x, y), (w * 0.008, stroke), rgb(0x334155)));
            }
        }
        self.marks.push(Mark::Rect(
            (w * 0.04, zero),
            (w * 0.92, stroke * 2.),
            rgb(0x475569),
        ));
        let position = |i: usize, p: &Point| (w * 0.04 + gap * (i + 1) as f32, axis(p.value));
        if chart.kind == Kind::Line && pts.len() >= 2 {
            line.extend(pts.iter().enumerate().map(|(i, p)| position(i, p)));
            let mut area = line.clone();
            area.extend([(line.last().unwrap().0, zero), (line[0].0, zero)]);
            self.marks.push(Mark::Path(area, 0., rgba(0x3b82f638)));
            self.marks
                .push(Mark::Path(line, stroke * 3., rgb(0x3b82f6)));
        }
        for (i, p) in pts.iter().enumerate() {
            let (x, y) = position(i, p);
            if chart.kind == Kind::Line {
                self.slice((x, y), (h * 0.016).min(gap * 0.25), 0., 0., TAU, p.ink);
            } else if p.value != 0. {
                self.marks.push(Mark::Rect(
                    (x - bar / 2., y.min(zero)),
                    (bar, (zero - y).abs()),
                    p.ink,
                ));
            }
            self.label(
                x,
                y - h * 0.05,
                gap * 0.92,
                h * 0.048,
                &format!("{}%", p.value),
                ink,
            );
            self.label(x, h * 0.925, gap * 0.98, h * 0.048, &p.name, ink);
        }
    }
}
impl Chart {
    pub(crate) fn render(&self, layer: &Layer, view: Div, width: f32) -> Div {
        let w = layer.bounds[2] * width / 1920.;
        let h = layer.bounds[3] * width / 1920.;
        if w < 1. || h < 1. {
            return view;
        }
        let mut scene = Scene::default();
        if self.kind == Kind::Pie {
            scene.pie(self, w, h, rgb(layer.fg))
        } else {
            scene.plot(self, w, h, rgb(layer.fg))
        }
        view.child(
            canvas(
                |_, _, _| (),
                move |b, _, win, _| {
                    let pos = |(x, y): XY| b.origin + point(px(x), px(y));
                    for m in scene.marks {
                        match m {
                            Mark::Rect(xy, (w, h), color) => win
                                .paint_quad(fill(Bounds::new(pos(xy), size(px(w), px(h))), color)),
                            Mark::Path(points, stroke, color) => {
                                let mut path = if stroke > 0. {
                                    PathBuilder::stroke(px(stroke))
                                } else {
                                    PathBuilder::fill()
                                };
                                path.move_to(pos(points[0]));
                                for xy in points.into_iter().skip(1) {
                                    path.line_to(pos(xy));
                                }
                                if stroke == 0. {
                                    path.close();
                                }
                                if let Ok(path) = path.build() {
                                    win.paint_path(path, color);
                                }
                            }
                        }
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .children(scene.labels)
    }
}
