//! Live annotation plane. Coordinates and widths use a 1920 × 1080 reference canvas.
//! Completed point buffers are shared by the preview, output windows, history and library.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};

#[cfg(test)]
mod tests;
mod view;

const W: f32 = 1920.;
const H: f32 = 1080.;
const MAX_STROKES: usize = 2048;
const MAX_POINTS: usize = 8192;
const MAX_LIBRARY_BYTES: usize = 16 * 1024 * 1024;
type Pos = [f32; 2];
type Picture = Arc<Vec<Stroke>>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Tool {
    #[default]
    Pen,
    Marker,
    Dots,
    Line,
    Arrow,
    Rectangle,
    Ellipse,
    Fill,
    Eraser,
    Pointer,
    Focus,
    Zoom,
    Particles,
}
use Tool::*;

#[derive(Clone, Debug)]
pub enum Action {
    Select(Tool),
    Color(u32),
    Width(i16),
    Opacity(i16),
    Save,
    Recall(usize),
    Delete(usize),
    Cancel,
    Export,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Stroke {
    color: u32,
    width: u16,
    tool: Tool,
    points: Arc<Vec<Pos>>,
    #[serde(default)]
    opacity: Option<u8>,
}
#[derive(Clone)]
pub struct Spot {
    tool: Tool,
    center: Pos,
    color: u32,
    size: f32,
    alpha: u8,
    trail: Option<Arc<Vec<(std::time::Instant, Pos)>>>,
}
impl Spot {
    pub fn zoom(&self, width: f32) -> Option<(f32, f32, f32)> {
        if self.tool != Zoom {
            return None;
        }
        let expanded = width * (self.size / 100.).clamp(1.1, 4.);
        let scale = (width - expanded) / W;
        Some((expanded, self.center[0] * scale, self.center[1] * scale))
    }
    fn add_particle(&mut self, now: std::time::Instant) {
        let trail = self.trail.get_or_insert_with(Default::default);
        if trail
            .last()
            .is_some_and(|(t, _)| now.duration_since(*t).as_millis() < 20)
        {
            return;
        }
        let trail = Arc::make_mut(trail);
        trail.retain(|(t, _)| now.duration_since(*t).as_millis() < 500);
        trail.push((now, self.center));
    }
}

fn ellipse(a: Pos, b: Pos) -> Vec<Pos> {
    let mut path = Vec::with_capacity(97);
    for i in 0..96 {
        let (s, c) = (std::f32::consts::TAU * i as f32 / 96.).sin_cos();
        path.push([
            a[0] + (b[0] - a[0]) * (1. + c) * 0.5,
            a[1] + (b[1] - a[1]) * (1. + s) * 0.5,
        ]);
    }
    path.push(path[0]);
    path
}

fn delta(a: Pos, b: Pos) -> Pos {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: Pos, b: Pos) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn distance_sq(a: Pos, b: Pos) -> f32 {
    let v = delta(a, b);
    dot(v, v)
}
fn point_segment_sq(p: Pos, a: Pos, b: Pos) -> f32 {
    let v = delta(b, a);
    let t = (dot(delta(p, a), v) / dot(v, v).max(f32::EPSILON)).clamp(0., 1.);
    distance_sq(p, [a[0] + t * v[0], a[1] + t * v[1]])
}
fn crosses(a: Pos, b: Pos, c: Pos, d: Pos) -> bool {
    fn side(a: Pos, b: Pos, c: Pos) -> f32 {
        let [x, y] = delta(b, a);
        let [u, v] = delta(c, a);
        x * v - u * y
    }
    side(a, b, c) * side(a, b, d) < 0. && side(c, d, a) * side(c, d, b) < 0.
}

impl Stroke {
    fn extend(&mut self, p: Pos) -> bool {
        let path = Arc::make_mut(&mut self.points);
        let a = path[0];
        match self.tool {
            Pen | Marker | Dots => {
                let n = path.len();
                if n >= MAX_POINTS || distance_sq(p, path[n - 1]) < 0.25 {
                    return false;
                }
                // Coalesce near-collinear pointer samples without losing reversals.
                if n > 1 && point_segment_sq(path[n - 1], path[n - 2], p) < 0.04 {
                    path.pop();
                }
                path.push(p);
            }
            Line | Arrow | Rectangle => {
                *path = match self.tool {
                    Rectangle => vec![a, [p[0], a[1]], p, [a[0], p[1]], a],
                    Arrow => {
                        let [dx, dy] = delta(p, a);
                        let scale =
                            ((self.width as f32 * 4.).max(25.) / dx.hypot(dy).max(1.)).min(0.5);
                        let wing = |sign: f32| {
                            [
                                p[0] - scale * (dx + sign * dy / 2.),
                                p[1] - scale * (dy - sign * dx / 2.),
                            ]
                        };
                        vec![a, p, wing(1.), p, wing(-1.)]
                    }
                    _ => vec![a, p],
                };
            }
            _ => return false,
        }
        true
    }

