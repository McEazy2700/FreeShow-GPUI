//! Static CSS rotations. Keep authoring coordinates intact and transform
//! the native geometry at paint time. Screen pixels follow CSS, y down.
mod photo;
pub(crate) use photo::Raster;
#[cfg(test)]
mod tests;
use crate::{Layer, show::css};
use gpui::{Div, ObjectFit, WindowTextSystem, canvas, div, img, prelude::*, px};
type P = [f32; 2];
type Rect = [f32; 4];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Anchor {
    Ratio(f32),
    Pixel(f32),
}
impl Anchor {
    fn read(s: &str, x: bool) -> Option<Self> {
        match (x, s) {
            (_, "center") => Some(Self::Ratio(0.5)),
            (true, "left") | (false, "top") => Some(Self::Ratio(0.)),
            (true, "right") | (false, "bottom") => Some(Self::Ratio(1.)),
            (_, "0") => Some(Self::Pixel(0.)),
            _ if s.ends_with('%') => Some(Self::Ratio(number(s.strip_suffix('%')?, 1000.)? * 0.01)),
            _ => Some(Self::Pixel(number(s.strip_suffix("px")?, 16384.)?)),
        }
    }
    fn value(self, extent: f32, scale: f32) -> f32 {
        match self {
            Self::Pixel(p) => p * scale,
            Self::Ratio(r) => r * extent,
        }
    }
}

