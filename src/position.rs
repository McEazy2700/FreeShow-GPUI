//! Slide editor geometry is expressed in design pixels regardless of the
//! operator's display scale. The editor owns its draft until Apply.
mod canvas;
mod layers;
pub(crate) use canvas::{protected_intact, remove, validate, writable};
pub(crate) use layers::Shelf;
#[cfg(test)]
mod exercise;
use crate::{Cmd, Cue, Desk, Editor, Layer, V, slide};
use gpui::{prelude::*, *};
use std::collections::{BTreeMap, BTreeSet};
const W: f32 = 1920.;
const H: f32 = 1080.;
#[derive(Clone)]
pub struct Drag {
    origin: [f32; 2],
    bounds: [f32; 4],
    scale: f32,
    resize: bool,
    started: bool,
    rects: Vec<(usize, Rect)>,
}
impl Drag {
    fn apply(&self, to: [f32; 2], snap: bool) -> [f32; 4] {
        let [x, y, w, h] = self.bounds;
        let dx = (to[0] - self.origin[0]) / self.scale;
        let dy = (to[1] - self.origin[1]) / self.scale;
        let grid = if snap { 20. } else { 1. };
        let round = |v: f32| (v / grid).round() * grid;
        if self.resize {
            [
                x,
                y,
                round(w + dx).clamp(32., (W - x).max(32.)),
                round(h + dy).clamp(24., (H - y).max(24.)),
            ]
        } else {
            [
                round(x + dx).clamp(0., (W - w).max(0.)),
                round(y + dy).clamp(0., (H - h).max(0.)),
                w,
                h,
            ]
        }
    }
}
type Rect = [f32; 4];

fn enclosing(rects: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    let mut iter = rects.into_iter();
    let [mut x, mut y, w, h] = iter.next()?;
    let (mut r, mut b) = (x + w, y + h);
    for [l, t, w, h] in iter {
        x = x.min(l);
        y = y.min(t);
        r = r.max(l + w);
        b = b.max(t + h);
    }
    Some([x, y, r - x, b - y])
}
fn mapped(rect: Rect, from: Rect, to: Rect) -> Rect {
    let [x, y, w, h] = rect;
    let sx = to[2] / from[2].max(1.);
    let sy = to[3] / from[3].max(1.);
    [
        to[0] + (x - from[0]) * sx,
        to[1] + (y - from[1]) * sy,
        (w * sx).max(1.),
        (h * sy).max(1.),
    ]
}

#[derive(Default)]
pub struct Group {
    history: canvas::History,
    hidden: bool,
    pub(crate) discard_pending: bool,
    pub(super) ids: BTreeSet<usize>,
    moved: BTreeMap<usize, Rect>,
}
impl Group {
    pub(super) fn clear_selection(&mut self) {
        self.ids.clear();
        self.hidden = false;
    }
    pub fn single(&self) -> Option<usize> {
        if self.ids.len() == 1 {
            self.ids.first().copied()
        } else {
            None
        }
    }
    pub fn active(&self) -> bool {
        !self.ids.is_empty()
    }
    pub fn changed(&self) -> bool {
        !self.moved.is_empty()
    }
    pub fn preview(&self, layers: &mut [Layer]) {
        for l in layers {
            if let Some(rect) = self.moved.get(&l.item) {
                l.bounds = *rect;
            }
        }
    }
    pub fn commit(&self, items: &mut V) -> anyhow::Result<()> {
        if self.moved.is_empty() {
            return Ok(());
        }
        for &i in self.moved.keys() {
            let item = &items[i];
            anyhow::ensure!(item.is_object(), "Item no longer exists");
            anyhow::ensure!(
                item["locked"] != true && item["readOnly"] != true,
                "This item is locked"
            );
            anyhow::ensure!(
                item["style"].is_string() || item["style"].is_null(),
                "Unsupported item style"
            );
        }
        for (&i, rect) in &self.moved {
            let style = &mut items[i]["style"];
            for (key, v) in ["left", "top", "width", "height"].into_iter().zip(rect) {
                crate::formatting::css_set(style, key, &format!("{v}px"));
            }
        }
        Ok(())
    }
    fn toggle(&mut self, primary: Option<usize>, id: usize) {
        if self.ids.is_empty() && !self.hidden {
            self.ids.extend(primary)
        }
        if !self.ids.insert(id) {
            self.ids.remove(&id);
        }
        self.hidden = self.ids.is_empty();
        if self.single().is_some() && self.single() == primary {
            self.ids.clear();
        }
    }
}

