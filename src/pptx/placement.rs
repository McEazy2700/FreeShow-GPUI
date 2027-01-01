//! DrawingML uses y-down coordinates and 60,000 units per clockwise
//! degree. Carry the group basis until the last child, so an anisotropic
//! scale and a nested turn are composed before deciding about shear.
use super::{Node, Rect, Work, child, num, on};

pub(super) const UNITS: f64 = 60_000.;
type Point = [f64; 2];
fn angle(node: Node<'_>, work: &mut Work) -> f64 {
    let Some(raw) = node.attribute("rot") else {
        return 0.;
    };
    match raw.trim().parse::<i32>() {
        Ok(v) => (v % 21_600_000) as f64 / UNITS,
        Err(_) => {
            work.warn("invalid rotation");
            0.
        }
    }
}
fn sign(flip: bool) -> f64 {
    if flip { -1. } else { 1. }
}
fn scale([x, y]: Point, k: f64) -> Point {
    [x * k, y * k]
}

#[derive(Clone, Copy)]
pub(super) struct Placement {
    pub rect: Rect,
    degrees: f64,
    pub flip: [bool; 2],
}
impl Placement {
    pub fn plain(rect: Rect) -> Self {
        Self {
            rect,
            degrees: 0.,
            flip: [false; 2],
        }
    }
    pub fn css(self) -> String {
        let mut style = self.rect.css();
        if self.turned() {
            style.push_str(&format!("transform:rotate({:.7}deg);", self.degrees));
        }
        style
    }
    pub fn turned(self) -> bool {
        let d = self.degrees.rem_euclid(360.);
        d.min(360. - d) > 0.0000001
    }
    // FreeShow has separate fill and text layers. Asymmetric insets
    // displace the text center before the outer shape turns.
    pub fn text(self, mut inset: Rect, props: Option<Node<'_>>, work: &mut Work) -> Self {
        let outer = self.rect;
        let cx = outer.x + outer.w * 0.5;
        let cy = outer.y + outer.h * 0.5;
        let dx = (inset.x + inset.w * 0.5 - cx) * sign(self.flip[0]);
        let dy = (inset.y + inset.h * 0.5 - cy) * sign(self.flip[1]);
        let (s, c) = self.degrees.to_radians().sin_cos();
        inset.x = cx + c * dx - s * dy - inset.w * 0.5;
        inset.y = cy + s * dx + c * dy - inset.h * 0.5;
        let mut degrees = self.degrees;
        if let Some(node) = props {
            if node.attribute("upright").is_some_and(on) {
                degrees = 0.;
            }
            degrees += angle(node, work);
            if node.attribute("vert").is_some_and(|v| v != "horz") {
                work.warn("vertical writing modes");
            }
        }
        Self {
            rect: inset,
            degrees: degrees % 360.,
            flip: [false; 2],
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Transform {
    origin: Point,
    x: Point,
    y: Point,
    flip: [bool; 2],
}
struct Frame {
    center: Point,
    x: Point,
    y: Point,
    flip: [bool; 2],
}

impl Transform {
    pub fn root(canvas: Rect, unit: f64) -> Self {
        Self {
            origin: [canvas.x, canvas.y],
            x: [unit, 0.],
            y: [0., unit],
            flip: [false; 2],
        }
    }
    fn vector(self, x: f64, y: f64) -> Point {
        [self.x[0] * x + self.y[0] * y, self.x[1] * x + self.y[1] * y]
    }
    fn frame(self, xf: Node<'_>, work: &mut Work) -> Option<Frame> {
        let off = child(xf, "off")?;
        let ext = child(xf, "ext")?;
        let (w, h) = (num(ext, "cx", 0.), num(ext, "cy", 0.));
        if w <= 0. || h <= 0. {
            return None;
        }
        let [x, y] = self.vector(num(off, "x", 0.) + w * 0.5, num(off, "y", 0.) + h * 0.5);
        let (s, c) = angle(xf, work).to_radians().sin_cos();
        let [hflip, vflip] = ["flipH", "flipV"].map(|key| xf.attribute(key).is_some_and(on));
        let f = Frame {
            center: [self.origin[0] + x, self.origin[1] + y],
            x: scale(self.vector(c, s), w * sign(hflip)),
            y: scale(self.vector(-s, c), h * sign(vflip)),
            flip: [self.flip[0] ^ hflip, self.flip[1] ^ vflip],
        };
        if ![f.center, f.x, f.y]
            .into_iter()
            .flatten()
            .all(|v| v.abs() < 1e7)
        {
            work.warn("extreme drawing transform");
            return None;
        }
        Some(f)
    }
    pub fn bounds(self, xf: Node<'_>, work: &mut Work) -> Option<Placement> {
        let f = self.frame(xf, work)?;
        let w = f.x[0].hypot(f.x[1]);
        let h = f.y[0].hypot(f.y[1]);
        if !(1e-9..1e7).contains(&w) || !(1e-9..1e7).contains(&h) {
            work.warn("degenerate drawing transform");
            return None;
        }
        let dot = f.x[0] * f.y[0] + f.x[1] * f.y[1];
        if dot.abs() > 1e-7 * w * h {
            work.warn("group shear approximated");
        }
        let [ux, uy] = scale(f.x, sign(f.flip[0]));
        Some(Placement {
            rect: Rect {
                x: f.center[0] - w * 0.5,
                y: f.center[1] - h * 0.5,
                w,
                h,
            },
            degrees: uy.atan2(ux).to_degrees(),
            flip: f.flip,
        })
    }
    pub fn group(self, xf: Node<'_>, work: &mut Work) -> Self {
        let (Some(frame), Some(off), Some(ext)) =
            (self.frame(xf, work), child(xf, "chOff"), child(xf, "chExt"))
        else {
            work.warn("invalid group transform");
            return self;
        };
        let (w, h) = (num(ext, "cx", 0.), num(ext, "cy", 0.));
        if w <= 0. || h <= 0. {
            work.warn("invalid group transform");
            return self;
        }
        let mut out = Self {
            origin: [0.; 2],
            x: scale(frame.x, 1. / w),
            y: scale(frame.y, 1. / h),
            flip: frame.flip,
        };
        let [dx, dy] = out.vector(num(off, "x", 0.) + w * 0.5, num(off, "y", 0.) + h * 0.5);
        out.origin = [frame.center[0] - dx, frame.center[1] - dy];
        if ![out.origin, out.x, out.y]
            .into_iter()
            .flatten()
            .all(|v| v.abs() < 1e12)
        {
            work.warn("extreme group transform");
            return self;
        }
        out
    }
}
