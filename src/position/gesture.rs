//! A gesture always measures from the initial pointer and layer boxes. Do not
//! use the rounded last preview as input to the next event.
use super::{H, Rect, W, enclosing, mapped};
use super::{angle::Twist, canvas::Positions};
use crate::{Desk, Editor, V, string};
use gpui::{
    Context, CursorStyle, Div, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Window, prelude::*,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grip {
    Move,
    NW,
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
}

impl Grip {
    pub(super) const ALL: [Self; 8] = [
        Self::NW,
        Self::N,
        Self::NE,
        Self::E,
        Self::SE,
        Self::S,
        Self::SW,
        Self::W,
    ];

    fn axes(self) -> [f32; 2] {
        match self {
            Self::Move => [0., 0.],
            Self::NW => [-1., -1.],
            Self::N => [0., -1.],
            Self::NE => [1., -1.],
            Self::E => [1., 0.],
            Self::SE => [1., 1.],
            Self::S => [0., 1.],
            Self::SW => [-1., 1.],
            Self::W => [-1., 0.],
        }
    }
    pub(super) fn cursor(self) -> CursorStyle {
        match self {
            Self::Move => CursorStyle::OpenHand,
            Self::N | Self::S => CursorStyle::ResizeUpDown,
            Self::W | Self::E => CursorStyle::ResizeLeftRight,
            Self::NW | Self::SE => CursorStyle::ResizeUpLeftDownRight,
            Self::NE | Self::SW => CursorStyle::ResizeUpRightDownLeft,
        }
    }

    // Keep hit areas usable at small zooms. Small boxes get outside grips so
    // their center is still available for move and double-click.
    pub(super) fn position(self, rect: Rect, scale: f32) -> [f32; 2] {
        let side = self.axes();
        std::array::from_fn(|i| {
            let span = rect[i + 2];
            let half = GRIP / 2.;
            let radius = if span < 3. * GRIP + 6. {
                span / 2. + half
            } else {
                span / 2. - half
            };
            (rect[i] + span / 2. - half + side[i] * radius)
                .clamp(0., (LIMIT[i] * scale - GRIP).max(0.))
        })
    }
}
pub(super) const GRIP: f32 = 13.;
const LIMIT: [f32; 2] = [W, H];
const MIN: [f32; 2] = [32., 24.];

// Imported CSS transforms have their own coordinate systems. The editor
// changes source bounds only. Do not shear transformed items in groups, or
// offer guides suggesting their untransformed edges are visible.
fn transformed(item: &V) -> bool {
    string(&item["style"])
        .split(';')
        .filter_map(|entry| entry.split_once(':'))
        .any(|(k, v)| {
            let key = k.trim();
            (key.eq_ignore_ascii_case("rotate") || key.eq_ignore_ascii_case("transform"))
                && !matches!(v.trim(), "" | "none" | "0" | "0deg" | "rotate(0deg)")
        })
}

#[derive(Clone, Debug)]
pub(crate) struct Drag {
    origin: [f32; 2],
    last: [f32; 2],
    bounds: Rect,
    scale: f32,
    grip: Grip,
    rects: Vec<(usize, Rect)>,
    targets: [Vec<f32>; 2],
    transformed: bool,
    turn: Option<crate::rotation::Rotation>,
    pub(super) guides: [Option<f32>; 2],
    before: Option<Positions>,
    twist: Option<Twist>,
    pub(super) toggle_on_click: Option<usize>,
}

impl Drag {
    fn new(origin: [f32; 2], scale: f32, grip: Grip, rects: Vec<(usize, Rect)>) -> Option<Self> {
        let bounds = enclosing(rects.iter().map(|(_, r)| *r))?;
        if !scale.is_finite()
            || scale <= 0.
            || !bounds.iter().all(|v| v.is_finite())
            || bounds[2] <= 0.
            || bounds[3] <= 0.
        {
            return None;
        }
        Some(Self {
            origin,
            last: origin,
            bounds,
            scale,
            grip,
            rects,
            targets: LIMIT.map(|end| vec![0., end / 2., end]),
            transformed: false,
            turn: None,
            guides: [None; 2],
            before: None,
            twist: None,
            toggle_on_click: None,
        })
    }

    fn collect(&mut self, e: &Editor, items: &V) {
        let changed = |id: usize| {
            e.position
                .turns
                .get(&id)
                .map_or_else(|| transformed(&items[id]), |turn| turn.visible().is_some())
        };
        self.transformed = self.rects.iter().any(|(id, _)| changed(*id));
        if self.transformed {
            self.turn = e.selection_turn();
            return;
        }
        let dir = self.grip.axes();
        for l in e.cue.layers.iter() {
            if self
                .rects
                .binary_search_by_key(&l.item, |(id, _)| *id)
                .is_ok()
                || changed(l.item)
            {
                continue;
            }
            let rect = e.position.moved.get(&l.item).copied().unwrap_or(l.bounds);
            for i in 0..2 {
                self.targets[i].extend([
                    rect[i],
                    rect[i] + rect[i + 2] / 2.,
                    rect[i] + rect[i + 2],
                ]);
            }
        }
        for i in 0..2 {
            if dir[i] != 0. {
                let fixed = self.bounds[i] + if dir[i] > 0. { 0. } else { self.bounds[i + 2] };
                // Equal opposite margins while resizing.
                self.targets[i].push(LIMIT[i] - fixed);
            }
            let values = &mut self.targets[i];
            values.retain(|x| (0. ..=LIMIT[i]).contains(x));
            values.sort_unstable_by(f32::total_cmp);
            values.dedup();
        }
    }

    // Sorted once on mouse-down. Check just the two neighbors of each moving
    // edge instead of scanning every other layer at pointer frequency.
    fn snap(&self, i: usize, edge: f32, capacity: f32) -> Option<(f32, f32)> {
        let guides = &self.targets[i];
        let ix = guides.partition_point(|v| *v < edge);
        let mut best = None;
        for &target in &guides[ix.saturating_sub(1)..(ix + 1).min(guides.len())] {
            let delta = target - edge;
            let pixels = if self.rects.len() > 1 {
                4.
            } else if target == LIMIT[i] / 2. {
                12.
            } else {
                8.
            };
            if delta.abs() < (pixels / self.scale).min(capacity)
                && best.is_none_or(|(prev, _): (f32, f32)| delta.abs() < prev.abs())
            {
                best = Some((delta, target));
            }
        }
        best
    }

    fn apply(&mut self, pointer: [f32; 2], mods: Modifiers) -> Rect {
        // The handles of a single rotated selection track the visible
        // outer bounds. Compute its proportional change in that frame, then
        // return to the original authoring coordinates, including px pivots.
        if let Some(turn) = self.turn {
            let visible = turn.bounds(self.bounds, 1.);
            let target = self.apply_to(visible, pointer, mods);
            if visible == target {
                return self.bounds;
            }
            if self.grip == Grip::Move {
                let [x, y, w, h] = self.bounds;
                return [
                    (x + (target[0] - visible[0])).clamp(-W, 2. * W),
                    (y + (target[1] - visible[1])).clamp(-H, 2. * H),
                    w,
                    h,
                ];
            }
            let ratio = target[2] / visible[2];
            let mut source = [0., 0., self.bounds[2] * ratio, self.bounds[3] * ratio];
            let [x, y, ..] = turn.bounds(source, 1.);
            source[0] = target[0] - x;
            source[1] = target[1] - y;
            // An extreme imported pivot can put the source box far beyond
            // the slide even when the rotated result is entirely on-screen.
            // Never commit coordinates the show reader would silently clamp.
            if (0..2).any(|axis| {
                !(-LIMIT[axis]..=2. * LIMIT[axis]).contains(&source[axis])
                    || !(1.0..=2. * LIMIT[axis]).contains(&source[axis + 2])
            }) {
                return self.bounds;
            }
            return source;
        }
        self.apply_to(self.bounds, pointer, mods)
    }

    fn apply_to(&mut self, mut rect: Rect, pointer: [f32; 2], mods: Modifiers) -> Rect {
        self.guides = [None; 2];
        let delta = [
            (pointer[0] - self.origin[0]) / self.scale,
            (pointer[1] - self.origin[1]) / self.scale,
        ];
        let mirror = mods.control || mods.platform;
        let smart = !mods.shift && !mods.alt && !mirror && !self.transformed;
        if self.grip == Grip::Move {
            for i in 0..2 {
                if delta[i] == 0. {
                    continue;
                }
                let size = rect[i + 2];
                let range = LIMIT[i] - size;
                // For originally clipped imports, permit moving back into
                // view without jumping on an untouched axis.
                let low = range.min(0.).min(rect[i]);
                let high = range.max(0.).max(rect[i]);
                let grid = if mods.shift && !mods.alt { 20. } else { 1. };
                let pos = ((rect[i] + delta[i]) / grid).round() * grid;
                rect[i] = pos.clamp(low, high);
                if smart {
                    let best = [0., size / 2., size]
                        .into_iter()
                        .filter_map(|offset| self.snap(i, rect[i] + offset, (high - low) / 3.))
                        .filter(|(d, _)| (low..=high).contains(&(rect[i] + d)))
                        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
                    if let Some((offset, target)) = best {
                        rect[i] += offset;
                        self.guides[i] = Some(target);
                    }
                }
            }
            return rect;
        }

        let direction = self.grip.axes();
        let mut size = [rect[2], rect[3]];
        let mut lower = MIN;
        let mut upper = LIMIT;
        let mut pivot = [0.; 2];
        for i in 0..2 {
            let old = size[i];
            let dir = direction[i];
            let center = rect[i] + old / 2.;
            pivot[i] = if mirror || dir == 0. {
                0.5
            } else if dir < 0. {
                1.
            } else {
                0.
            };
            lower[i] = MIN[i].min(old);
            upper[i] = old.max(if pivot[i] == 0.5 {
                2. * center.min(LIMIT[i] - center)
            } else if dir < 0. {
                rect[i] + old
            } else {
                LIMIT[i] - rect[i]
            });
            if dir == 0. || delta[i] == 0. {
                continue;
            }
            let requested = old + dir * delta[i] * if mirror { 2. } else { 1. };
            size[i] = requested.round().clamp(lower[i], upper[i]);
            if smart {
                let fixed = rect[i] + old * pivot[i];
                if let Some((offset, target)) = self.snap(i, fixed + dir * size[i], f32::MAX) {
                    let aligned = size[i] + dir * offset;
                    if (lower[i]..=upper[i]).contains(&aligned) {
                        size[i] = aligned;
                        self.guides[i] = Some(target);
                    }
                }
            }
        }
        if mods.shift || self.transformed {
            // A side handle changes the secondary dimension about its center.
            // A corner keeps its diagonally opposite vertex fixed.
            let dx = delta[0].abs() * direction[0].abs();
            let dy = delta[1].abs() * direction[1].abs();
            let dominant = usize::from(dy > dx || direction[0] == 0.);
            let min = (lower[0] / rect[2]).max(lower[1] / rect[3]);
            let max = (upper[0] / rect[2]).min(upper[1] / rect[3]);
            let ratio = (size[dominant] / rect[dominant + 2]).clamp(min, max);
            size = [rect[2] * ratio, rect[3] * ratio];
        }
        for i in 0..2 {
            rect[i] += pivot[i] * (rect[i + 2] - size[i]);
            rect[i + 2] = size[i];
        }
        rect
    }
}

impl Editor {
    fn preview_drag(&mut self, pointer: [f32; 2], mods: Modifiers) {
        let Some(drag) = &mut self.drag else { return };
        drag.last = pointer;
        let [x, y] = drag.origin;
        if drag.before.is_none() && (pointer[0] - x).hypot(pointer[1] - y) < 3. {
            return;
        }
        drag.toggle_on_click = None;
        if let Some(twist) = &drag.twist {
            drag.before.get_or_insert_with(|| self.position.snapshot());
            twist.update(&mut self.position, pointer, mods);
            return;
        }
        let bounds = drag.apply(pointer, mods);
        if bounds == drag.bounds && drag.before.is_none() {
            return;
        }
        let previous = drag.before.get_or_insert_with(|| self.position.snapshot());
        for &(id, r) in &drag.rects {
            if bounds == drag.bounds {
                if let Some(old) = previous.moved.get(&id) {
                    self.position.moved.insert(id, *old);
                } else {
                    self.position.moved.remove(&id);
                }
            } else {
                self.position
                    .moved
                    .insert(id, mapped(r, drag.bounds, bounds));
            }
        }
    }

    pub(super) fn finish_gesture(&mut self, cancel: bool) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        if let Some(before) = drag.before {
            if cancel {
                self.position.replace(before);
            } else if self.position.moved != before.moved || self.position.turns != before.turns {
                self.position.record(before);
            }
        }
        true
    }
}

