use super::*;
use crate::{row, theme::chrome, ui::button};
use gpui::{Div, Stateful, prelude::*, px};

impl Desk {
    pub(crate) fn selection_menu(&self) -> Vec<(&'static str, Cmd)> {
        use Action::*;
        let enabled = self.any_enabled();
        vec![
            ("Undo", Cmd::Undo(false)),
            ("Redo", Cmd::Undo(true)),
            ("Select all slides", Cmd::Bulk(All)),
            ("Clear selection", Cmd::Bulk(Done)),
            ("Move earlier", Cmd::Bulk(Earlier)),
            ("Move later", Cmd::Bulk(Later)),
            ("Duplicate", Cmd::Bulk(Duplicate)),
            (
                if enabled {
                    "Disable in layout"
                } else {
                    "Enable in layout"
                },
                Cmd::Bulk(Disabled(enabled)),
            ),
            ("Remove from layout", Cmd::Bulk(Ask)),
        ]
    }
    pub(crate) fn selection_bar(&self, cx: &Context<Self>) -> Stateful<Div> {
        use Action::*;
        let b =
            |icon: &str, label: &'static str, action| button(cx, icon, label, Cmd::Bulk(action));
        let bar = row()
            .id("marked-slides")
            .overflow_x_scroll()
            .w_full()
            .flex_none()
            .h(px(36.))
            .bg(chrome(0x242832))
            .child(b("close", "Done", Done))
            .child(
                gpui::div()
                    .flex_none()
                    .px_2()
                    .text_color(chrome(0x67dcff))
                    .child(format!("{} selected", self.marks.count)),
            );
        if self.marks.confirm {
            bar.child(b("", "Cancel", Cancel))
                .child(b("delete", "Remove from layout", Confirm).bg(chrome(0x752737)))
        } else {
            bar.child(b("", "All", All))
                .child(b("", "Enable", Disabled(false)))
                .child(b("", "Disable", Disabled(true)))
                .child(b("up", "", Earlier))
                .child(b("down", "", Later))
                .child(b("duplicate", "Duplicate", Duplicate))
                .child(b("delete", "Delete", Ask))
        }
    }
}
