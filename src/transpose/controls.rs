use super::{Desk, model::shift_key};
use crate::{Cmd, col, row, theme::chrome};
use gpui::{Context, Div, SharedString, Stateful, prelude::*, px};

fn shift_button(cx: &Context<Desk>, tag: &str, text: String, step: i8) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("transpose-{tag}-{step}")))
        .flex_none()
        .px_2()
        .h(px(27.))
        .rounded_sm()
        .bg(chrome(if step == 0 { 0xbc1667 } else { 0x373b4e }))
        .child(text)
        .when(step != 0, |button| {
            button
                .cursor_pointer()
                .hover(|d| d.bg(chrome(0x55596f)))
                .on_click(cx.listener(move |d, _, w, cx| d.handle(Cmd::ChordShow(step), w, cx)))
        })
}

impl Desk {
    pub(crate) fn transpose_controls(&self, cx: &Context<Self>) -> Div {
        let key = self.show().data["meta"]["key"]
            .as_str()
            .filter(|s| s.len() <= 32 && !s.chars().any(char::is_control))
            .and_then(|s| shift_key(s.trim(), 0));
        let controls = row()
            .flex_wrap()
            .gap_1()
            .child(key.as_deref().map_or_else(
                || "Entire show".to_owned(),
                |k| format!("Entire show • {k}"),
            ))
            .child(shift_button(cx, "step", "−1".into(), -1))
            .child(shift_button(cx, "step", "+1".into(), 1));
        let mut group = col().flex_none().gap_1().child(controls);
        if self.editor.chord_mode
            && let Some(key) = key
        {
            let mut keys = row().flex_wrap().gap_1().child("To key");
            // Use the shortest semitone shift. Labels preview the exact
            // spelling that this direction will write to the metadata.
            for step in -5..=6 {
                if let Some(name) = shift_key(&key, step) {
                    keys = keys.child(shift_button(cx, "target", name, step));
                }
            }
            group = group.child(keys);
        }
        group
    }
}