impl Desk {
    pub(super) fn start_turn(&mut self, ev: &MouseDownEvent, scale: f32, twist: Twist) {
        self.start_gesture(ev, scale, Grip::Move, None);
        if let Some(d) = &mut self.editor.drag {
            d.twist = Some(twist)
        }
    }

    pub(super) fn start_gesture(
        &mut self,
        ev: &MouseDownEvent,
        scale: f32,
        grip: Grip,
        toggle: Option<usize>,
    ) {
        let pointer = [ev.position.x.into(), ev.position.y.into()];
        let Some(mut drag) = Drag::new(pointer, scale, grip, self.editor.group_rects()) else {
            return;
        };
        drag.collect(
            &self.editor,
            &self.show().data["slides"][&self.editor.cue.id]["items"],
        );
        drag.toggle_on_click = toggle;
        self.editor.drag = Some(drag);
    }

    pub(crate) fn track_canvas(&self, root: Div, cx: &Context<Self>) -> Div {
        let end = || {
            cx.listener(|d, e: &MouseUpEvent, w: &mut Window, cx| {
                let Some(drag) = &d.editor.drag else { return };
                let pointer = [e.position.x.into(), e.position.y.into()];
                if pointer != drag.last {
                    d.editor.preview_drag(pointer, e.modifiers);
                }
                let toggle = d.editor.drag.as_ref().and_then(|drag| drag.toggle_on_click);
                d.editor.finish_gesture(false);
                if let Some(id) = toggle {
                    if let Err(err) = d.pick_item(id, true, w, cx) {
                        d.status = err.to_string();
                    }
                    if d.editor.position.hidden {
                        d.clear_canvas(w);
                    }
                }
                cx.notify();
            })
        };
        root.on_mouse_move(cx.listener(|d, e: &MouseMoveEvent, _, cx| {
            if d.editor.drag.is_none() {
                return;
            }
            if e.pressed_button != Some(MouseButton::Left) || d.page != "Edit" {
                d.editor.finish_gesture(true);
            } else {
                d.editor
                    .preview_drag([e.position.x.into(), e.position.y.into()], e.modifiers);
            }
            cx.notify();
        }))
        .on_mouse_up(MouseButton::Left, end())
        .on_mouse_up_out(MouseButton::Left, end())
    }
}

#[cfg(test)]
mod tests;
