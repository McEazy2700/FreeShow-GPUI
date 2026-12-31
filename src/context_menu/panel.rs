use super::*;
use crate::{
    col,
    locale::tr,
    row,
    theme::{self, chrome},
};
use gpui::{Div, FontWeight, div, prelude::*, px, svg};
use gpui_component::input::Input;

// Use logical window coordinates. Recalculate on every resize, including
// changes to the monitor scale and the active operator theme.
pub(super) fn frame(origin: [f32; 2], size: [f32; 2], wanted: [f32; 2]) -> [f32; 4] {
    fn axis(cursor: f32, available: f32, wanted: f32) -> (f32, f32) {
        let available = available.max(0.);
        let margin = 4f32.min(available / 4.);
        let extent = wanted.min(available - 2. * margin);
        let max = (available - margin - extent).max(margin);
        (cursor.clamp(margin, max), extent)
    }
    let (x, w) = axis(origin[0], size[0], wanted[0]);
    let (y, h) = axis(origin[1], size[1], wanted[1]);
    [x, y, w, h]
}

impl Desk {
    pub(crate) fn render_context(
        &self,
        root: Div,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let Some(popup) = self.popup.as_ref().filter(|p| p.valid(self)) else {
            return root;
        };
        let line = theme::size(31.).max(29.);
        let wanted = line * (popup.choices.0.len() + 1) as f32
            + 4.
            + if popup.rename.is_some() { 44. } else { 0. };
        let [x, y, w, h] = frame(
            [popup.position.x.into(), popup.position.y.into()],
            [width, height],
            [theme::size(274.).max(254.), wanted],
        );
        let mut menu = col()
            .absolute()
            .top(px(y))
            .left(px(x))
            .w(px(w))
            .h(px(h))
            .id("context-menu")
            .bg(chrome(0x2f3542))
            .text_color(chrome(0xf0f0ff))
            .rounded_md()
            .shadow_lg()
            .border_1()
            .border_color(chrome(0x536079))
            .overflow_y_scroll()
            .track_scroll(&popup.scroll)
            .occlude()
            .child(
                row()
                    .bg(chrome(0x242832))
                    .flex_none()
                    .px_3()
                    .h(px(line))
                    .text_color(chrome(0xbcbccc))
                    .font_weight(FontWeight::BOLD)
                    .child(
                        div()
                            .truncate()
                            .flex_1()
                            .min_w_0()
                            .child(popup.title.clone()),
                    ),
            );
        if let Some(input) = &popup.rename {
            menu = menu.child(row().flex_none().h(px(44.)).px_2().child(Input::new(input)));
        }
        for (i, &item) in popup.choices.0.iter().enumerate() {
            let destructive = matches!(item.action, Action::Remove | Action::Confirm);
            let icon = svg()
                .path(format!("icons/{}.svg", item.icon))
                .size(px(15.))
                .flex_none()
                .text_color(chrome(if destructive { 0xff54b0 } else { 0xbcbccc }));
            let action = item.action;
            let choice = row()
                .id(("context-command", i))
                .h(px(line))
                .flex_none()
                .px_3()
                .gap_3()
                .when(popup.cursor == Some(i), |v| v.bg(chrome(0x434e68)))
                .when(popup.confirm && destructive, |v| v.bg(chrome(0x752737)))
                .when(!item.enabled, |v| v.opacity(0.42))
                .when(item.enabled, |v| {
                    v.cursor_pointer()
                        .hover(|v| v.bg(theme::hover(false)))
                        .active(|v| v.bg(theme::hover(true)))
                        .on_click(cx.listener(move |d, _, w, cx| d.context_action(action, w, cx)))
                })
                .child(icon)
                .child(div().flex_1().min_w_0().truncate().child(tr(item.text)));
            menu = menu.child(choice);
        }
        // Consume the entire outside press so dismissing on a thumbnail
        // cannot deliver a primary click or initiate a drag beneath the menu.
        root.child(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_any_mouse_down(cx.listener(|d, _, w, cx| {
                    cx.stop_propagation();
                    w.prevent_default();
                    d.context_action(Action::Cancel, w, cx);
                })),
        )
        .child(menu)
    }
}
