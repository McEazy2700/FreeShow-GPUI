//! The angle belongs to the same private draft as position and size.
//! Never replace an unsupported CSS transform or touch a locked sibling.
use super::{Group, Rect};
use crate::{Cmd, Desk, Layer, V, rotation::Rotation, show::css, string};
use anyhow::{Result, ensure};
use gpui::{
    Context, CursorStyle, Div, Modifiers, MouseButton, MouseDownEvent, Window, canvas, div,
    prelude::*, px, rgb,
};
use gpui_component::input::Input;
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Debug)]
struct Target {
    id: usize,
    original: Rotation,
    current: Rotation,
}

fn editable(item: &V, l: &Layer) -> Option<Rotation> {
    if !item.is_object()
        || !super::writable(item)
        || !item["style"].is_null() && !item["style"].is_string()
        || !(l.editable || l.panel.is_some() || l.image.is_some())
        || !matches!(string(&item["type"]), "" | "text" | "media" | "shape")
    {
        return None;
    }
    let style = string(&item["style"]);
    let mut seen = [false; 3];
    for (key, _) in style.split(';').filter_map(|s| s.split_once(':')) {
        let key = key.trim();
        for (idx, name) in ["transform", "rotate", "transform-origin"]
            .iter()
            .enumerate()
        {
            if key.eq_ignore_ascii_case(name) {
                if key != *name || seen[idx] {
                    return None;
                }
                seen[idx] = true;
            }
        }
        if matches!(key, "scale" | "translate") {
            return None;
        }
    }
    Rotation::editable(style, l)
}

impl Group {
    pub(super) fn rotation_of(&self, l: &Layer) -> Option<Rotation> {
        self.turns.get(&l.item).map_or(l.rotation, |r| r.visible())
    }

    fn set_degrees(&mut self, t: Target, angle: f32) {
        let new = t.current.at(angle);
        if new.degrees() == t.original.at(t.original.degrees()).degrees() {
            self.turns.remove(&t.id);
        } else {
            self.turns.insert(t.id, new);
        }
    }

    pub(super) fn commit_turns(&self, items: &mut V) -> Result<()> {
        for &id in self.turns.keys() {
            let item = &items[id];
            ensure!(
                editable(item, &Layer::read(id, item)).is_some(),
                "Item rotation no longer editable"
            );
        }
        for (&id, r) in &self.turns {
            let style = &mut items[id]["style"];
            // Save a single upstream-compatible transform. If the author
            // also used CSS rotate, neutralize it to avoid applying it twice.
            if css(string(style), "rotate").is_some() {
                crate::formatting::css_set(style, "rotate", "none");
            }
            let v = if r.visible().is_none() {
                "rotate(0deg)".to_owned()
            } else {
                format!("rotate({:.2}deg)", r.degrees())
            };
            crate::formatting::css_set(style, "transform", &v);
        }
        Ok(())
    }
}

fn parse(input: &str) -> Result<f32> {
    let s = input.trim();
    let n = s
        .strip_suffix('°')
        .or_else(|| s.strip_suffix("deg"))
        .unwrap_or(s)
        .trim()
        .parse::<f32>()
        .unwrap_or(f32::NAN);
    ensure!(n.abs() <= 360000., "Enter an angle in degrees");
    Ok(n)
}

#[derive(Clone, Debug)]
pub(super) struct Twist {
    targets: Vec<Target>,
    center: [f32; 2],
    start: f32,
}
impl Twist {
    fn bearing([x, y]: [f32; 2], [cx, cy]: [f32; 2]) -> Option<f32> {
        ((x - cx).hypot(y - cy) >= 3.).then(|| (y - cy).atan2(x - cx).to_degrees())
    }
    pub(super) fn update(&self, group: &mut Group, point: [f32; 2], mods: Modifiers) {
        let Some(now) = Self::bearing(point, self.center) else {
            return;
        };
        let mut delta = now - self.start;
        let first = self.targets[0].current.degrees() + delta;
        let snap = (first / 90.).round() * 90. - first;
        if !mods.alt && snap.abs() < 5. {
            delta += snap
        }
        for &target in &self.targets {
            group.set_degrees(target, target.current.degrees() + delta)
        }
    }
}

