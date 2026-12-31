//! Bounded GPUI geometry. Motion uses a single presentation clock, so the
//! preview, mirrored outputs and stage see the same levels and animation phase.
use super::{Display, PALETTES, Visual, rgb};
use gpui::{
    Bounds, Div, PathBuilder, Rgba, canvas, fill, linear_color_stop, linear_gradient, point,
    prelude::*, px,
};
use std::{f32::consts::TAU, time::Duration};

type Pos = (f32, f32);
pub(super) enum Mark {
    Rect(Pos, Pos, Rgba),
    Glow(Pos, f32, Rgba),
    Gradient(Pos, Pos, Rgba, Rgba),
    Path(Vec<Pos>, f32, Rgba),
}
fn alpha(mut c: Rgba, f: f32) -> Rgba {
    c.a *= f.clamp(0., 1.);
    c
}
fn hash(n: usize) -> f32 {
    let s = (n as u32).wrapping_mul(0x9e3779b9);
    (s ^ (s >> 16)).wrapping_mul(0x7feb352d) as f32 / u32::MAX as f32
}
impl Visual {
    pub fn render(self, view: Div) -> Div {
        view.overflow_hidden().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, win, cx| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    if w < 2. || h < 2. || !w.is_finite() || !h.is_finite() {
                        return;
                    }
                    let display = cx.default_global::<Display>();
                    display.observe(win.current_view(), self.ambient());
                    let time = display
                        .last
                        .saturating_duration_since(display.start)
                        .as_secs_f32();
                    let bands = if display.last.elapsed() < Duration::from_millis(250) {
                        &display.bands
                    } else {
                        &[0.; 128]
                    };
                    let pos = |(x, y): Pos| bounds.origin + point(px(x), px(y));
                    self.draw(w, h, time, bands, |mark| match mark {
                        Mark::Rect(a, b, color) => {
                            win.paint_quad(fill(Bounds::from_corners(pos(a), pos(b)), color))
                        }
                        Mark::Glow((x, y), r, color) => {
                            let area =
                                Bounds::from_corners(pos((x - r, y - r)), pos((x + r, y + r)));
                            win.paint_quad(fill(area, color).corner_radii(px(r)));
                        }
                        Mark::Gradient(a, b, top, bottom) => {
                            let gradient = linear_gradient(
                                180.,
                                linear_color_stop(top, 0.),
                                linear_color_stop(bottom, 1.),
                            );
                            win.paint_quad(fill(Bounds::from_corners(pos(a), pos(b)), gradient));
                        }
                        Mark::Path(points, stroke, color) => {
                            let mut path = if stroke > 0. {
                                PathBuilder::stroke(px(stroke))
                            } else {
                                PathBuilder::fill()
                            };
                            for (i, p) in points.into_iter().enumerate() {
                                if i == 0 {
                                    path.move_to(pos(p));
                                } else {
                                    path.line_to(pos(p));
                                }
                            }
                            if stroke == 0. {
                                path.close();
                            }
                            if let Ok(path) = path.build() {
                                win.paint_path(path, color);
                            }
                        }
                    });
                },
            )
            .absolute()
            .size_full(),
        )
    }
    pub(super) fn draw(
        self,
        w: f32,
        h: f32,
        time: f32,
        b: &[f32; 128],
        mut emit: impl FnMut(Mark),
    ) {
        let max = b.iter().copied().fold(0f32, f32::max);
        if max <= 0. && !self.ambient() {
            return;
        }
        let [dark, base, ink, one, two, three] = PALETTES[self.palette].1.map(rgb);
        let accent = self.ink.unwrap_or(ink);
        let side = w.min(h);
        let stroke = (side * 0.002).max(0.6);
        let gap = self.padding * (w / 1920.);
        let count = (w / 2.).clamp(12., 128.) as usize;
        let average = |slice: &[f32]| slice.iter().sum::<f32>() / slice.len() as f32;
        let bass = average(&b[..23]);
        let mids = average(&b[23..79]);
        let high = average(&b[79..]);
        if self.ambient() {
            emit(Mark::Gradient((0., 0.), (w, h), dark, base));
            // Low contrast light pools leave lyrics readable.
            for (x, y, c, phase) in [(0.24, 0.44, one, 0.), (0.75, 0.61, three, 2.2)] {
                let center = (
                    w * (x + 0.07 * (time * 0.18 + phase).sin()),
                    h * (y + 0.08 * (time * 0.13 + phase).cos()),
                );
                for i in 1..=9 {
                    emit(Mark::Glow(
                        center,
                        w * (0.4 + bass * 0.11) * i as f32 / 9.,
                        alpha(c, 0.012),
                    ));
                }
            }
        }
        match self.kind {
            0 => {
                let step = w / count as f32;
                for i in 0..count {
                    let sample = &b[i * 128 / count..(i + 1) * 128 / count];
                    let level = sample.iter().copied().fold(0f32, f32::max);
                    if level == 0. {
                        continue;
                    }
                    let x = step * i as f32;
                    let color = self
                        .ink
                        .unwrap_or_else(|| rgb(((255. * level) as u32) << 16 | 0x0596));
                    emit(Mark::Rect(
                        (x, h * (1. - level)),
                        (x + step - gap.min(step * 0.95), h),
                        color,
                    ));
                }
            }
            1 => {
                for (i, &level) in b.iter().enumerate() {
                    if level < 0.025 {
                        continue;
                    }
                    let age = (time * (0.22 + hash(i + 31) * 0.4) + hash(i + 1)).fract();
                    let x =
                        (i as f32 + 0.5) / 128. + (age * 6. + hash(i) * TAU).sin() * age * 0.038;
                    let center = (w * x, h * (1. - age * (0.4 + level * 0.6)));
                    let radius =
                        (side * (0.002 + level * 0.01) * (1. + self.padding.min(12.) * 0.24))
                            .max(0.6);
                    let c = self
                        .ink
                        .unwrap_or([rgb(0x6ee7ff), rgb(0xbd8cff), rgb(0xff559a)][i % 3]);
                    emit(Mark::Glow(center, radius * 2., alpha(c, 0.12 * (1. - age))));
                    emit(Mark::Glow(center, radius, alpha(c, level * (1. - age))));
                }
            }
            2 => {
                let radius = side * 0.47 * max.max(0.15);
                let polar = |angle: f32, r: f32| {
                    (
                        w * 0.5 + radius * angle.cos() * r,
                        h * 0.5 + radius * angle.sin() * r,
                    )
                };
                let colors = [rgb(0x00f0ff), rgb(0xff0080), rgb(0xff9600)];
                for ring in 1..=8 {
                    let points = (0..=8)
                        .map(|s| {
                            let band = b[ring * 16 - 8 + s % 8];
                            polar(s as f32 * TAU / 8., ring as f32 * 0.096 + band * 0.18)
                        })
                        .collect();
                    let c = self.ink.unwrap_or(colors[(ring - 1) / 3]);
                    emit(Mark::Path(
                        points,
                        (stroke + gap * 0.3).min(12.),
                        alpha(c, 0.24 + max * 0.58),
                    ));
                }
                for s in 0..8 {
                    let angle = s as f32 * TAU / 8.;
                    let c = self.ink.unwrap_or(colors[s % 3]);
                    let points = (0..=16)
                        .map(|i| {
                            let n = if s % 2 == 0 { i } else { 16 - i };
                            polar(angle + i as f32 * TAU / 128., 0.15 + 0.77 * b[n * 7])
                        })
                        .collect();
                    emit(Mark::Path(points, stroke * 1.3, c));
                    emit(Mark::Glow(
                        polar(angle, (time * 0.73 + hash(s + 2)).fract()),
                        stroke * 2.,
                        c,
                    ));
                }
            }
            3 | 4 => {
                let horizon = self.kind == 4;
                let center = if horizon {
                    0.67 - bass * 0.065
                } else {
                    0.50 - bass * 0.07
                };
                if horizon {
                    emit(Mark::Gradient(
                        (0., h * (center - 0.25)),
                        (w, h * center),
                        alpha(one, 0.),
                        alpha(one, 0.24),
                    ));
                    emit(Mark::Gradient(
                        (0., h * center),
                        (w, h),
                        alpha(one, 0.24),
                        alpha(one, 0.),
                    ));
                }
                for (i, tint) in [one, two, three].into_iter().enumerate() {
                    let j = i as f32;
                    let phase = time * (0.18 + j * 0.035) + j * 1.8;
                    let amp = if horizon {
                        0.025 + bass * 0.035 + j * 0.009
                    } else {
                        0.085 + bass * 0.09 + j * 0.018
                    };
                    let line = (0..=count)
                        .map(|x| {
                            let n = x as f32 / count as f32;
                            let wave = (n * TAU * (1.2 + j * 0.15) + phase).sin()
                                + 0.22 * (n * 12. - phase * 0.7).sin();
                            (
                                w * n,
                                h * (center
                                    + j * 0.055
                                    + wave * amp
                                    + mids * (n * 21. + time * 0.4).sin() * 0.035),
                            )
                        })
                        .collect::<Vec<_>>();
                    if !horizon {
                        let mut body = line.clone();
                        body.extend([(w, h), (0., h)]);
                        emit(Mark::Path(body, 0., alpha(tint, 0.16)));
                    }
                    let c = if i == 0 { accent } else { tint };
                    emit(Mark::Path(line.clone(), stroke * 6., alpha(c, 0.055)));
                    emit(Mark::Path(
                        line,
                        stroke,
                        alpha(c, if i == 0 { 0.75 } else { 0.38 }),
                    ));
                }
            }
            5 => {
                let center = (w * 0.5, h * 0.52);
                for i in 1..=10 {
                    emit(Mark::Glow(
                        center,
                        side * 0.028 * i as f32,
                        alpha(two, 0.024 + high * 0.01),
                    ));
                }
                for (i, c) in [two, accent, three].into_iter().enumerate() {
                    let j = i as f32;
                    let r = side * (0.32 * (0.66 + j * 0.17) + bass * (0.025 + j * 0.008));
                    let (s, cosa) = ((time * 0.08 + j).sin() * 0.08).sin_cos();
                    let ring = (0..=count)
                        .map(|i| {
                            let theta = i as f32 / count as f32 * TAU;
                            let x = theta.cos() * r * (1. + j * 0.12);
                            let y = theta.sin() * r * (0.72 + j * 0.1);
                            (center.0 + x * cosa - y * s, center.1 + x * s + y * cosa)
                        })
                        .collect::<Vec<_>>();
                    emit(Mark::Path(ring.clone(), stroke * 5., alpha(c, 0.07)));
                    emit(Mark::Path(
                        ring,
                        stroke,
                        alpha(c, if i == 1 { 0.8 } else { 0.35 }),
                    ));
                }
            }
            _ => {
                let line = (0..=count)
                    .map(|i| {
                        let n = i as f32 / count as f32;
                        let envelope = (n * TAU / 2.).sin().max(0.).powf(0.7);
                        let level = b[(i * 128 / count).min(127)];
                        (
                            n * w,
                            h * (0.89 - envelope * (0.025 + level * 0.18 + bass * 0.05)
                                + (n * 17. - time * 0.35).sin() * 0.006),
                        )
                    })
                    .collect::<Vec<_>>();
                let mut area = line.clone();
                area.extend([(w, h), (0., h)]);
                emit(Mark::Path(area, 0., alpha(one, 0.16)));
                emit(Mark::Path(line.clone(), stroke * 4., alpha(accent, 0.11)));
                emit(Mark::Path(line, stroke, accent));
            }
        }
    }
}