    // An eraser sweeps a capsule, not a sequence of disconnected points. This also
    // catches a fast mouse motion crossing a thin line between two events.
    fn hit(&self, a: Pos, b: Pos, radius: f32) -> bool {
        if self.tool == Fill {
            return false;
        }
        let reach = radius + self.thickness() * 0.5;
        let r2 = reach * reach;
        let left = a[0].min(b[0]) - reach;
        let right = a[0].max(b[0]) + reach;
        let top = a[1].min(b[1]) - reach;
        let bottom = a[1].max(b[1]) + reach;
        if self.points.len() == 1 {
            return point_segment_sq(self.points[0], a, b) <= r2;
        }
        self.points.windows(2).any(|s| {
            let (c, d) = (s[0], s[1]);
            if (c[0] < left && d[0] < left)
                || (c[0] > right && d[0] > right)
                || (c[1] < top && d[1] < top)
                || (c[1] > bottom && d[1] > bottom)
            {
                return false;
            }
            crosses(a, b, c, d)
                || point_segment_sq(c, a, b) <= r2
                || point_segment_sq(d, a, b) <= r2
                || point_segment_sq(a, c, d) <= r2
                || point_segment_sq(b, c, d) <= r2
        })
    }
    fn thickness(&self) -> f32 {
        self.width as f32 * if self.tool == Marker { 3. } else { 1. }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Drawing {
    name: String,
    strokes: Picture,
}
fn validate(drawings: &[Drawing]) -> Result<()> {
    ensure!(drawings.len() <= 128, "Drawing library is full");
    for d in drawings {
        ensure!(
            !d.name.trim().is_empty() && d.name.len() <= 160 && !d.name.contains(char::is_control),
            "Enter a short drawing name"
        );
        ensure!(
            (1..=MAX_STROKES).contains(&d.strokes.len()),
            "Invalid drawing size"
        );
        let mut points = 0;
        for s in d.strokes.iter() {
            points += s.points.len();
            ensure!(
                points <= 250_000 && (1..=MAX_POINTS).contains(&s.points.len()),
                "Drawing has too many points"
            );
            ensure!(
                !matches!(s.tool, Eraser | Pointer | Focus | Zoom | Particles)
                    && (1..=128).contains(&s.width)
                    && s.color <= 0xffffff
                    && s.opacity.is_none_or(|v| (1..=100).contains(&v)),
                "Invalid drawing tool"
            );
            ensure!(
                s.points
                    .iter()
                    .all(|&[x, y]| (-W..=2. * W).contains(&x) && (-H..=2. * H).contains(&y)),
                "Invalid drawing coordinates"
            );
        }
    }
    Ok(())
}

fn load(path: &std::path::Path) -> Result<Vec<Drawing>> {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let mut bytes = vec![];
    file.take(MAX_LIBRARY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_LIBRARY_BYTES,
        "Drawing library too large"
    );
    let drawings: Vec<Drawing> = serde_json::from_slice(&bytes)?;
    validate(&drawings)?;
    Ok(drawings)
}
fn store(path: &std::path::Path, drawings: &[Drawing]) -> Result<()> {
    validate(drawings)?;
    let bytes = serde_json::to_vec(drawings)?;
    ensure!(
        bytes.len() <= MAX_LIBRARY_BYTES,
        "Drawing library too large"
    );
    crate::show::save(path, &bytes)
}

#[derive(Clone, Copy)]
enum Gesture {
    Erase { last: Pos, touched: bool },
    Paint { start: Pos },
}

#[derive(Default)]
struct History {
    current: Weak<Vec<Stroke>>,
    undo: Vec<Picture>,
    redo: Vec<Picture>,
    gesture: Option<Gesture>,
}
impl History {
    fn check(&mut self, image: &Picture) -> bool {
        if self.current.ptr_eq(&Arc::downgrade(image)) {
            return true;
        }
        // A full output reset or a project switch must end a drag and its history.
        *self = Self::default();
        self.current = Arc::downgrade(image);
        false
    }
    fn checkpoint(&mut self, image: &Picture) {
        if self.undo.len() == 40 {
            self.undo.remove(0);
        }
        self.undo.push(image.clone());
        self.redo.clear();
    }
    fn replace(&mut self, image: &mut Picture, new: Picture) {
        self.check(image);
        self.gesture = None;
        if !Arc::ptr_eq(image, &new) {
            self.checkpoint(image);
            *image = new;
            self.current = Arc::downgrade(image);
        }
    }
    fn travel(&mut self, image: &mut Picture, redo: bool) {
        self.check(image);
        self.gesture = None;
        let (src, dst) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(next) = src.pop() {
            dst.push(std::mem::replace(image, next));
            self.current = Arc::downgrade(image);
        }
    }
    fn begin(
        &mut self,
        image: &mut Picture,
        tool: Tool,
        color: u32,
        width: u16,
        opacity: Option<u8>,
        p: Pos,
    ) -> Result<()> {
        self.check(image);
        self.gesture = None;
        if tool == Eraser {
            self.gesture = Some(Gesture::Erase {
                last: p,
                touched: false,
            });
            self.drag(image, width, p);
            return Ok(());
        }
        ensure!(
            image.len() < MAX_STROKES
                && image.iter().map(|s| s.points.len()).sum::<usize>() + MAX_POINTS <= 250_000,
            "Clear or undo some strokes first"
        );
        self.checkpoint(image);
        let s = Stroke {
            color,
            width,
            tool,
            points: Arc::new(vec![p]),
            opacity,
        };
        Arc::make_mut(image).push(s);
        self.current = Arc::downgrade(image);
        if tool != Fill {
            self.gesture = Some(Gesture::Paint { start: p });
        }
        Ok(())
    }
    fn drag(&mut self, image: &mut Picture, width: u16, p: Pos) -> bool {
        if !self.check(image) {
            return false;
        }
        let Some(gesture) = self.gesture else {
            return false;
        };
        self.current = Weak::new();
        let dirty = match gesture {
            Gesture::Paint { start } => {
                let s = Arc::make_mut(image).last_mut().expect("active drawing");
                if s.tool == Ellipse {
                    s.points = Arc::new(ellipse(start, p));
                    true
                } else {
                    s.extend(p)
                }
            }
            Gesture::Erase { last, touched } => {
                let radius = (width as f32).max(12.);
                let hit = |s: &Stroke| s.hit(last, p, radius);
                let found = image.iter().any(hit);
                if found {
                    if !touched {
                        self.checkpoint(image);
                    }
                    Arc::make_mut(image).retain(|s| !hit(s));
                }
                self.gesture = Some(Gesture::Erase {
                    last: p,
                    touched: touched || found,
                });
                found
            }
        };
        self.current = Arc::downgrade(image);
        dirty
    }
}

pub struct Board {
    history: History,
    tool: Tool,
    color: u32,
    width: u16,
    name: crate::Field,
    zoom: u16,
    opacity: Option<u8>,
    library: Vec<Drawing>,
    error: Option<String>,
    deleting: Option<usize>,
}

// The GPUI renderer and the SVG writer consume the same geometry. Dots are
// resampled by distance, so their spacing doesn't depend on the mouse poll rate.
enum Ink<'a> {
    Tint,
    Dot(Pos),
    Path(&'a [Pos]),
}

impl Tool {
    fn percent(self, opacity: Option<u8>) -> u8 {
        opacity.unwrap_or(match self {
            Marker => 40,
            Fill | Focus | Pointer | Particles => 80,
            _ => 100,
        })
    }
    fn alpha(self, opacity: Option<u8>) -> u8 {
        ((self.percent(opacity) as u16 * 255 + 50) / 100) as u8
    }
}
impl Stroke {
    fn alpha(&self) -> u8 {
        self.tool.alpha(self.opacity)
    }
    fn ink(&self, mut draw: impl FnMut(Ink<'_>)) {
        if self.tool == Fill {
            draw(Ink::Tint);
            return;
        }
        let Some(&first) = self.points.first() else {
            return;
        };
        if self.tool == Dots {
            let spacing = self.thickness() * 2.5;
            let mut remaining = spacing;
            let mut count = 1;
            draw(Ink::Dot(first));
            for edge in self.points.windows(2) {
                let v = delta(edge[1], edge[0]);
                let length = dot(v, v).sqrt();
                while remaining <= length && length > 0. {
                    let t = remaining / length;
                    draw(Ink::Dot([edge[0][0] + v[0] * t, edge[0][1] + v[1] * t]));
                    remaining += spacing;
                    count += 1;
                    if count >= 4096 {
                        return;
                    }
                }
                remaining -= length;
            }
        } else if self.points.iter().all(|&p| p == first) {
            draw(Ink::Dot(first));
        } else {
            draw(Ink::Path(&self.points));
        }
    }
}

fn svg(image: &[Stroke]) -> String {
    use std::fmt::Write;
    let mut out =
        String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1920 1080">"#);
    for s in image {
        let alpha = s.alpha() as f32 / 255.;
        let color = s.color;
        let width = s.thickness();
        let _ = write!(out, r#"<g opacity="{alpha:.4}">"#);
        s.ink(|ink| match ink {
            Ink::Tint=>{let _=write!(out,r##"<rect width="1920" height="1080" fill="#{color:06x}"/>"##);},
            Ink::Dot([x,y])=>{let _=write!(out,r##"<circle cx="{x}" cy="{y}" r="{}" fill="#{color:06x}"/>"##,width/2.);},
            Ink::Path(path)=>{
                let _=write!(out,r##"<polyline fill="none" stroke="#{color:06x}" stroke-width="{width}" points=""##);
                for [x,y] in path {let _=write!(out,"{x},{y} ");}
                out.push_str("\"/>");
            }
        });
        out.push_str("</g>");
    }
    out.push_str("</svg>");
    out
}

pub use view::paint;