impl Editor {
    fn group_rects(&self) -> Vec<(usize, Rect)> {
        if !self.position.active() {
            return vec![(
                self.style.item,
                self.position
                    .moved
                    .get(&self.style.item)
                    .copied()
                    .unwrap_or(self.style.bounds),
            )];
        }
        self.cue
            .layers
            .iter()
            .filter(|l| self.position.ids.contains(&l.item))
            .map(|l| {
                let default = if self.style.item == l.item {
                    self.style.bounds
                } else {
                    l.bounds
                };
                (
                    l.item,
                    self.position.moved.get(&l.item).copied().unwrap_or(default),
                )
            })
            .collect()
    }
    pub fn group_bounds(&self) -> Rect {
        enclosing(self.group_rects().into_iter().map(|(_, r)| r)).unwrap_or(self.style.bounds)
    }
    pub fn position_reset(&mut self) {
        if self.position.changed() {
            self.position.checkpoint();
            self.position.moved.clear();
        }
        self.position.clear_selection();
        self.drag = None;
    }
    pub fn position_preset(&mut self, rect: Rect) {
        self.position.checkpoint();
        self.position.moved.insert(self.style.item, rect);
        self.position.hidden = false;
    }
}
impl Desk {
    fn pick_item(
        &mut self,
        id: usize,
        toggle: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<bool> {
        let c = &self.editor.cue;
        validate(self.show(), c)?;
        let items = &self.show().data["slides"][&c.id]["items"];
        anyhow::ensure!(
            items[id]["locked"] != true && items[id]["readOnly"] != true,
            "This item is locked"
        );
        let primary = c
            .layers
            .iter()
            .find(|l| {
                l.item == self.editor.style.item
                    && items[l.item]["locked"] != true
                    && items[l.item]["readOnly"] != true
            })
            .map(|l| l.item);
        if toggle {
            self.editor.position.toggle(primary, id);
            return Ok(false);
        }
        if self.editor.position.ids.contains(&id) {
            return Ok(true);
        }
        self.single_item(id, w, cx)?;
        Ok(true)
    }
    fn single_item(
        &mut self,
        id: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let c = &self.editor.cue;
        let layer = c.layers.iter().find(|l| l.item == id);
        if id == self.editor.style.item {
            self.editor.position.clear_selection();
        } else if let Some(layer) = layer {
            if crate::table::is_layer(layer) {
                self.execute(Cmd::Table(crate::table::Action::Select(id)), w, cx)?;
            } else if layer.editable && layer.image.is_none() {
                let n = c
                    .layers
                    .iter()
                    .filter(|l| l.editable && l.image.is_none())
                    .position(|l| l.item == id)
                    .unwrap();
                self.execute(Cmd::BoxAt(n), w, cx)?;
            } else {
                self.editor.position.ids = BTreeSet::from([id]);
            }
        }
        Ok(())
    }
    pub fn position_preview(
        &self,
        preview: &Cue,
        width: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let scale = width.max(1.) / W;
        let e = &self.editor;
        let [x, y, w, h] = e.group_bounds().map(|p| p * scale);
        let start = |target: Option<usize>| {
            cx.listener(move |d, ev: &MouseDownEvent, win, cx| {
                cx.stop_propagation();
                cx.notify();
                d.editor.drag = None;
                d.editor.position.discard_pending = false;
                let drag = if let Some(id) = target {
                    let toggle =
                        ev.modifiers.shift || ev.modifiers.control || ev.modifiers.platform;
                    if !toggle && ev.click_count == 2 {
                        match d.focus_layer_text(id, win, cx) {
                            Ok(true) => return,
                            Ok(false) => {}
                            Err(err) => {
                                d.clear_canvas(win);
                                d.status = err.to_string();
                                return;
                            }
                        }
                    }
                    match d.pick_item(id, toggle, win, cx) {
                        Ok(drag) => drag,
                        Err(err) => {
                            d.clear_canvas(win);
                            d.status = err.to_string();
                            return;
                        }
                    }
                } else {
                    true
                };
                if !drag && d.editor.position.hidden {
                    d.clear_canvas(win);
                    return;
                }
                if let Err(err) = d.editor.check_targets(d.show()) {
                    d.clear_canvas(win);
                    d.status = err.to_string();
                    return;
                }
                win.focus(&d.editor.canvas_focus);
                if d.layer_shelf.open
                    && let Some(id) = target
                {
                    d.layer_reveal(id);
                }
                d.editor.position.hidden = false;
                if !drag {
                    return;
                }
                let rects = d.editor.group_rects();
                let Some(bounds) = enclosing(rects.iter().map(|(_, r)| *r)) else {
                    return;
                };
                d.editor.drag = Some(Drag {
                    origin: [ev.position.x.into(), ev.position.y.into()],
                    bounds,
                    scale,
                    resize: target.is_none(),
                    started: false,
                    rects,
                });
            })
        };
        let mut view = slide(Some(preview), width, false, false, &self.fonts)
            .track_focus(&e.canvas_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|d, _, win, cx| {
                    d.clear_canvas(win);
                    cx.notify();
                }),
            );
        for l in preview.layers.iter() {
            let [a, b, w, h] = l.bounds.map(|p| p * scale);
            let phantom = l.item == e.style.item && !e.cue.layers.iter().any(|i| i.item == l.item);
            if phantom && !e.cue.layers.is_empty() && l.text.is_empty() {
                continue;
            }
            view = view.child(
                div()
                    .absolute()
                    .left(px(a))
                    .top(px(b))
                    .w(px(w))
                    .h(px(h))
                    .when(e.position.ids.contains(&l.item), |v| {
                        v.border_1().border_color(rgb(0x50d5ff))
                    })
                    .cursor(CursorStyle::OpenHand)
                    .on_mouse_down(MouseButton::Left, start(Some(l.item))),
            );
        }
        view.when(!e.position.hidden, |view| {
            view.child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .border_1()
                    .border_color(rgb(0xf0008c))
                    .child(
                        div()
                            .absolute()
                            .size(px(13.))
                            .bottom_0()
                            .right_0()
                            .bg(rgb(0xf0008c))
                            .border_1()
                            .border_color(rgb(0xffffff))
                            .cursor(CursorStyle::ResizeUpLeftDownRight)
                            .on_mouse_down(MouseButton::Left, start(None)),
                    ),
            )
        })
        .on_mouse_move(cx.listener(move |d, ev: &MouseMoveEvent, _, cx| {
            if ev.pressed_button != Some(MouseButton::Left) {
                d.editor.drag = None;
                return;
            }
            let e = &mut d.editor;
            if let Some(drag) = &mut e.drag {
                let pointer = [f32::from(ev.position.x), f32::from(ev.position.y)];
                if !drag.started {
                    let [x, y] = drag.origin;
                    if (pointer[0] - x).hypot(pointer[1] - y) < 3. {
                        return;
                    }
                    e.position.checkpoint();
                    drag.started = true;
                }
                let mut bounds = drag.apply(pointer, ev.modifiers.shift);
                if drag.resize && ev.modifiers.alt {
                    let factor = (bounds[2] / drag.bounds[2]).min(bounds[3] / drag.bounds[3]);
                    bounds[2] = drag.bounds[2] * factor;
                    bounds[3] = drag.bounds[3] * factor;
                }
                for &(id, r) in &drag.rects {
                    let rect = mapped(r, drag.bounds, bounds);
                    e.position.moved.insert(id, rect);
                }
                cx.notify();
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|d, _, _, _| d.editor.drag = None),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|d, _, _, _| d.editor.drag = None),
        )
    }
}
// Coordinates are in the slide's design space. Multiple items align to the
// edges of their selection. A single item aligns to the slide itself.
fn arrange(rects: &mut [(usize, Rect)], op: &str) -> anyhow::Result<()> {
    let Some(bounds) = enclosing(rects.iter().map(|(_, r)| *r)) else {
        anyhow::bail!("Select an item")
    };
    let target = if rects.len() == 1 {
        [0., 0., W, H]
    } else {
        bounds
    };
    let axis = match op {
        "left" | "right" | "center-x" | "gap-x" => 0,
        "top" | "bottom" | "center-y" | "gap-y" => 1,
        _ => anyhow::bail!("Unknown position command"),
    };
    let extent = axis + 2;
    if matches!(op, "gap-x" | "gap-y") {
        anyhow::ensure!(rects.len() >= 3, "Select three or more items");
        rects.sort_by(|a, b| a.1[axis].total_cmp(&b.1[axis]));
        let occupied = rects.iter().map(|(_, r)| r[extent]).sum::<f32>();
        anyhow::ensure!(
            occupied <= target[extent],
            "Make more space between the outer edges first"
        );
        let gap = (target[extent] - occupied) / (rects.len() - 1) as f32;
        let mut pos = target[axis];
        for (_, r) in rects {
            r[axis] = pos;
            pos += gap + r[extent];
        }
    } else {
        let fraction = match op {
            "left" | "top" => 0.,
            "center-x" | "center-y" => 0.5,
            _ => 1.,
        };
        for (_, r) in rects {
            r[axis] = target[axis] + (target[extent] - r[extent]) * fraction;
        }
    }
    Ok(())
}
impl Editor {
    pub(super) fn align_items(&mut self, op: &str) -> anyhow::Result<()> {
        let mut rects = self.group_rects();
        arrange(&mut rects, op)?;
        self.position.checkpoint();
        self.position.moved.extend(rects);
        Ok(())
    }
}
impl Desk {
    pub(super) fn align_controls(&self, cx: &Context<Self>) -> Div {
        let cmd = |label: &'static str, op: &'static str| {
            crate::ui::button(cx, "", label, Cmd::Position(op)).px_1()
        };
        crate::col()
            .gap_1()
            .flex_none()
            .child(if self.editor.position.ids.len() > 1 {
                "Align to selection"
            } else {
                "Align to slide"
            })
            .child(
                crate::row()
                    .flex_wrap()
                    .child(cmd("Left", "left"))
                    .child(cmd("Center", "center-x"))
                    .child(cmd("Right", "right")),
            )
            .child(
                crate::row()
                    .flex_wrap()
                    .child(cmd("Top", "top"))
                    .child(cmd("Middle", "center-y"))
                    .child(cmd("Bottom", "bottom")),
            )
            .when(self.editor.position.ids.len() >= 3, |v| {
                v.child("Equal spacing").child(
                    crate::row()
                        .flex_wrap()
                        .child(cmd("Horizontal", "gap-x"))
                        .child(cmd("Vertical", "gap-y")),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Drag, Group, Layer, enclosing, mapped};
    use crate::json;
    #[test]
    fn snap_to_slide_and_distribute_different_widths() {
        let mut line = [
            (2, [700., 420., 100., 50.]),
            (0, [0., 200., 200., 100.]),
            (1, [330., 100., 50., 80.]),
        ];
        super::arrange(&mut line, "gap-x").unwrap();
        assert_eq!(line[0].0, 0);
        assert_eq!(line[1].1[0], 425.);
        assert_eq!(line[2].1[0], 700.);
        super::arrange(&mut line, "bottom").unwrap();
        assert_eq!(line[0].1[1], 370.);
        assert_eq!(line[1].1[1], 390.);
        super::arrange(&mut line[0..1], "center-x").unwrap();
        assert_eq!(line[0].1[0], 860.);
        assert!(super::arrange(&mut line[0..1], "gap-y").is_err());
    }
    #[test]
    fn grouped_items_move_and_resize_proportionally() {
        let a = [60., 150., 400., 320.];
        let b = [510., 130., 300., 400.];
        let all = enclosing([a, b]).unwrap();
        assert_eq!(all, [60., 130., 750., 400.]);
        assert_eq!(
            mapped(a, all, [100., 100., 1500., 800.]),
            [100., 140., 800., 640.]
        );
        assert_eq!(
            mapped(b, all, [100., 100., 1500., 800.]),
            [1000., 100., 600., 800.]
        );
        assert_eq!(
            mapped(a, all, [80., 140., 750., 400.]),
            [80., 160., 400., 320.]
        );
    }
    #[test]
    fn multiple_selection_includes_primary_and_retains_image_data() {
        let mut g = Group::default();
        g.toggle(Some(0), 1);
        assert_eq!(g.ids.len(), 2);
        g.toggle(Some(0), 0);
        assert_eq!(g.single(), Some(1));
        let mut data = json!([{"type":"text","lines":[{"text":[{"value":"Sample"}]}]}, {"type":"media","style":"opacity:0.7;width:50%;","src":"art.png","locked":true}]);
        let old = data.clone();
        let r = [225., 10., 300., 400.];
        g.moved.insert(0, r);
        g.moved.insert(1, r);
        assert!(g.commit(&mut data).is_err());
        assert_eq!(data, old);
        data[1]["locked"] = json!(false);
        g.commit(&mut data).unwrap();
        assert_eq!(data[0]["lines"], old[0]["lines"]);
        assert_eq!(data[1]["src"], "art.png");
        assert!(data[1]["style"].as_str().unwrap().contains("opacity:0.7;"));
        assert_eq!(Layer::read(1, &data[1]).bounds, r);
    }
    #[test]
    fn scales_snaps_and_constrains_drafts() {
        let mut d = Drag {
            origin: [150., 85.],
            bounds: [100., 100., 560., 200.],
            scale: 0.25,
            resize: false,
            started: false,
            rects: vec![],
        };
        assert_eq!(d.apply([165., 87.], false), [160., 108., 560., 200.]);
        assert_eq!(d.apply([165., 87.], true), [160., 100., 560., 200.]);
        assert_eq!(d.apply([-100., 999.], false), [0., 880., 560., 200.]);
        d.resize = true;
        assert_eq!(d.apply([999., 999.], false), [100., 100., 1820., 980.]);
        assert_eq!(d.apply([-999., -999.], false), [100., 100., 32., 24.]);
    }
}
