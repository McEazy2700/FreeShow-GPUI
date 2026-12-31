//! Panel sizes belong to the operator profile. Constrain a temporary view to
//! the available space without overwriting the preferred size on small screens.
use crate::Desk;
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Sizes {
    left: Option<u16>,
    right: Option<u16>,
    tray: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    Left,
    Right,
    Tray,
}
#[derive(Clone, Copy)]
pub struct Drag {
    edge: Edge,
    delta: f32,
}

impl Sizes {
    pub fn layout(self, width: f32, height: f32) -> [f32; 3] {
        let normal = (width * 0.193).clamp(200., 310.).floor();
        let mut left = self.left.map_or(normal, f32::from).clamp(180., 480.);
        let mut right = self.right.map_or(normal, f32::from).clamp(200., 480.);
        let space = (width - 460.).max(380.);
        if left + right > space {
            let ratio = (space - 380.) / (left + right - 380.);
            left = 180. + ((left - 180.) * ratio).floor();
            right = space - left;
        }
        let tray = self
            .tray
            .map_or(212., f32::from)
            .clamp(155., (height - 340.).max(155.));
        [left, right, tray]
    }

    fn set(&mut self, edge: Edge, n: f32, w: f32, h: f32) {
        let [left, right, _] = self.layout(w, h);
        let n = n.round();
        match edge {
            Edge::Left => {
                self.left = Some(n.clamp(180., (w - right - 460.).clamp(180., 480.)) as u16)
            }
            Edge::Right => {
                self.right = Some(n.clamp(200., (w - left - 460.).clamp(200., 480.)) as u16)
            }
            Edge::Tray => self.tray = Some(n.clamp(155., (h - 340.).max(155.)) as u16),
        }
    }
}
impl Edge {
    fn offset(self, p: Point<Pixels>, view: Size<Pixels>) -> f32 {
        match self {
            Edge::Left => p.x.into(),
            Edge::Right => (view.width - p.x).into(),
            Edge::Tray => (view.height - p.y).into(),
        }
    }
}
impl Desk {
    pub fn pane_grip(&self, edge: Edge, n: f32, cx: &Context<Self>) -> Div {
        let grip = div().absolute().occlude().hover(|s| s.bg(rgba(0xf0008ca0)));
        let offset = px(n - 3.);
        let grip = match edge {
            Edge::Left => grip
                .left(offset)
                .top_0()
                .h_full()
                .w(px(6.))
                .cursor(CursorStyle::ResizeLeftRight),
            Edge::Right => grip
                .right(offset)
                .top_0()
                .h_full()
                .w(px(6.))
                .cursor(CursorStyle::ResizeLeftRight),
            Edge::Tray => grip
                .bottom(offset)
                .left_0()
                .w_full()
                .h(px(6.))
                .cursor(CursorStyle::ResizeUpDown),
        };
        grip.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |d, e: &MouseDownEvent, w, cx| {
                if e.click_count == 2 {
                    d.pane_drag = None;
                    match edge {
                        Edge::Left => d.prefs.panes.left = None,
                        Edge::Right => d.prefs.panes.right = None,
                        Edge::Tray => d.prefs.panes.tray = None,
                    }
                    d.persist_panes(cx);
                } else {
                    d.pane_drag = Some(Drag {
                        edge,
                        delta: n - edge.offset(e.position, w.viewport_size()),
                    });
                }
                cx.stop_propagation();
            }),
        )
    }
    fn persist_panes(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.prefs.save() {
            self.status = e.to_string();
        }
        cx.notify();
    }
    pub fn track_panes(&self, root: Div, cx: &Context<Self>) -> Div {
        let end = || {
            cx.listener(|d, _: &MouseUpEvent, _, cx| {
                if d.pane_drag.take().is_some() {
                    d.persist_panes(cx);
                }
            })
        };
        root.on_mouse_move(cx.listener(|d, e: &MouseMoveEvent, w, cx| {
            let Some(drag) = d.pane_drag else { return };
            if e.pressed_button != Some(MouseButton::Left) {
                d.pane_drag = None;
                d.persist_panes(cx);
                return;
            }
            let size = w.viewport_size();
            let old = d.prefs.panes;
            d.prefs.panes.set(
                drag.edge,
                drag.edge.offset(e.position, size) + drag.delta,
                size.width.into(),
                size.height.into(),
            );
            if old != d.prefs.panes {
                cx.notify();
            }
        }))
        .on_mouse_up(MouseButton::Left, end())
        .on_mouse_up_out(MouseButton::Left, end())
    }
}
#[cfg(test)]
mod tests {
    use super::{Edge, Sizes};
    #[test]
    fn keeps_operator_and_editor_usable_after_monitor_change() {
        let mut sizes = Sizes::default();
        assert_eq!(sizes.layout(1260., 760.), [243., 243., 212.]);
        for edge in [Edge::Left, Edge::Right, Edge::Tray] {
            sizes.set(edge, 5000., 2200., 1280.)
        }
        assert_eq!(sizes.layout(2200., 1280.), [480., 480., 940.]);
        for w in 900..1800 {
            let [left, right, tray] = sizes.layout(w as f32, 580.);
            assert!(left >= 180. && right >= 200. && left + right <= w as f32 - 460.);
            assert_eq!(tray, 240.);
        }
        assert_eq!(sizes.layout(2200., 1280.), [480., 480., 940.]);
        let old: crate::views::Preferences = serde_json::from_str(r#"{"mode":"lyrics"}"#).unwrap();
        assert_eq!(old.panes, Sizes::default());
    }
}
