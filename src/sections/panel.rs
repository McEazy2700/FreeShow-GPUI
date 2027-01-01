use super::*;
use crate::{Cmd, row, theme::chrome, ui::button};
use gpui::{Div, div, prelude::*};

impl Desk {
    pub(crate) fn row_toolbar(&self, cx: &Context<Self>) -> Div {
        let count = self.order.marks.len();
        let controls = row()
            .bg(chrome(0x191923))
            .flex_none()
            .justify_between()
            .child(button(cx, "close", "", Cmd::ProjectRows(Action::Done)));
        if self.order.confirm {
            return controls.child(
                button(
                    cx,
                    "delete",
                    format!("Remove {count}?"),
                    Cmd::ProjectRows(Action::Confirm),
                )
                .flex_1()
                .min_w_0()
                .bg(chrome(0x752737)),
            );
        }
        controls
            .child(
                div()
                    .child(format!("{count}"))
                    .min_w_0()
                    .px_1()
                    .text_color(chrome(0x67dcff)),
            )
            .child(button(cx, "", "All", Cmd::ProjectRows(Action::All)).px_1())
            .child(
                button(
                    cx,
                    "duplicate",
                    "",
                    Cmd::Pool(crate::catalog::drawer::Action::Copy),
                )
                .px_1(),
            )
            .child(button(cx, "up", "", Cmd::Sort(-1)).px_1())
            .child(button(cx, "down", "", Cmd::Sort(1)).px_1())
            .child(button(cx, "delete", "", Cmd::Remove).px_1())
    }
}
