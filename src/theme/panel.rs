use super::{Action, Palette, ROLES, builtins, chrome, color};
use crate::{Cmd, Desk, Field, V, col, row, string, ui::button, value};
use gpui::{Div, FontWeight, div, prelude::*, px, rgb};
use gpui_component::input::Input;
const CHIPS: [u32; 16] = [
    0x000000, 0x191923, 0x242832, 0x2f3542, 0x64748b, 0xb0b5c0, 0xe8eaed, 0xffffff, 0xf0008c,
    0xff382f, 0xff9237, 0xffd442, 0x61d689, 0x00ffbe, 0x338bff, 0xad75ff,
];
fn band() -> Div {
    row().w_full().flex_wrap().gap_2().flex_none()
}
fn heading(name: &'static str) -> Div {
    div()
        .flex_none()
        .font_weight(FontWeight::BOLD)
        .text_color(chrome(0xff54b0))
        .child(name)
}
fn control(name: &'static str, f: &Field, w: f32) -> Div {
    col()
        .gap_1()
        .w(px(w))
        .flex_none()
        .child(name)
        .child(Input::new(f))
}
fn name(doc: &V) -> String {
    let s = string(&doc["name"]);
    if doc["default"] == true {
        let mut ch = s.chars();
        if let Some(c) = ch.next() {
            return format!("{}{}", c.to_uppercase(), ch.as_str());
        }
    }
    s.to_owned()
}
fn tile(cx: &Context<Desk>, doc: &V, i: usize, selected: bool) -> impl IntoElement {
    let palette = Palette::from_document(doc).expect("validated theme");
    let [panel, raised, workspace, deep, accent, text, active] = palette.rgb;
    col()
        .flex_none()
        .id(("theme", i))
        .w(px(145.))
        .h(px(68.))
        .p_1()
        .gap_1()
        .cursor_pointer()
        .border_2()
        .border_color(chrome(if selected { 0xf0008c } else { 0x242832 }))
        .bg(rgb(panel))
        .text_color(rgb(text))
        .text_size(px(13.))
        .line_height(px(18.))
        .hover(|d| d.border_color(chrome(0xf0f0ff)))
        .child(
            row()
                .gap_1()
                .child(div().min_w_0().flex_1().truncate().child(name(doc)))
                .when(selected, |d| d.child("✓")),
        )
        .child(
            row()
                .gap_1()
                .flex_1()
                .child(div().h_full().w(px(16.)).bg(rgb(deep)))
                .child(div().h_full().w(px(38.)).bg(rgb(workspace)))
                .child(div().h_full().flex_1().bg(rgb(raised)))
                .child(
                    row()
                        .h_full()
                        .w(px(36.))
                        .justify_center()
                        .bg(rgb(accent))
                        .text_color(rgb(active))
                        .child("Aa"),
                ),
        )
        .on_click(
            cx.listener(move |desk, _, w, cx| desk.handle(Cmd::Appearance(Action::Use(i)), w, cx)),
        )
}

impl Desk {
    pub fn themes_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        use super::Action::*;
        let manager = &self.themes;
        let Some(d) = &manager.draft else {
            return main;
        };
        let active = manager.book.active;
        let custom = active >= builtins().len();
        let btn = |text: &'static str, cmd| {
            button(cx, "", text, Cmd::Appearance(cmd)).bg(chrome(0x2f3542))
        };
        let mut list=col().id("theme-settings").size_full().overflow_y_scroll()
            .p_3().gap_3()
            .child(band().child(button(cx,"back","Settings",Cmd::Page("Settings")))
                .child(heading("Operator theme"))
                .child(button(cx,"folder","Import",Cmd::Open("Themes")))
                .child(btn("Export .fstheme",Export))
                .child(btn("Default",Use(0)).bg(rgb(0x242832)).text_color(rgb(0xffffff))))
            .child("Themes change the operator interface. Audience and stage content keeps its own colors.")
            .child(band().children(manager.book.all().enumerate().map(|(i,doc)|tile(cx,doc,i,active==i))));
        if let Some(err) = &manager.error {
            list = list.child(div().text_color(chrome(0xffdc96)).child(err.clone()));
        }
        let mut actions = band()
            .child(btn("Preview", Preview))
            .child(
                btn("Revert", Revert)
                    .bg(rgb(0x242832))
                    .text_color(rgb(0xffffff)),
            )
            .child(
                btn(if custom { "Save changes" } else { "Save copy" }, Save)
                    .bg(chrome(0xf0008c))
                    .text_color(super::accent_text()),
            );
        if custom {
            actions = actions.child(btn("Duplicate", Duplicate));
            if d.deleting {
                actions = actions.child(btn("Cancel", Cancel)).child(
                    btn("Confirm delete", Delete)
                        .bg(rgb(0x752737))
                        .text_color(rgb(0xffffff)),
                );
            } else {
                actions = actions.child(btn("Delete", Delete));
            }
        }
        if manager.preview {
            actions = actions.child("Preview • Leave this page to discard");
        }
        list = list
            .child(heading("Name and typography"))
            .child(
                band()
                    .child(control("Theme name", &d.name, 198.))
                    .child(control("Font family", &d.family, 184.))
                    .child(control("Size (%)", &d.size, 92.)),
            )
            .child(heading("Colors"))
            .child(
                band().children(ROLES.iter().enumerate().map(|(i, (_, title))| {
                    let raw = value(&d.colors[i], cx);
                    let swatch = color(&raw).ok().map(|rgba| rgba >> 8);
                    col()
                        .w(px(187.))
                        .flex_none()
                        .gap_1()
                        .child(
                            btn(title, Role(i))
                                .justify_start()
                                .when(i == d.selected, |b| {
                                    b.border_b_2().border_color(chrome(0xf0008c))
                                }),
                        )
                        .child(
                            row()
                                .gap_2()
                                .child(
                                    div()
                                        .size(px(25.))
                                        .border_1()
                                        .border_color(chrome(0xbcbccc))
                                        .when_some(swatch, |v, c| v.bg(rgb(c)))
                                        .when(swatch.is_none(), |v| v.child("?")),
                                )
                                .child(div().flex_1().child(Input::new(&d.colors[i]))),
                        )
                })),
            )
            .child(
                band()
                    .child(format!("Set {}", ROLES[d.selected].1))
                    .children(CHIPS.map(|c| {
                        btn("", Swatch(c))
                            .size(px(21.))
                            .bg(rgb(c))
                            .border_1()
                            .border_color(chrome(0xbcbccc))
                    })),
            )
            .child(actions);
        let note = match d.document(manager.book.get(active).unwrap(), cx) {
            Err(e) => Some(e.to_string()),
            Ok(doc) => {
                let p = Palette::from_document(&doc).unwrap();
                (p.rgb[..4].contains(&p.rgb[5])).then(|| {
                    "Text matches a surface color. Choose a contrasting color.".to_string()
                })
            }
        };
        main.child(list.when_some(note, |d, n| {
            d.child(div().text_color(chrome(0xffdc96)).child(n))
        }))
    }
}