impl Desk {
    fn turn_targets(&self) -> Result<Vec<Target>> {
        let e = &self.editor;
        ensure!(
            self.page == "Edit" && !e.position.hidden,
            "Select an item to rotate"
        );
        e.check_targets(self.show())?;
        let items = &self.show().data["slides"][&e.cue.id]["items"];
        let mut out = Vec::new();
        for l in e.cue.layers.iter().filter(|l| {
            if e.position.active() {
                e.position.ids.contains(&l.item)
            } else {
                l.item == e.style.item
            }
        }) {
            let original = editable(&items[l.item], l)
                .ok_or_else(|| anyhow::anyhow!("This selection cannot be rotated"))?;
            out.push(Target {
                id: l.item,
                original,
                current: e.position.turns.get(&l.item).copied().unwrap_or(original),
            });
        }
        ensure!(
            !out.is_empty() && out.len() == e.position.ids.len().max(1),
            "Select existing items to rotate"
        );
        Ok(out)
    }
    pub(super) fn turn_selection(
        &mut self,
        absolute: Option<f32>,
        delta: f32,
        repeat: bool,
    ) -> Result<()> {
        ensure!(self.editor.drag.is_none(), "Finish dragging first");
        let targets = self.turn_targets()?;
        let group = &mut self.editor.position;
        let requested = |t: Target| absolute.unwrap_or(t.current.degrees() + delta);
        if targets
            .iter()
            .any(|t| t.current.at(requested(*t)) != t.current)
        {
            group.checkpoint_key(repeat);
            for t in targets {
                group.set_degrees(t, requested(t))
            }
        }
        Ok(())
    }
    pub(crate) fn turn_command(
        &mut self,
        op: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let (absolute, delta) = match op {
            "turn-set" => (Some(parse(&crate::value(&self.editor.angle, cx))?), 0.),
            "turn-zero" => (Some(0.), 0.),
            "turn-ccw" => (None, -90.),
            "turn-cw" => (None, 90.),
            _ => anyhow::bail!("Unknown angle command"),
        };
        self.turn_selection(absolute, delta, false)?;
        if op == "turn-set" {
            self.editor.angle.update(cx, |f, cx| f.set_value("", w, cx));
            w.focus(&self.editor.canvas_focus);
        }
        self.status.clear();
        Ok(())
    }

    pub(crate) fn rotation_controls(&self, cx: &Context<Self>) -> Div {
        let Ok(targets) = self.turn_targets() else {
            return div();
        };
        let first = targets[0].current.degrees();
        let label = if targets.iter().any(|t| t.current.degrees() != first) {
            "Mixed".into()
        } else {
            let value = format!("{first:.2}");
            format!("{}°", value.trim_end_matches('0').trim_end_matches('.'))
        };
        let cmd = |label: &'static str, op: &'static str| {
            crate::ui::button(cx, "", label, Cmd::Position(op)).px_1()
        };
        crate::row()
            .gap_1()
            .flex_none()
            .h(px(30.))
            .child(div().text_size(px(12.)).child(label))
            .child(cmd("−90°", "turn-ccw"))
            .child(cmd("+90°", "turn-cw"))
            .child(
                div()
                    .w(px(84.))
                    .child(Input::new(&self.editor.angle).h(px(29.))),
            )
            .child(cmd("Set", "turn-set"))
            .child(cmd("0°", "turn-zero"))
    }

    pub(super) fn turn_handle(
        &self,
        view: Div,
        [x, y, width, height]: Rect,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        if self.turn_targets().is_err() {
            return view;
        }
        let center = [x + width * 0.5, y + height * 0.5];
        let size = 16.;
        let max_x = super::W * scale - size;
        let max_y = super::H * scale - size;
        if max_x <= 0. || max_y <= 0. {
            return view;
        }
        let left = (center[0] - size * 0.5).clamp(0., max_x);
        let top = if y >= 24. {
            y - 23.
        } else if y + height + 8. < max_y {
            y + height + 7.
        } else {
            y + 21.
        };
        let top = top.clamp(0., max_y);
        let pivot = Rc::new(Cell::new(None::<[f32; 2]>));
        let store = pivot.clone();
        view.child(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .size(px(size))
                .rounded_full()
                .bg(rgb(0xff9933))
                .border_1()
                .border_color(rgb(0xffffff))
                .cursor(CursorStyle::Crosshair)
                .child(
                    canvas(
                        move |bounds, _, _| {
                            let p = bounds.center();
                            store.set(Some([
                                f32::from(p.x) + center[0] - left - size * 0.5,
                                f32::from(p.y) + center[1] - top - size * 0.5,
                            ]));
                        },
                        |_, _, _, _| (),
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |d, ev: &MouseDownEvent, win, cx| {
                        cx.stop_propagation();
                        let Some(center) = pivot.get() else { return };
                        let Some(start) =
                            Twist::bearing([ev.position.x.into(), ev.position.y.into()], center)
                        else {
                            return;
                        };
                        d.editor.finish_gesture(true);
                        let Ok(targets) = d.turn_targets() else {
                            return;
                        };
                        win.focus(&d.editor.canvas_focus);
                        d.editor.position.discard_pending = false;
                        d.start_turn(
                            ev,
                            scale,
                            Twist {
                                targets,
                                center,
                                start,
                            },
                        );
                        cx.notify();
                    }),
                ),
        )
    }
}

