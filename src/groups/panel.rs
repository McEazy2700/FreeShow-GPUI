use super::*;
use crate::{Cmd, Input, col, row, theme::chrome, ui::button};
use gpui::{Div, Stateful, div, prelude::*, px, rgb};

fn btn(cx: &Context<Desk>, label: impl crate::locale::ButtonLabel, a: Action) -> Stateful<Div> {
    button(cx, "", label, Cmd::GroupSettings(a))
}
fn swatch(c: u32) -> Div {
    div()
        .flex_none()
        .size(px(19.))
        .rounded_md()
        .border_1()
        .border_color(chrome(0xbcbccc))
        .bg(rgb(c))
}
fn input(title: &'static str, f: &Field, width: f32) -> Div {
    col()
        .flex_none()
        .w(px(width))
        .gap_1()
        .child(tr(title))
        .child(Input::new(f))
}
impl Desk {
    fn group_template_label(&self, id: Option<&str>) -> String {
        id.map_or_else(
            || "No template".into(),
            |id| {
                self.templates
                    .group_styles()
                    .find(|(key, _)| *key == id)
                    .map_or_else(
                        || "Unavailable template".into(),
                        |(_, label)| label.to_owned(),
                    )
            },
        )
    }
    pub(crate) fn groups_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let state = &self.groups;
        let rules = &state.rules;
        let mut panel = main.p_3().gap_2().child(
            row()
                .gap_2()
                .flex_none()
                .flex_wrap()
                .child(button(cx, "back", "General", Cmd::Page("General")))
                .child("Manage groups"),
        );
        if let Some(msg) = &state.error {
            return panel.child(msg.clone());
        }
        if let Some(confirm) = &state.confirm {
            let prompt = match confirm {
                Confirm::Reset => "Restore the eight default groups and automatic numbers? Custom groups will be removed from this profile.".to_owned(),
                Confirm::Delete(i) => format!("Remove “{}” from this profile?",rules.groups.get(*i).map(Group::label).unwrap_or_default()),
            };
            return panel
                .child(prompt)
                .child("Saved shows and slides will be preserved.")
                .child(
                    row()
                        .gap_2()
                        .child(btn(cx, "Cancel", Action::Cancel))
                        .child(btn(cx, "Confirm", Action::Confirm).bg(chrome(0x752737))),
                );
        }
        let mut body = col()
            .id("manage-global-groups")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_2();
        if let Some(f) = &state.form {
            let selected = color(value(&f.color, cx).trim(), 0xffffff);
            body = body
                .child(
                    row()
                        .flex_wrap()
                        .flex_none()
                        .gap_2()
                        .child(input("Group name", &f.name, 215.))
                        .child(input("Color", &f.color, 125.))
                        .child(swatch(selected))
                        .child(input("Shortcut", &f.key, 100.)),
                )
                .child(
                    row().gap_1().flex_none().flex_wrap().children(
                        PRESETS
                            .iter()
                            .map(|p| p.2)
                            .chain(["#ffffff", "#ffbd36", "#4be3b5", "#52b3ff"])
                            .map(|hex| {
                                btn(cx, "", Action::Color(hex))
                                    .w(px(26.))
                                    .h(px(26.))
                                    .rounded_md()
                                    .bg(rgb(color(hex, 0xffffff)))
                                    .when(color(hex, 0) == selected, |s| {
                                        s.border_2().border_color(chrome(0xffffff))
                                    })
                            }),
                    ),
                )
                .child("Use #RRGGBB and one letter. Leave the shortcut empty to clear it.")
                .child(
                    row()
                        .gap_2()
                        .flex_wrap()
                        .flex_none()
                        .child(btn(cx, "Cancel", Action::Cancel))
                        .child(btn(cx, "Save group", Action::Save).bg(chrome(0x254760))),
                )
                .child("Template for new slides added from Global")
                .child(format!(
                    "Selected • {}",
                    self.group_template_label(f.template.as_deref())
                ))
                .child(
                    row()
                        .gap_1()
                        .flex_wrap()
                        .flex_none()
                        .child(btn(cx, "No template", Action::Template(None)))
                        .children(
                            self.templates
                                .group_styles()
                                .filter(|(id, _)| !id.is_empty())
                                .map(|(id, title)| {
                                    btn(cx, title.to_owned(), Action::Template(Some(id.to_owned())))
                                        .max_w(px(250.))
                                        .when(f.template.as_deref() == Some(id), |d| {
                                            d.bg(chrome(0x254760))
                                        })
                                }),
                        ),
                );
            return panel.child(body);
        }
        body = body.child(row().flex_none().gap_1().flex_wrap()
            .child(btn(cx,"Add group",Action::Edit(None)).bg(chrome(0x254760)))
            .child(btn(cx,if rules.numbers {"Auto numbers • On"} else {"Auto numbers • Off"},Action::Numbers))
            .child(btn(cx,if rules.preview {"Preview shortcuts • On"} else {"Preview shortcuts • Off"},Action::Preview))
            .child(btn(cx,"Reset",Action::Ask(Confirm::Reset))))
            .child("In Show, a letter takes the next matching group live. Shift goes back. Operator and slide shortcuts take priority.")
            .child("Settings apply to this profile. Changing a group leaves the original show file intact.");
        for (i, g) in rules.groups.iter().enumerate() {
            body = body.child(
                row()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .flex_wrap()
                    .flex_none()
                    .bg(chrome(0x242832))
                    .child(swatch(g.rgb()))
                    .child(div().flex_1().min_w(px(85.)).truncate().child(g.label()))
                    .child(div().text_color(chrome(0xbcbccc)).child(g.color.clone()))
                    .child(div().child(g.shortcut.map_or_else(
                        || "—".to_owned(),
                        |k| {
                            if k.to_lowercase()
                                .next()
                                .is_some_and(|key| self.operator_uses_letter(key))
                            {
                                format!("{k} • In use")
                            } else {
                                k.to_string()
                            }
                        },
                    )))
                    .when(g.template.is_some(), |r| {
                        r.child(
                            div()
                                .max_w(px(120.))
                                .truncate()
                                .child(self.group_template_label(g.template.as_deref())),
                        )
                    })
                    .when(i > 0, |r| r.child(btn(cx, "Up", Action::Move(i, false))))
                    .when(i + 1 < rules.groups.len(), |r| {
                        r.child(btn(cx, "Down", Action::Move(i, true)))
                    })
                    .child(btn(cx, "Edit", Action::Edit(Some(i))))
                    .child(btn(cx, "Remove", Action::Ask(Confirm::Delete(i)))),
            );
        }
        panel.child(body)
    }
}
