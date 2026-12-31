//! Slide editor geometry is expressed in design pixels regardless of the
//! operator's display scale. The editor owns its draft until Apply.
use crate::{Cue, Desk, slide};
use gpui::{prelude::*, *};
const W: f32 = 1920.;
const H: f32 = 1080.;
#[derive(Clone, Copy)]
pub struct Drag {
    origin: [f32; 2],
    bounds: [f32; 4],
    scale: f32,
    resize: bool,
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
impl Desk {
    pub fn position_preview(
        &self,
        preview: &Cue,
        width: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let scale = width / W;
        let [x, y, w, h] = self.editor.style.bounds.map(|p| p * scale);
        let start = |resize| {
            cx.listener(move |d, ev: &MouseDownEvent, win, cx| {
                win.focus(&d.focus);
                d.editor.drag = Some(Drag {
                    origin: [ev.position.x.into(), ev.position.y.into()],
                    bounds: d.editor.style.bounds,
                    scale,
                    resize,
                });
                cx.stop_propagation();
            })
        };
        let border = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .h(px(h))
            .border_1()
            .border_color(rgb(0xf0008c))
            .cursor(CursorStyle::OpenHand)
            .on_mouse_down(MouseButton::Left, start(false))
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
                    .on_mouse_down(MouseButton::Left, start(true)),
            );
        slide(Some(preview), width, false, false, &self.fonts)
            .child(border)
            .on_mouse_move(cx.listener(move |d, ev: &MouseMoveEvent, _, cx| {
                if let Some(drag) = d.editor.drag {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        d.editor.drag = None;
                        return;
                    }
                    let bounds = drag.apply(
                        [ev.position.x.into(), ev.position.y.into()],
                        ev.modifiers.shift,
                    );
                    if bounds != d.editor.style.bounds {
                        d.editor.style.bounds = bounds;
                        d.editor.styled = true;
                        cx.notify();
                    }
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
#[cfg(test)]
mod tests {
    use super::Drag;
    #[test]
    fn scales_snaps_and_constrains_drafts() {
        let mut d = Drag {
            origin: [150., 85.],
            bounds: [100., 100., 560., 200.],
            scale: 0.25,
            resize: false,
        };
        assert_eq!(d.apply([165., 87.], false), [160., 108., 560., 200.]);
        assert_eq!(d.apply([165., 87.], true), [160., 100., 560., 200.]);
        assert_eq!(d.apply([-100., 999.], false), [0., 880., 560., 200.]);
        d.resize = true;
        assert_eq!(d.apply([999., 999.], false), [100., 100., 1820., 980.]);
        assert_eq!(d.apply([-999., -999.], false), [100., 100., 32., 24.]);
    }
}
