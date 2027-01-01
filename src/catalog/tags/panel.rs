use super::*;
use crate::{Cmd, Input, catalog::drawer, col, row, theme::chrome, ui::button};
use gpui::{Div, Stateful, div, prelude::*, px, rgb, uniform_list};

const CARD: u32 = 0x242832;
const DARK: u32 = 0x191923;
const ON: u32 = 0x254760;
const PINK: u32 = 0xff63b1;

fn btn(cx: &Context<Desk>, label: impl crate::locale::ButtonLabel, a: Action) -> Stateful<Div> {
    button(cx, "", label, Cmd::Pool(drawer::Action::Tags(a)))
}

fn swatch(hex: &str) -> Div {
    div()
        .flex_none()
        .size(px(13.))
        .rounded_full()
        .border_1()
        .border_color(chrome(0xbcbccc))
        .bg(rgb(color(hex, 0xffffff)))
}

impl Desk {
    pub(crate) fn show_tags_button(&self, controls: Div, cx: &Context<Self>) -> Div {
        let count = self.catalog.tags.selected.len();
        controls.child(if count == 0 {
            btn(cx, "Tags", Action::Open)
        } else {
            btn(cx, format!("Tags ({count})"), Action::Open).text_color(chrome(PINK))
        })
    }
    pub(crate) fn show_tag_badges(&self, show: &Show) -> Vec<Div> {
        let table = definitions(self.project());
        ids(show)
            .take(MAX_ASSIGNED)
            .filter_map(|k| table.get(k))
            .filter(|v| v["name"].is_string())
            .take(2)
            .map(|v| {
                row()
                    .gap_1()
                    .px_1()
                    .rounded_md()
                    .bg(chrome(CARD))
                    .child(swatch(string(&v["color"])))
                    .child(
                        div().max_w(px(100.)).truncate().child(
                            string(&v["name"])
                                .chars()
                                .take(MAX_NAME)
                                .collect::<String>(),
                        ),
                    )
            })
            .collect()
    }
    pub(crate) fn show_tags_panel(
        &self,
        h: f32,
        bar: Stateful<Div>,
        controls: Div,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.catalog.tags;
        let panel = state.panel.as_ref().expect("show_tags_open");
        let editing = panel.edit.is_some();
        let locked = self.locked || sections::writable(self.project()).is_err();
        let can_assign = !locked && check_row(self.project(), self.selection.show).is_ok();
        let count = state.selected.len();
        let header = controls
            .id("tag-controls")
            .overflow_x_scroll()
            .child(btn(cx, "Back to shows", Action::Close))
            .child(
                div()
                    .max_w(px(180.))
                    .truncate()
                    .child(self.show().name().to_owned()),
            )
            .when(can_assign || (editing && !locked), |d| {
                d.child(div().flex_none().w(px(178.)).child(Input::new(&panel.name)))
                    .child(
                        div()
                            .flex_none()
                            .w(px(108.))
                            .child(Input::new(&panel.color)),
                    )
                    .child(
                        btn(cx, "Color", Action::Palette).child(swatch(&value(&panel.color, cx))),
                    )
                    .child(
                        btn(
                            cx,
                            if editing {
                                "Save tag"
                            } else {
                                "Create + assign"
                            },
                            Action::Save,
                        )
                        .bg(chrome(DARK)),
                    )
                    .when(editing, |d| d.child(btn(cx, "Cancel", Action::Cancel)))
            })
            .when(!can_assign, |d| d.child("Assignments locked"))
            .when(count > 0, |d| {
                d.child(btn(cx, format!("Clear filters ({count})"), Action::Clear))
            });
        let view = col()
            .flex_none()
            .h(px(h))
            .bg(chrome(CARD))
            .child(bar)
            .child(header);
        if panel.keys.is_empty() {
            return view.child(div().p_3().child(if can_assign {
                "Enter a name to tag this show."
            } else {
                "No project tags"
            }));
        }
        view.child(
            uniform_list(
                "project-tags",
                panel.keys.len(),
                cx.processor(move |d, range: std::ops::Range<usize>, _, cx| {
                    let state = &d.catalog.tags;
                    let table = definitions(d.project());
                    range
                        .filter_map(|i| {
                            let panel = state.panel.as_ref()?;
                            let key = panel.keys.get(i)?;
                            let tag = table.get(key)?;
                            let selected = state.selected.contains(key);
                            let assigned = assigned(d.show(), key);
                            let confirm = panel.confirm.as_ref() == Some(key);
                            let editable = !locked && tag.get("locked").is_none_or(|v| v == false);
                            let label = string(&tag["name"]);
                            let name = if label.is_empty() {
                                "Unnamed tag".to_owned()
                            } else {
                                label.chars().take(MAX_NAME).collect()
                            };
                            Some(
                                row()
                                    .w_full()
                                    .h(px(35.))
                                    .px_2()
                                    .gap_2()
                                    .bg(chrome(DARK))
                                    .child(swatch(string(&tag["color"])))
                                    .child(div().flex_1().min_w_0().truncate().child(name))
                                    .child(
                                        btn(
                                            cx,
                                            if selected { "✓ Filter" } else { "Filter" },
                                            Action::Filter(key.clone()),
                                        )
                                        .when(selected, |v| v.bg(chrome(ON))),
                                    )
                                    .when(editable && can_assign, |v| {
                                        v.child(
                                            btn(
                                                cx,
                                                if assigned { "✓ Unassign" } else { "Assign" },
                                                Action::Toggle(key.clone()),
                                            )
                                            .when(assigned, |b| b.bg(chrome(ON))),
                                        )
                                    })
                                    .when(assigned && !(editable && can_assign), |v| {
                                        v.child("Assigned")
                                    })
                                    .when(editable, |v| {
                                        v.child(if confirm {
                                            btn(cx, "Cancel", Action::Cancel)
                                        } else {
                                            btn(cx, "Edit", Action::Edit(key.clone()))
                                        })
                                        .child(
                                            btn(
                                                cx,
                                                if confirm {
                                                    "Delete from all shows"
                                                } else {
                                                    "Delete"
                                                },
                                                Action::Delete(key.clone(), confirm),
                                            )
                                            .when(confirm, |b| b.bg(chrome(0x752737))),
                                        )
                                    }),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .min_h_0(),
        )
    }
}
