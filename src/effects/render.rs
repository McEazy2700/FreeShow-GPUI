//! GPUI canvas primitives. Motion is a function of a shared instant rather
//! than the number of frames painted by each output.
use super::*;
mod primitives;
use std::f32::consts::TAU;

fn rand(mut s: u32) -> f32 {
    s = (s ^ (s >> 16)).wrapping_mul(0x7feb352d);
    s = (s ^ (s >> 15)).wrapping_mul(0x846ca68b);
    (s ^ (s >> 16)) as f32 / u32::MAX as f32
}
fn shade(color: u32, amount: f32) -> Rgba {
    rgba((color << 8) | ((amount.clamp(0., 1.) * 255.).round() as u32))
}
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |n: u32| {
        let x = ((a >> n) & 255) as f32;
        let y = ((b >> n) & 255) as f32;
        (x + (y - x) * t).round() as u32
    };
    channel(16) << 16 | channel(8) << 8 | channel(0)
}
struct Paint<'a> {
    b: Bounds<Pixels>,
    w: &'a mut Window,
    sx: f32,
    sy: f32,
    alpha: f32,
}
impl Paint<'_> {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.b.origin + point(px(self.sx * x), px(self.sy * y))
    }
    fn dot(&mut self, x: f32, y: f32, r: f32, c: u32, a: f32) {
        let radius = px((r * self.sx).max(0.55));
        let start = self.at(x, y) - point(radius, radius);
        let area = Bounds::new(start, size(radius * 2., radius * 2.));
        self.w
            .paint_quad(fill(area, shade(c, a * self.alpha)).corner_radii(radius))
    }
    fn poly(&mut self, pts: impl Iterator<Item = (f32, f32)>, color: u32, a: f32) {
        let mut path = PathBuilder::fill();
        for (i, (x, y)) in pts.enumerate() {
            let pt = self.at(x, y);
            if i == 0 {
                path.move_to(pt);
            } else {
                path.line_to(pt);
            }
        }
        path.close();
        if let Ok(p) = path.build() {
            self.w.paint_path(p, shade(color, self.alpha * a));
        }
    }
    fn gradient(&mut self, layer: &LayerSpec, t: f32) {
        let colors = &layer.palette;
        let motion = layer.f("motion") * 6.8;
        let spread = layer.f("spread").clamp(0.1, 5.);
        let grain = layer.f("grain");
        // Smoothly interpolate across a low-resolution colour lattice. Each
        // horizontal segment is shaded by the GPU. Bound the work per output.
        let cols = layer.f("density") as usize;
        let rows = (f32::from(self.b.size.height) / 4.).clamp(12., 192.) as usize;
        let pick = |x: usize, y: usize| colors[(x + y * cols) % colors.len()];
        let sample = |x: usize, y: f32| {
            let p = (y * cols as f32 / spread
                + 0.55
                + motion * (x as f32 * 1.2 + t * 0.42 + y * 5.).sin())
            .max(0.);
            let s = p.floor() as usize;
            let k =
                (p.fract() + grain * (rand((y * 10000.) as u32 + x as u32) - 0.5)).clamp(0., 1.);
            mix(pick(x, s), pick(x, s + 1), k * k * (3. - 2. * k))
        };
        for row in 0..rows {
            let top = row as f32 / rows as f32;
            let bottom = (row + 1) as f32 / rows as f32;
            let mut start = sample(0, top);
            for col in 0..cols {
                let end = sample(col + 1, top);
                let width = 1920. / cols as f32;
                let rect = Bounds::from_corners(
                    self.at(col as f32 * width, 1080. * top),
                    self.at((col + 1) as f32 * width, 1080. * bottom),
                );
                self.w.paint_quad(fill(
                    rect,
                    linear_gradient(
                        90.,
                        linear_color_stop(shade(start, self.alpha), 0.),
                        linear_color_stop(shade(end, self.alpha), 1.),
                    ),
                ));
                start = end;
            }
        }
    }
    fn render(&mut self, layer: &LayerSpec, elapsed: f32, offset: u32) {
        let t = elapsed * layer.speed;
        let c = layer.color;
        let a = layer.alpha;
        match layer.kind {
            Kind::Mesh => {
                if let Some([x0, y0, x1, y1]) = layer.mesh_rect {
                    let b = Bounds::from_corners(self.at(x0, y0), self.at(x1, y1));
                    let mut crop = Paint {
                        b,
                        w: &mut *self.w,
                        sx: f32::from(b.size.width) / 1920.,
                        sy: f32::from(b.size.height) / 1080.,
                        alpha: self.alpha,
                    };
                    crop.gradient(layer, t);
                } else {
                    self.gradient(layer, t)
                }
            }
            Kind::Procedural => self.procedural(layer, elapsed, offset),
            Kind::Wave => {
                let side = string(&layer.item["side"]);
                let (length, depth) = if matches!(side, "left" | "right") {
                    (1080., 1920.)
                } else {
                    (1920., 1080.)
                };
                let at = |x, y| match side {
                    "top" => (x, y),
                    "left" => (y, x),
                    "right" => (1920. - y, x),
                    _ => (x, 1080. - y),
                };
                let points = (0..=160)
                    .map(|i| {
                        let x = i as f32 * length / 160.;
                        at(
                            x,
                            depth * layer.y - layer.size * (x * TAU / layer.span + t).sin(),
                        )
                    })
                    .chain([at(length, 0.), at(0., 0.)]);
                self.poly(points, c, a);
            }
            Kind::Spot => {
                let x = 1920. * layer.x;
                let y = 1080. * layer.f("y");
                let angle =
                    layer.f("angle").to_radians() + layer.size * (t + offset as f32).sin() * 0.45;
                let (sin, cos) = angle.sin_cos();
                let length = layer.f("length");
                let r = layer.span * 0.5;
                let end = |s: f32| {
                    (
                        x + length * sin + s * r * cos,
                        y + length * cos - s * r * sin,
                    )
                };
                self.poly([(x, y), end(1.), end(-1.)].into_iter(), c, a * 0.65);
            }
            Kind::Fireworks => {
                for j in 0..3 {
                    let u = (t * 0.82 + j as f32 * 0.42).rem_euclid(1_000_000.);
                    let m = u.floor() as u32 + j * 317;
                    let f = u.fract();
                    let x = 190. + rand(m + 5) * 1520.;
                    let y = 130. + rand(m + 31) * 430.;
                    let col = [0xff7195, 0xffd082, 0x83cfff, 0xa5fff3, 0xe087ff][m as usize % 5];
                    if f < 0.28 {
                        self.dot(x, 1080. - (1080. - y) * f / 0.28, 3.6, col, 1.);
                        continue;
                    }
                    let k = (f - 0.28) / 0.72;
                    for i in 0..layer.count {
                        let theta = TAU * rand(i + m);
                        let dist = (0.55 + rand(i + 27) * 0.7) * 330. * (2. - k) * k;
                        self.dot(
                            x + dist * theta.cos(),
                            y + dist * theta.sin() + 170. * k * k,
                            layer.size * 1.6,
                            col,
                            1. - k,
                        );
                    }
                }
            }
            kind => {
                for i in 0..layer.count {
                    let s = i * 5 + offset;
                    let u = rand(s);
                    let v = rand(s + 1);
                    let z = rand(s + 2);
                    let r = layer.size * (0.55 + z);
                    match kind {
                        Kind::Stars => self.dot(
                            u * 1920.,
                            v * 1080.,
                            r,
                            c,
                            a * (0.62 + 0.38 * (u * 88. + t * (1. + z)).sin()),
                        ),
                        Kind::Rain => {
                            let y = (v * 1120. + t * (50. + z * 65.)).rem_euclid(1120.) - 20.;
                            let x = u * 1920.;
                            let area = Bounds::new(
                                self.at(x, y),
                                size(
                                    px((layer.size * self.sx).max(1.)),
                                    px(layer.span * (1. + z) * self.sy),
                                ),
                            );
                            self.w.paint_quad(fill(area, shade(c, a * self.alpha)));
                        }
                        Kind::Snow => {
                            let y = (v * 1180. + t * (38. + z * 65.)).rem_euclid(1180.) - 50.;
                            self.dot(
                                u * 1920. + (v * 40. + t).sin() * layer.span * 20.,
                                y,
                                r,
                                c,
                                a,
                            );
                        }
                        _ => unreachable!(),
                    }
                }
            }
        }
    }
}

