//! Procedural scenes on the shared 1920 × 1080 design canvas. Seeds depend
//! only on the layer and particle, not repaint rate or window size.
use super::*;
const SPECTRUM: [u32; 7] = [
    0xff635a, 0xff934a, 0xffcf56, 0x58d38b, 0x51bdff, 0x9c92ff, 0xe674d6,
];
fn rotate(x: f32, y: f32, angle: f32) -> (f32, f32) {
    let (s, c) = angle.sin_cos();
    (x * c - y * s, x * s + y * c)
}
fn phase(stops: &[(f32, (u32, f32))], u: f32) -> (u32, f32) {
    let i = stops.partition_point(|(at, _)| *at <= u);
    if i == 0 {
        return stops[0].1;
    }
    let (a, c) = stops[i - 1];
    if i == stops.len() {
        return c;
    }
    let (b, d) = stops[i];
    let k = ((u - a) / (b - a).max(f32::EPSILON)).clamp(0., 1.);
    (mix(c.0, d.0, k), c.1 * (1. - k) + d.1 * k)
}
impl Paint<'_> {
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: u32, a: f32) {
        let b = Bounds::from_corners(self.at(x, y), self.at(x + w, y + h));
        self.w.paint_quad(fill(b, shade(c, self.alpha * a)));
    }
    fn glow(&mut self, x: f32, y: f32, r: f32, c: u32, a: f32) {
        for n in 0..4 {
            let k = n as f32 * 0.2;
            self.dot(x, y, r * (1. - k), c, a * (0.12 + k * 0.43));
        }
    }
    fn shape(&mut self, l: &LayerSpec, t: f32) {
        let theta = (l.f("angle") + t).to_radians();
        let stroke = l.item["hollow"] == true;
        let mut path = if stroke {
            PathBuilder::stroke(px((l.f("thickness") * self.sx).max(0.75)))
        } else {
            PathBuilder::fill()
        };
        let kind = string(&l.item["type"]);
        let n = match kind {
            "circle" => 96,
            "rectangle" => 4,
            _ => 3,
        };
        let (x, y) = (l.x * 1920., l.f("y") * 1080.);
        for i in 0..n {
            let (dx, dy) = if n == 4 {
                (
                    if i == 0 || i == 3 { -0.5 } else { 0.5 } * l.f("width"),
                    if i <= 1 { -0.5 } else { 0.5 } * l.f("height"),
                )
            } else {
                let (s, c) = (TAU * i as f32 / n as f32).sin_cos();
                let r = if n == 3 { l.size } else { l.f("radius") };
                (r * s, -r * c)
            };
            let (dx, dy) = rotate(dx, dy, theta);
            let at = self.at(x + dx, y + dy);
            if i == 0 {
                path.move_to(at);
            } else {
                path.line_to(at);
            }
        }
        path.close();
        if let Ok(path) = path.build() {
            self.w
                .paint_path(path, shade(l.color, self.alpha * l.alpha));
        }
    }
    pub(super) fn procedural(&mut self, l: &LayerSpec, elapsed: f32, offset: u32) {
        let t = elapsed * l.speed;
        let (c, a) = (l.color, l.alpha);
        let (x, y) = (l.x * 1920., l.f("y") * 1080.);
        let color = |i: usize| l.palette[i % l.palette.len()];
        match string(&l.item["type"]) {
            "circle" | "triangle" | "rectangle" => self.shape(l, t),
            "cycle" => {
                let (color, alpha) = phase(&l.stops, (t / 24.).rem_euclid(1.));
                self.rect(0., 0., 1920., 1080., color, alpha);
            }
            "bubbles" => {
                let pulse = elapsed * l.f("pulseSpeed");
                let variation = l.f("maxSizeVariation");
                for i in 0..l.count {
                    let s = offset + i * 3;
                    let k = rand(s);
                    let size =
                        (l.size + variation * rand(s + 1)) * (1. + 0.11 * (pulse + k * TAU).sin());
                    let x = k * 1920. + (t * 0.6 + k * 13.).sin() * 28.;
                    let y = 1140. - (rand(s + 2) * 1200. + t * (18. + 38. * k)).rem_euclid(1200.);
                    self.dot(x, y, size, c, a * 0.8);
                    self.dot(x, y, size * 0.93, 0x487fb1, a * 0.34);
                    self.dot(x - size * 0.32, y - size * 0.4, size * 0.18, 0xffffff, a);
                }
            }
            "galaxy" => {
                let arms = l.f("armCount") as u32;
                let swirl = l.f("swirlStrength") * 12.;
                for i in 0..l.count {
                    let seed = offset + i * 3;
                    let r = rand(seed).sqrt();
                    let jitter = (rand(seed + 1) - 0.5) * (1.1 - r * 0.8);
                    let u =
                        t.to_radians() + TAU * (i % arms) as f32 / arms as f32 + r * swirl + jitter;
                    let (s, c) = u.sin_cos();
                    self.dot(
                        960. + r * c * 915.,
                        540. + r * s * 468.,
                        l.size * (0.4 + rand(seed + 2) * 1.7),
                        color(i as usize),
                        1. - r * 0.45,
                    );
                }
                self.glow(960., 540., 96., color(0), 0.65);
            }
            "grass" => {
                let (w, h) = (l.f("width"), l.f("height"));
                for i in 0..l.count {
                    let u = rand(offset + i);
                    let x = u * 1920.;
                    let dy = h * (0.5 + rand(offset + i + 918));
                    let wind = dy * 0.3 * (t * 1.6 + x / 166.).sin();
                    self.poly(
                        [
                            (x - w, 1080.),
                            (x + wind * 0.45, 1080. - dy * 0.6),
                            (x + wind, 1080. - dy),
                            (x + w, 1080.),
                        ]
                        .into_iter(),
                        mix(c, 0x000000, u * 0.36),
                        a,
                    );
                }
            }
            "city" => {
                let (w, h) = (l.f("width"), l.f("height"));
                let windows = l.item["night"] == true;
                let flicker = l.f("flickerSpeed");
                let glass = l.aux;
                for i in 0..l.count {
                    let x = i as f32 * 1920. / l.count as f32;
                    let height = h * (0.25 + 0.75 * rand(offset + i));
                    let y = 1080. - height;
                    self.rect(x, y, w, height, c, a);
                    if windows {
                        for j in 0..24 {
                            let k = rand(offset + i * 31 + j);
                            if k < 0.4 {
                                continue;
                            }
                            let brightness = 0.4 + 0.35 * (elapsed * flicker + k * 50.).sin();
                            self.rect(
                                x + w * (0.12 + (j % 3) as f32 * 0.3),
                                y + height * (0.06 + 0.115 * (j / 3) as f32),
                                w * 0.13,
                                height * 0.056,
                                glass,
                                brightness,
                            );
                        }
                    }
                }
            }
            "confetti" => {
                let looping = l.item["loop"] == true;
                let solid = l.item["color"] != "";
                for i in 0..l.count {
                    let s = offset + i * 4;
                    let u = rand(s);
                    let progress = rand(s + 1) + t.abs() * (0.2 + rand(s + 2) * 0.1);
                    if !looping && progress > 1. {
                        continue;
                    }
                    let y = progress.fract() * 1170. - 45.;
                    let x = 1920. * u + (t * 3. + 30. * u).sin() * 52.;
                    let w = 4. * l.size;
                    let h = 8. * l.size;
                    let spin = t * 5. + u * 17.;
                    let points = [(-w, -h), (w, -h), (w, h), (-w, h)]
                        .into_iter()
                        .map(|(u, v)| {
                            let (u, v) = rotate(u * spin.cos(), v, spin);
                            (x + u, y + v)
                        });
                    self.poly(points, if solid { c } else { SPECTRUM[i as usize % 7] }, a);
                }
            }
            "rays" => {
                let count = l.f("numRays") as u32;
                self.rect(0., 0., 1920., 1080., l.color, 1.);
                for i in 0..count {
                    let angle = t * 0.14 + TAU * i as f32 / count as f32;
                    let r = |delta: f32| {
                        let (s, c) = (angle + delta).sin_cos();
                        (960. + 1500. * c, 540. + 1500. * s)
                    };
                    self.poly(
                        [(960., 540.), r(0.), r(TAU * 0.5 / count as f32)].into_iter(),
                        l.aux,
                        1.,
                    );
                }
            }
            "candle" => {
                let (w, h) = (l.f("width"), l.f("height"));
                self.rect(x - w * 0.5, y - h, w, h, c, a);
                self.rect(x - w * 0.5, y - h, w * 0.21, h, 0xffffff, a * 0.18);
                self.rect(x - 2., y - h - 20., 4., 20., 0x36261b, a);
                if l.item["lit"] == true {
                    let y = y - h - 20.;
                    let r = w * (0.15 + 0.015 * (t * 1.6).sin());
                    self.glow(x, y - r, 7. * r, 0xffa345, a * 0.43);
                    self.poly(
                        [
                            (x - r, y - r),
                            (x + 0.35 * r * t.sin(), y - 4.2 * r),
                            (x + r, y - r),
                        ]
                        .into_iter(),
                        0xffc354,
                        a,
                    );
                    self.dot(x, y - r, r, 0xffc354, a);
                    self.dot(x, y - r, r * 0.62, 0xfff0ac, a);
                }
            }
            "sun" => {
                let r = l.f("radius");
                let blades = l.f("rayCount") as u32;
                self.glow(x, y, r * 2.9, c, a * 0.4);
                for i in 0..blades {
                    let theta = TAU * (i as f32 / blades as f32) + t * 0.05;
                    let len = l.f("rayLength");
                    let w = l.f("rayWidth");
                    self.poly(
                        [(r, -w), (r + len, 0.), (r, w)].into_iter().map(|(u, v)| {
                            let (u, v) = rotate(u, v, theta);
                            (x + u, y + v)
                        }),
                        c,
                        a * 0.6,
                    );
                }
                self.dot(x, y, r, c, a);
            }
            "lens_flare" => {
                let r = l.f("radius") * (0.96 + 0.04 * elapsed.cos());
                self.glow(x, y, r, 0xffdf9a, 0.84);
                self.dot(x, y, r * 0.15, 0xfffcf3, 1.);
                for i in 0..l.f("flareDiscNum") as u32 {
                    let f = rand(i + offset) * 2.;
                    self.dot(
                        x + (960. - x) * f,
                        y + (540. - y) * f,
                        r * rand(i + offset + 102) * 0.64,
                        SPECTRUM[i as usize % 7],
                        0.14,
                    );
                }
            }
            "rainbow" => {
                let width = l.f("bandWidth");
                let y = 1070. - 1080. * l.y;
                for (i, c) in SPECTRUM.iter().enumerate() {
                    let r = 850. - i as f32 * width;
                    if r <= 0. {
                        break;
                    }
                    let mut stroke = PathBuilder::stroke(px((width * self.sx).max(1.)));
                    for j in 0..=100 {
                        let (s, c) = (TAU * 0.5 * j as f32 / 100.).sin_cos();
                        let p = self.at(960. - r * c, y - r * s);
                        if j == 0 {
                            stroke.move_to(p);
                        } else {
                            stroke.line_to(p);
                        }
                    }
                    if let Ok(path) = stroke.build() {
                        self.w.paint_path(path, shade(*c, 0.8 * self.alpha));
                    }
                }
            }
            "mountains" => {
                for j in 0..3 {
                    let h = l.f("height");
                    let points = (0..=36)
                        .map(|i| {
                            let x = i as f32 * 1920. / 36.;
                            (
                                x,
                                1080.
                                    - l.y * 1080.
                                    - (1. - j as f32 * 0.25) * h * rand(i + j * 41 + offset),
                            )
                        })
                        .chain([(1920., 1080.), (0., 1080.)]);
                    self.poly(points, mix(c, 0x06071a, j as f32 * 0.31), a);
                }
            }
            "bloom" | "fog" => {
                let fog = l.item["type"] == "fog";
                let count = if fog {
                    l.count
                } else {
                    l.f("blobCount") as u32
                };
                let blur = if fog { l.f("blur") } else { l.f("blurAmount") };
                let spread = l.f("spread");
                let strength = if fog { l.f("opacity") * a } else { 0.45 };
                for i in 0..count {
                    let j = offset + i * 3;
                    let phase = rand(j) * TAU + t * 0.08;
                    let x = if fog {
                        (2300. * rand(j + 1) + t * 20.).rem_euclid(2300.) - 190.
                    } else {
                        960. + 1000. * phase.sin()
                    };
                    let y = if fog {
                        1080. - spread * rand(j + 2) + 40. * phase.sin()
                    } else {
                        540. + 550. * (phase * 1.2 + i as f32).cos()
                    };
                    let r = if fog { l.size } else { 200. };
                    self.glow(
                        x,
                        y,
                        (r + blur) * (0.6 + rand(j + 2)),
                        if fog { c } else { color(i as usize) },
                        strength,
                    );
                }
            }
            "aurora" => {
                let bands = l.f("bandCount") as u32;
                let opacity = l.f("opacity");
                let amp = l.f("amplitude");
                let wave = l.f("wavelength");
                for i in 0..bands {
                    let u = i as f32 / bands as f32;
                    for j in 0..40 {
                        let x = j as f32 * 48.;
                        let y = 540. + u * 170. + amp * (x * TAU / wave + t + u * 2.).sin();
                        let colored = shade(color(i as usize), self.alpha * opacity);
                        let b = Bounds::from_corners(self.at(x, y - 480.), self.at(x + 48., y));
                        self.w.paint_quad(fill(
                            b,
                            linear_gradient(
                                180.,
                                linear_color_stop(rgba(0), 0.),
                                linear_color_stop(colored, 1.),
                            ),
                        ));
                    }
                }
            }
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn phase_holds_endpoints_and_mixes_intermediate_colors() {
        let points = [(0.25, (0, 0.)), (0.75, (0xffffff, 1.))];
        assert_eq!(super::phase(&points, 0.), (0, 0.));
        assert_eq!(super::phase(&points, 0.8), (0xffffff, 1.));
        assert_eq!(super::phase(&points, 0.5), (0x808080, 0.5));
    }
}
