//! FreeShow stores each cubic segment across two actions. The outgoing pin
//! is x2/y2 of the first and the incoming pin is x1/y1 of the second.
use super::{
    Button, Desk, Scope, Show, V, actions, at, json,
    panel::{button, label, strip},
    string, style,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{
    Bounds, Context, Div, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels, Point,
    canvas, div, fill, point, prelude::*, px, rgb, size,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{Arc, Weak},
};

#[derive(Clone, Debug)]
pub(super) struct Segment {
    from: usize,
    to: usize,
    pub(super) points: [f64; 4],
}

fn same_target(a: &V, b: &V) -> bool {
    let a = &a["data"];
    let b = &b["data"];
    a["key"] == b["key"]
        && (a["indexes"] == b["indexes"]
            || (a["indexes"].is_null() && b["indexes"] == json!([0]))
            || (b["indexes"].is_null() && a["indexes"] == json!([0])))
}

impl Segment {
    pub(super) fn new(rows: &[V], index: usize) -> Result<Self> {
        let start = rows
            .get(index)
            .filter(|v| v["type"] == "style")
            .context("Select a keyframe")?;
        ensure!(
            style::PROPERTIES.contains(&string(&start["data"]["key"])),
            "Unsupported keyframe"
        );
        let options = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r["type"] == "style" && same_target(start, r));
        let (from, to) = if let Some((next, _)) = options
            .clone()
            .filter(|(_, r)| at(r) > at(start))
            .min_by_key(|(_, r)| at(r))
        {
            (index, next)
        } else {
            let (prev, _) = options
                .filter(|(_, r)| at(r) < at(start))
                .max_by_key(|(_, r)| at(r))
                .context("Add another keyframe for these items and property")?;
            (prev, index)
        };
        let a = style::handles(&rows[from]);
        let b = style::handles(&rows[to]);
        Ok(Self {
            from,
            to,
            points: [a[2], a[3], b[0], b[1]],
        })
    }
    pub(super) fn apply(&self, rows: &mut [V]) -> Result<()> {
        for i in [self.from, self.to] {
            ensure!(
                rows.get(i)
                    .is_some_and(|r| r["type"] == "style"
                        && (r["easing"].is_null() || r["easing"].is_object())),
                "Unsupported easing data"
            );
        }
        let [x1, y1, x2, y2] = self.points;
        rows[self.from]["easing"]["x2"] = json!(x1);
        rows[self.from]["easing"]["y2"] = json!(y1);
        rows[self.to]["easing"]["x1"] = json!(x2);
        rows[self.to]["easing"]["y1"] = json!(y2);
        Ok(())
    }
    pub(super) fn set(&mut self, pin: usize, x: f64, y: f64) {
        if pin > 1 || !x.is_finite() || !y.is_finite() {
            return;
        }
        self.points[2 * pin] = x.clamp(0., 1.);
        self.points[2 * pin + 1] = y.clamp(-2., 2.);
    }
}

#[derive(Clone)]
pub(super) struct Draft {
    source: Weak<Show>,
    cue: usize,
    segment: Segment,
    pub(super) start: u64,
    end: u64,
    drag: Option<usize>,
}