fn number(s: &str, limit: f32) -> Option<f32> {
    let v = s.parse::<f32>().ok()?;
    (v.abs() <= limit).then_some(v)
}
fn angle(s: &str) -> Option<f32> {
    let s = s.trim();
    if s == "0" || s == "none" {
        return Some(0.);
    }
    for (unit, factor) in [
        ("deg", 1.),
        ("grad", 0.9),
        ("rad", 180. / std::f32::consts::PI),
        ("turn", 360.),
    ] {
        if let Some(n) = s.strip_suffix(unit) {
            return Some((number(n, 360000.)? * factor) % 360.);
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rotation {
    degrees: f32,
    design: P,
    anchor: [Anchor; 2],
    // Normalized visible rect relative to the original CSS box. The
    // transform origin always belongs to that original, untrimmed box.
    viewport: Rect,
}

#[derive(Clone, Copy)]
pub(crate) struct Turn {
    sin: f32,
    cos: f32,
}
impl Turn {
    pub(crate) fn new(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        // Keep the AABB exact for quarter-turns. An extra pixel in a
        // cached raster would unnecessarily resample the entire image.
        let tidy = |n: f32| if n.abs() < 0.000001 { 0. } else { n };
        Self {
            sin: tidy(sin),
            cos: tidy(cos),
        }
    }
    pub(crate) fn vector(self, [x, y]: P) -> P {
        [self.cos * x - self.sin * y, self.sin * x + self.cos * y]
    }
    pub(crate) fn points(self, points: &mut [P], [w, h]: P) {
        for p in points {
            let [x, y] = self.vector([p[0] - w * 0.5, p[1] - h * 0.5]);
            *p = [x + w * 0.5, y + h * 0.5];
        }
    }
    fn size(self, [w, h]: P) -> P {
        [
            w * self.cos.abs() + h * self.sin.abs(),
            w * self.sin.abs() + h * self.cos.abs(),
        ]
    }
}

fn has_ink(l: &Layer) -> bool {
    l.image.is_none()
        && !l.text.is_empty()
        && (!l.text.trim().is_empty()
            || l.rich.animation_runs().iter().any(|s| {
                s.underline.is_some() || s.strikethrough.is_some() || s.background_color.is_some()
            }))
}

impl Rotation {
    pub(crate) fn read(style: &str, layer: &Layer) -> Option<Self> {
        if !style.contains("rotat") {
            return None;
        }
        let r = Self::editable(style, layer)?.visible()?;
        if has_ink(layer) {
            crate::animation::warm()
        }
        Some(r)
    }

    pub(crate) fn degrees(self) -> f32 {
        self.degrees
    }
    pub(crate) fn visible(self) -> Option<Self> {
        (0.01..359.995).contains(&self.degrees).then_some(self)
    }
    pub(crate) fn at(self, angle: f32) -> Self {
        let degrees = (angle.rem_euclid(360.) * 100.).round() * 0.01;
        Self {
            degrees: degrees.rem_euclid(360.),
            ..self
        }
    }

    pub(crate) fn editable(style: &str, layer: &Layer) -> Option<Self> {
        if layer.camera.is_some()
            || layer.video.is_some()
            || layer.scrolling.is_some()
            || layer.widget.is_some()
            || layer.button.is_some()
            || layer.text.len() > 4096
            || layer
                .image
                .as_ref()
                .is_some_and(|p| !matches!(crate::ext(p).as_str(), "png" | "jpeg" | "jpg"))
        {
            return None;
        }
        let mut r = Self::simple(style)?;
        if let Some(crop) = &layer.crop {
            layer.image.as_ref()?;
            // Invalid crops must not silently become fully visible.
            r.viewport = crop.bounds([0., 0., 1., 1.])?;
        }
        r.design = [layer.bounds[2], layer.bounds[3]];
        Some(r)
    }
    #[cfg(test)]
    fn parse(style: &str) -> Option<Self> {
        Self::simple(style)?.visible()
    }
    fn simple(style: &str) -> Option<Self> {
        let mut degrees = angle(css(style, "rotate").unwrap_or("none"))?;
        if let Some(t) = css(style, "transform").filter(|s| *s != "none") {
            let (name, args) = t.strip_suffix(')')?.split_once('(')?;
            if !matches!(name, "rotate" | "rotateZ" | "rotatez") {
                return None;
            }
            degrees += angle(args)?;
        }
        let degrees = degrees.rem_euclid(360.);
        let mut parts = css(style, "transform-origin")
            .unwrap_or("center")
            .split_ascii_whitespace();
        let mut x = parts.next()?;
        let mut y = parts.next().unwrap_or("center");
        if !matches!(parts.next(), None | Some("0" | "0px")) || parts.next().is_some() {
            return None;
        }
        if matches!(x, "top" | "bottom") || matches!(y, "left" | "right") {
            std::mem::swap(&mut x, &mut y)
        }
        Some(Self {
            degrees,
            design: [0., 0.],
            viewport: [0., 0., 1., 1.],
            anchor: [Anchor::read(x, true)?, Anchor::read(y, false)?],
        })
    }

    pub(crate) fn origin(self, w: f32, h: f32) -> [f32; 2] {
        [self.anchor[0].value(w, 1.), self.anchor[1].value(h, 1.)]
    }
    fn visible_size(self, [w, h]: P) -> P {
        [w * self.viewport[2], h * self.viewport[3]]
    }

    pub(crate) fn bounds(self, [x, y, w, h]: Rect, scale: f32) -> Rect {
        let pivot = [
            self.anchor[0].value(w, scale),
            self.anchor[1].value(h, scale),
        ];
        let turn = Turn::new(self.degrees);
        let size = self.visible_size([w, h]);
        let [dx, dy] = turn.vector([
            self.viewport[0] * w + size[0] * 0.5 - pivot[0],
            self.viewport[1] * h + size[1] * 0.5 - pivot[1],
        ]);
        let [rw, rh] = turn.size(size);
        [
            x + pivot[0] + dx - rw * 0.5,
            y + pivot[1] + dy - rh * 0.5,
            rw,
            rh,
        ]
    }

    pub(crate) fn contains(self, offset: P, size: P) -> bool {
        let [x, y] = Turn::new(-self.degrees).vector(offset);
        let [w, h] = self.visible_size(size);
        x.abs() <= 0.5 * w && y.abs() <= 0.5 * h
    }

    pub(crate) fn draw(
        self,
        layer: &Layer,
        rect: Rect,
        scale: f32,
        opacity: f32,
        animation: f32,
        fonts: &WindowTextSystem,
    ) -> Option<Div> {
        let text = if has_ink(layer) {
            Some(crate::animation::rotated(
                layer,
                scale,
                self.degrees + animation,
                fonts,
            )?)
        } else {
            None
        };
        let [x, y, w, h] = self.bounds(rect, scale);
        let mut frame = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .opacity(opacity * layer.panel.as_ref().map_or(1., |p| p.opacity));
        if let Some(panel) = layer.panel.as_ref() {
            frame = crate::shapes::rotated(
                frame,
                panel,
                self.visible_size([rect[2], rect[3]]),
                scale,
                Turn::new(self.degrees),
            );
        }
        if let Some(path) = &layer.image {
            let raster = Raster::new(layer, self);
            let source =
                crate::filters::rotated(path.to_owned().into(), layer.adjustment.as_ref(), raster);
            frame = frame.child(img(source).object_fit(ObjectFit::Fill).size_full());
        }
        Some(frame.children(text))
    }
}

// The first frame may arrive before the background font index. Keep the
// normal readable text while loading, then invalidate idle output windows.
pub(crate) fn retry(view: Div) -> Div {
    if !crate::animation::warming() {
        return view;
    }
    view.child(
        canvas(
            |_, _, _| (),
            |_, _, window, _| window.request_animation_frame(),
        )
        .absolute()
        .inset_0()
        .size_full(),
    )
}
