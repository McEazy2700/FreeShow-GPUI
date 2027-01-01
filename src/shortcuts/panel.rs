use super::*;

fn control(
    cx: &Context<Desk>,
    change: Change,
    text: impl crate::locale::ButtonLabel,
) -> Stateful<Div> {
    let text = text.localized();
    row()
        .id(SharedString::from(format!("key-{change:?}")))
        .bg(rgb(match change {
            Change::Listen(_, Some(_)) => 0x434e68,
            Change::Confirm => 0xba0b75,
            _ => 0x303643,
        }))
        .px_2()
        .h(px(28.))
        .rounded_sm()
        .cursor_pointer()
        .flex_none()
        .hover(|d| d.bg(crate::theme::chrome(0x576279)))
        .child(text)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.shortcuts.change(change) {
                d.shortcuts.notice = e.to_string();
            }
            cx.notify();
        }))
}
fn wrap() -> Div {
    row().gap_2().flex_none().flex_wrap()
}

impl Desk {
    pub(crate) fn shortcuts_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let prefs = &self.shortcuts;
        let map = &prefs.map;
        let mut top = col().gap_2().flex_none().child(
            wrap()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .child("Keyboard shortcuts"),
                )
                .child(div().flex_1())
                .child(ui::button(cx, "settings", "Settings", Page("Settings")))
                .child(ui::button(cx, "back", "Show", Page("Show"))),
        );
        top = match &prefs.pending {
            None => top
                .child(
                    wrap()
                        .child(format!("Preset • {}", map.preset.label()))
                        .child(div().flex_1())
                        .child(control(
                            cx,
                            Change::Reset(Preset::FreeShow),
                            "FreeShow defaults",
                        ))
                        .child(control(cx, Change::Reset(Preset::Legacy), "GPUI legacy")),
                )
                .child(
                    div()
                        .text_color(crate::theme::chrome(0xbcbccc))
                        .child("Click a key to change it. Live shortcuts are paused on this page."),
                )
                .child(self.navigation_switches(cx))
                .child(Input::new(&prefs.query)),
            Some(Pending::Slide(index, _)) => top.child(
                wrap()
                    .child(div().flex_1().child(format!(
                        "Press a single letter for slide {}. Escape cancels.",
                        index + 1
                    )))
                    .child(control(cx, Change::Cancel, "Cancel")),
            ),
            Some(Pending::Listening(a, _)) => top.child(
                wrap()
                    .child(div().flex_1().child(format!(
                        "Press a key combination for “{}”. Escape cancels.",
                        a.label()
                    )))
                    .child(control(cx, Change::Cancel, "Cancel")),
            ),
            Some(Pending::Confirm(message, _)) => top.child(
                wrap()
                    .child(div().flex_1().child(message.clone()))
                    .child(control(cx, Change::Confirm, "Replace"))
                    .child(control(cx, Change::Cancel, "Cancel")),
            ),
        };
        if !prefs.notice.is_empty() {
            top = top.child(
                div()
                    .text_color(crate::theme::chrome(0xffbcdf))
                    .child(prefs.notice.clone()),
            );
        }
        let query = value(&prefs.query, cx).trim().to_lowercase();
        let mut section = "";
        let mut list = col()
            .id("bindings-list")
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .gap_1()
            .pr_2();
        if query.is_empty() || "slide shortcut".contains(&query) {
            list = list.child(self.slide_key_row(cx));
        }
        for &a in A::ALL {
            if !query.is_empty()
                && !format!("{} {} {}", a.section(), a.label(), map.labels(a))
                    .to_lowercase()
                    .contains(&query)
            {
                continue;
            }
            if section != a.section() {
                section = a.section();
                list = list.child(
                    div()
                        .flex_none()
                        .py_1()
                        .font_weight(FontWeight::BOLD)
                        .text_color(crate::theme::chrome(0xff54b0))
                        .child(section),
                );
            }
            let mut line = wrap()
                .bg(crate::theme::chrome(0x242832))
                .p_2()
                .rounded_sm()
                .child(div().flex_1().min_w(px(130.)).child(a.label()));
            if prefs.pending.is_none() {
                for (i, k) in map.keys(a).iter().enumerate() {
                    line = line.child(
                        row()
                            .flex_none()
                            .gap(px(1.))
                            .child(control(cx, Change::Listen(a, Some(i)), k.label()))
                            .child(control(cx, Change::Remove(a, i), "×")),
                    );
                }
                if map.keys(a).len() < model::MAX_KEYS {
                    line = line.child(control(cx, Change::Listen(a, None), "+ Add"));
                }
                line = line.child(control(cx, Change::Revert(a), "Reset"));
            } else {
                line = line.child(map.labels(a));
            }
            list = list.child(line);
        }
        if section.is_empty() {
            list = list.child("No matching shortcuts")
        }
        main.p_3().gap_2().text_sm().child(top).child(list)
    }

    pub(crate) fn shortcut_help(&self, cx: &Context<Self>) -> Div {
        let map = &self.shortcuts.map;
        let mut help = col().gap_1();
        for pair in [
            [A::Previous, A::Next],
            [A::First, A::Last],
            [A::Audience, A::Clear],
            [A::Import, A::Save],
            [A::Undo, A::Redo],
        ] {
            let labels = pair
                .into_iter()
                .filter_map(|a| {
                    let keys = map.labels(a);
                    (!keys.is_empty()).then(|| format!("{}    {keys}", a.label()))
                })
                .collect::<Vec<_>>();
            if !labels.is_empty() {
                help = help.child(labels.join("    •    "));
            }
        }
        help.child(ui::button(
            cx,
            "settings",
            "View and edit keyboard shortcuts",
            Page("Shortcuts"),
        ))
    }
}