impl Draft {
    pub(super) fn new(d: &Desk, index: usize) -> Result<Self> {
        ensure!(d.timeline.scope == Scope::Slide, "Select a slide timeline");
        let rows = actions(d.track());
        let segment = Segment::new(rows, index)?;
        Ok(Self {
            source: Arc::downgrade(&d.project().shows[d.selection.show]),
            cue: d.selection.cue,
            start: at(&rows[segment.from]),
            end: at(&rows[segment.to]),
            segment,
            drag: None,
        })
    }
    pub(super) fn current(&self, d: &Desk) -> bool {
        d.timeline.scope == Scope::Slide
            && self.cue == d.selection.cue
            && self
                .source
                .ptr_eq(&Arc::downgrade(&d.project().shows[d.selection.show]))
    }
    pub(super) fn preset(&mut self, linear: bool) {
        self.segment.points = if linear {
            [0.5; 4]
        } else {
            [0.42, 0., 0.58, 1.]
        };
    }
    pub(super) fn apply(&self, rows: &mut [V]) -> Result<()> {
        self.segment.apply(rows)
    }
    fn drag_to(&mut self, bounds: Bounds<Pixels>, at: Point<Pixels>) {
        let Some(pin) = self.drag else { return };
        let [w, h] = dims(bounds);
        let delta = at - bounds.origin;
        self.segment.set(
            pin,
            ((f32::from(delta.x) - MARGIN) / w) as f64,
            (2. - 4. * (f32::from(delta.y) - MARGIN) / h) as f64,
        );
    }
    pub(super) fn panel(&self, cx: &Context<Desk>) -> Div {
        let pts = self.segment.points;
        let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let hit = bounds.clone();
        let pressed = bounds.clone();
        // Canvas coordinates are measured after scrolling and display scale.
        let graph = div()
            .id("timeline-curve")
            .relative()
            .flex_none()
            .min_w_0()
            .h(px(GRAPH_HEIGHT))
            .w_full()
            .max_w(px(460.))
            .bg(crate::theme::chrome(0x191923))
            .cursor_crosshair()
            .child(
                canvas(
                    move |b, _, _| bounds.set(Some(b)),
                    move |b, _, win, _| {
                        let p = |x, y| position(b, x, y);
                        let start = p(0., 0.);
                        let end = p(1., 1.);
                        let out = p(pts[0], pts[1]);
                        let incoming = p(pts[2], pts[3]);
                        let mut grid = PathBuilder::stroke(px(1.));
                        for y in [-2., -1., 0., 1., 2.] {
                            grid.move_to(p(0., y));
                            grid.line_to(p(1., y));
                        }
                        if let Ok(path) = grid.build() {
                            win.paint_path(path, crate::theme::chrome(0x3d465d));
                        }
                        let mut pins = PathBuilder::stroke(px(1.5));
                        pins.move_to(start);
                        pins.line_to(out);
                        pins.move_to(end);
                        pins.line_to(incoming);
                        if let Ok(path) = pins.build() {
                            win.paint_path(path, crate::theme::chrome(0xbcbccc));
                        }
                        let mut curve = PathBuilder::stroke(px(2.5));
                        curve.move_to(start);
                        curve.cubic_bezier_to(end, out, incoming);
                        if let Ok(path) = curve.build() {
                            win.paint_path(path, crate::theme::chrome(0xff58b3));
                        }
                        for (pos, ink) in [(out, 0xffcf51), (incoming, 0x70ceff)] {
                            win.paint_quad(
                                fill(
                                    Bounds::new(
                                        pos - point(px(5.), px(5.)),
                                        size(px(10.), px(10.)),
                                    ),
                                    rgb(ink),
                                )
                                .corner_radii(px(5.)),
                            );
                        }
                    },
                )
                // A percentage height can resolve to zero in the vertically
                // scrolling timeline. Keep both layout and paint dimensions
                // definite without relying on a child to size its parent.
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(px(GRAPH_HEIGHT)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                    let Some(b) = pressed.get() else { return };
                    let Some(c) = d.timeline.curve.as_mut() else {
                        return;
                    };
                    let distance = |x, y| {
                        let delta = e.position - position(b, x, y);
                        f32::from(delta.x).hypot(f32::from(delta.y))
                    };
                    let [x, y, u, v] = c.segment.points;
                    let first = distance(x, y);
                    let second = distance(u, v);
                    // When the two linear handles coincide, each half of the
                    // graph can independently pull out the matching end.
                    c.drag = Some(if (first - second).abs() < 0.01 {
                        usize::from(e.position.x > b.center().x)
                    } else {
                        usize::from(second < first)
                    });
                    c.drag_to(b, e.position);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |d, e: &MouseMoveEvent, _, cx| {
                if let Some(c) = &mut d.timeline.curve
                    && c.drag.is_some()
                    && e.pressed_button == Some(MouseButton::Left)
                    && let Some(b) = hit.get()
                {
                    c.drag_to(b, e.position);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|d, _, _, _| {
                    if let Some(c) = &mut d.timeline.curve {
                        c.drag = None;
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|d, _, _, _| {
                    if let Some(c) = &mut d.timeline.curve {
                        c.drag = None;
                    }
                }),
            );
        crate::col()
            .gap_1()
            .flex_none()
            .child(label(format!(
                "Easing   {:.3} → {:.3} s   ·   Drag either handle",
                self.start as f64 / 1000.,
                self.end as f64 / 1000.
            )))
            .child(graph)
            .child(
                strip()
                    .child(
                        label(format!("Out {:.2}, {:.2}", pts[0], pts[1]))
                            .text_color(rgb(0xffcf51)),
                    )
                    .child(
                        label(format!("In {:.2}, {:.2}", pts[2], pts[3])).text_color(rgb(0x70ceff)),
                    ),
            )
            .child(
                strip()
                    .child(button(cx, "Linear", Button::Preset(true)))
                    .child(button(cx, "Ease", Button::Preset(false)))
                    .child(button(cx, "Apply curve", Button::SaveCurve))
                    .child(button(cx, "Cancel", Button::CloseCurve)),
            )
    }
}
const GRAPH_HEIGHT: f32 = 166.;
const MARGIN: f32 = 9.;
fn dims(b: Bounds<Pixels>) -> [f32; 2] {
    [b.size.width, b.size.height].map(|v| (f32::from(v) - 2. * MARGIN).max(1.))
}
fn position(b: Bounds<Pixels>, x: f64, y: f64) -> Point<Pixels> {
    let [w, h] = dims(b);
    b.origin
        + point(
            px(MARGIN + w * x as f32),
            px(MARGIN + h * (2. - y as f32) * 0.25),
        )
}
