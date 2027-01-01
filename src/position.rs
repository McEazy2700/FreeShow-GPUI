//! Slide editor geometry is expressed in design pixels regardless of the
//! operator's display scale. The editor owns its draft until Apply.
mod angle;
mod canvas;
mod gesture;
pub(crate) use gesture::Drag;
use gesture::{GRIP, Grip};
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
    turns: BTreeMap<usize, crate::rotation::Rotation>,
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
        !self.moved.is_empty() || !self.turns.is_empty()
    }
    pub fn preview(&self, layers: &mut [Layer]) {
        for l in layers {
            l.rotation = self.rotation_of(l);
            if let Some(rect) = self.moved.get(&l.item) {
                l.bounds = *rect;
            }
        }
    }
    pub fn commit(&self, items: &mut V) -> anyhow::Result<()> {
        if !self.changed() {
            return Ok(());
        }
        for &i in self.moved.keys().chain(self.turns.keys()) {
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
        self.commit_turns(items)?;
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

// GPUI child hit boxes are rectangular. Remember the painted center of
// this particular rotated layer, then reject empty corners before stopping
// propagation. An item underneath a tilted box is still clickable.
#[derive(Clone)]
struct Hit {
    turn: crate::rotation::Rotation,
    center: std::rc::Rc<std::cell::Cell<Option<Point<Pixels>>>>,
    size: [f32; 2],
}
impl Hit {
    fn measure(self, view: Div) -> Div {
        view.child(
            canvas(
                move |bounds, _, _| self.center.set(Some(bounds.center())),
                |_, _, _, _| (),
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }
    fn contains(&self, p: Point<Pixels>) -> bool {
        self.center.get().is_some_and(|center| {
            let d = p - center;
            self.turn.contains([d.x.into(), d.y.into()], self.size)
        })
    }
}

impl Editor {
    fn selection_turn(&self) -> Option<crate::rotation::Rotation> {
        if !self.position.active() {
            return self.position.rotation_of(&self.style);
        }
        let single = self.position.single()?;
        self.position
            .rotation_of(self.cue.layers.iter().find(|l| l.item == single)?)
    }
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
        self.finish_gesture(false);
        if self.position.changed() {
            self.position.checkpoint();
            self.position.moved.clear();
            self.position.turns.clear();
        }
        self.position.clear_selection();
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
        let box_rect = e.group_bounds().map(|p| p * scale);
        let [x, y, w, h] = e
            .selection_turn()
            .map_or(box_rect, |turn| turn.bounds(box_rect, scale));
        let start = |target: Option<usize>, grip: Grip, hit: Option<Hit>| {
            cx.listener(move |d, ev: &MouseDownEvent, win, cx| {
                if let Some(hit) = &hit
                    && !hit.contains(ev.position)
                {
                    return;
                }
                cx.stop_propagation();
                cx.notify();
                d.editor.finish_gesture(true);
                d.editor.position.discard_pending = false;
                let mut on_click = None;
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
                    let selected = if d.editor.position.active() {
                        d.editor.position.ids.contains(&id)
                    } else {
                        !d.editor.position.hidden && d.editor.style.item == id
                    };
                    // Shift-click toggles a selected item. Delay that deselection
                    // until release so Shift-drag can move the group on a grid.
                    if selected
                        && ev.modifiers.shift
                        && !ev.modifiers.control
                        && !ev.modifiers.platform
                    {
                        on_click = Some(id);
                    }
                    match d.pick_item(id, toggle && on_click.is_none(), win, cx) {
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
                d.start_gesture(ev, scale, grip, on_click);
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
            let rect = l.bounds.map(|p| p * scale);
            let [a, b, w, h] = l.rotation.map_or(rect, |r| r.bounds(rect, scale));
            let hit = l.rotation.map(|turn| Hit {
                turn,
                size: [rect[2], rect[3]],
                center: Default::default(),
            });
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
                    .when_some(hit.clone(), |v, h| h.measure(v))
                    .on_mouse_down(MouseButton::Left, start(Some(l.item), Grip::Move, hit)),
            );
        }
        if let Some(drag) = &e.drag {
            for (axis, guide) in drag.guides.iter().enumerate() {
                if let Some(pos) = guide {
                    let line = (*pos * scale - 1.)
                        .clamp(0., ((if axis == 0 { W } else { H }) * scale - 2.).max(0.));
                    let center = *pos == [W, H][axis] / 2.;
                    view = view.child(
                        div()
                            .absolute()
                            .bg(rgb(if center { 0x31e5ff } else { 0xffd45a }))
                            .when_else(
                                axis == 0,
                                |v| v.left(px(line)).top_0().h_full().w(px(2.)),
                                |v| v.top(px(line)).left_0().w_full().h(px(2.)),
                            ),
                    );
                }
            }
        }
        if !e.position.hidden {
            let editable = e.check_targets(self.show()).is_ok();
            view = view.child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .border_1()
                    .border_color(rgb(if editable { 0xf0008c } else { 0xe1b971 })),
            );
            if editable {
                view = self.turn_handle(view, [x, y, w, h], scale, cx);
                for grip in Grip::ALL {
                    let [a, b] = grip.position([x, y, w, h], scale);
                    view = view.child(
                        div()
                            .absolute()
                            .left(px(a))
                            .top(px(b))
                            .size(px(GRIP))
                            .bg(rgb(0xf0008c))
                            .border_1()
                            .border_color(rgb(0xffffff))
                            .cursor(grip.cursor())
                            .on_mouse_down(MouseButton::Left, start(None, grip, None)),
                    );
                }
            }
        }
        view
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
    use super::{Group, Layer, enclosing, mapped};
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
}