pub(super) fn paint(run: Running) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, w, _| {
            if run.params.alpha <= 0. || b.size.width <= px(0.) || b.size.height <= px(0.) {
                return;
            }
            let seconds = run.since.elapsed().as_secs_f32();
            let mut d = Paint {
                b,
                w,
                sx: f32::from(b.size.width) / 1920.,
                sy: f32::from(b.size.height) / 1080.,
                alpha: run.params.alpha,
            };
            if let Some((a, z)) = run.spec.bg {
                d.w.paint_quad(fill(
                    b,
                    linear_gradient(
                        180.,
                        linear_color_stop(shade(a, d.alpha), 0.),
                        linear_color_stop(shade(z, d.alpha), 1.),
                    ),
                ));
            }
            for (i, l) in run.spec.layers.iter().enumerate() {
                d.render(l, seconds * run.params.speed, i as u32 * 9877 + 19);
            }
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    #[test]
    fn gradient_endpoints_and_rgb_channels() {
        assert_eq!(super::mix(0xff0044, 0x00ff22, 0.5), 0x808033);
        assert_eq!(super::mix(0xff0044, 0x00ff22, 0.), 0xff0044);
        assert_eq!(super::mix(0xff0044, 0x00ff22, 1.), 0x00ff22);
    }
}