impl crate::Editor {
    pub(crate) fn listen_angle(
        angle: &crate::Field,
        w: &mut Window,
        cx: &mut Context<Desk>,
    ) -> gpui::Subscription {
        use gpui_component::input::InputEvent;
        cx.subscribe_in(angle, w, |d, field, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && d.page == "Edit"
                && field.entity_id() == d.editor.angle.entity_id()
            {
                d.handle(Cmd::Position("turn-set"), w, cx);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{json, show::make_item};
    fn target(id: usize, v: &V) -> Target {
        let l = Layer::read(id, v);
        let original = editable(v, &l).unwrap();
        Target {
            id,
            original,
            current: original,
        }
    }
    #[test]
    fn typed_rotation_preserves_origin_extensions_and_rejects_invalid_angles() {
        for bad in ["NaN", "inf", "1e999", "10px", "1;opacity:0", "360001", ""] {
            assert!(parse(bad).is_err());
        }
        let mut item = make_item("Title");
        item["style"] =
            json!("rotate:15deg;transform:rotate(25deg);transform-origin:top left;extra:test;");
        item["custom"] = json!(["keep"]);
        let t = target(0, &item);
        assert_eq!(t.current.degrees(), 40.);
        let mut g = Group::default();
        g.set_degrees(t, parse(" -45.25° ").unwrap());
        let mut items = json!([item]);
        g.commit(&mut items).unwrap();
        let l = Layer::read(0, &items[0]);
        assert_eq!(l.rotation.unwrap().degrees(), 314.75);
        assert_eq!(items[0]["custom"], json!(["keep"]));
        let style = string(&items[0]["style"]);
        assert_eq!(css(style, "extra"), Some("test"));
        assert_eq!(css(style, "transform-origin"), Some("top left"));
        assert_eq!(css(style, "rotate"), Some("none"));
        assert_eq!(parse("12.5deg").unwrap(), 12.5);
    }

    #[test]
    fn pointer_turn_snaps_near_quadrants_and_alt_disables_snap() {
        let t = target(0, &make_item("Shape"));
        let mut g = Group::default();
        let pointer = Twist {
            targets: vec![t],
            center: [100., 100.],
            start: -90.,
        };
        pointer.update(&mut g, [220., 96.], Modifiers::default());
        assert_eq!(g.turns[&0].degrees(), 90.);
        pointer.update(
            &mut g,
            [220., 96.],
            Modifiers {
                alt: true,
                ..Default::default()
            },
        );
        assert!((g.turns[&0].degrees() - 88.09).abs() < 0.01);
        pointer.update(&mut g, [100., 100.], Modifiers::default());
        assert!((g.turns[&0].degrees() - 88.09).abs() < 0.01);
        pointer.update(&mut g, [100., 4.], Modifiers::default());
        assert!(!g.changed());
    }

    #[test]
    fn turns_and_sizes_undo_as_separate_draft_edits_and_guard_protected_items() {
        let mut items = json!([make_item("A"), make_item("B"), make_item("C")]);
        let mut g = Group::default();
        g.checkpoint();
        g.moved.insert(0, [10., 20., 640., 320.]);
        g.checkpoint();
        for id in [0, 2] {
            g.set_degrees(target(id, &items[id]), 90.);
        }
        assert!(g.restore(false));
        assert!(g.turns.is_empty() && !g.moved.is_empty());
        assert!(g.restore(true));
        assert_eq!(g.turns.len(), 2);
        items[2]["locked"] = json!(true);
        let original = items.clone();
        assert!(g.commit(&mut items).is_err());
        assert_eq!(items, original);
        items[2]["locked"] = json!(false);
        items[2]["style"] = json!("transform:scale(2) rotate(12deg)");
        let original = items.clone();
        assert!(g.commit(&mut items).is_err());
        assert_eq!(items, original);
        items[2]["style"] = json!("transform:rotate(12deg)");
        g.commit(&mut items).unwrap();
        assert_eq!(items[1], original[1]);
        for id in [0, 2] {
            assert_eq!(Layer::read(id, &items[id]).rotation.unwrap().degrees(), 90.);
        }
        assert_eq!(Layer::read(0, &items[0]).bounds, [10., 20., 640., 320.]);
    }

    impl Desk {
        pub(in crate::position) fn exercise_turn_controls(
            &mut self,
            w: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let id = self.editor.style.item;
            let original = self.show().data.clone();
            let key = |s: &str| gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse(s).unwrap(),
                is_held: false,
            };
            self.editor.angle.update(cx, |f, cx| {
                f.set_value("-40.5", w, cx);
                f.focus(w, cx)
            });
            assert!(!self.canvas_key(&key("alt-left"), w, cx));
            assert!(!self.editor.position.changed());
            self.handle(Cmd::Position("turn-set"), w, cx);
            assert_eq!(
                self.editor.position.turns.get(&id).map(|r| r.degrees()),
                Some(319.5),
                "{}",
                self.status
            );
            self.shortcut_key(&key("alt-right"), w, cx);
            assert_eq!(self.editor.position.turns[&id].degrees(), 320.5);
            self.shortcut_key(&key("ctrl-z"), w, cx);
            assert_eq!(self.editor.position.turns[&id].degrees(), 319.5);
            self.shortcut_key(&key("ctrl-y"), w, cx);
            assert_eq!(self.editor.position.turns[&id].degrees(), 320.5);
            let mut clone = self.show().clone();
            self.editor.commit(&mut clone, cx).unwrap();
            clone.compile().unwrap();
            let l = clone.cues[self.selection.cue]
                .layers
                .iter()
                .find(|l| l.item == id)
                .unwrap();
            assert_eq!(l.rotation.unwrap().degrees(), 320.5);
            assert_eq!(self.show().data, original);
            self.editor.position = Group::default();
        }
    }
}
