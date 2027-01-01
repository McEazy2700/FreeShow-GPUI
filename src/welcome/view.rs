use super::{Act, Control, Desk, Form, clock, home, labels, locale, selected};
use crate::{col, row};
use gpui::{
    Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px, rgb, rgba, svg,
    uniform_list,
};

const CARD: u32 = 0x242832;
const INK: u32 = 0xf0f0ff;
const DARK: u32 = 0x12121c;
const LINE: u32 = 0x303542;
const PINK: u32 = 0xf0008c;

fn key(cx: &Context<Desk>, action: Act, focused: bool) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("welcome-{action:?}")))
        .bg(rgb(DARK))
        .border_1()
        .border_color(rgb(if focused { PINK } else { LINE }))
        .hover(|s| s.bg(rgb(0x303545)))
        .cursor_pointer()
        .on_click(cx.listener(move |d, _, w, cx| d.welcome_action(action, w, cx)))
}
fn symbol(icon: &str, size: f32) -> impl IntoElement {
    svg()
        .path(format!("icons/{icon}.svg"))
        .size(px(size))
        .flex_none()
        .text_color(rgb(INK))
}
fn muted(text: &str) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(rgb(PINK))
        .child(text.to_owned())
}
fn toggle(on: bool) -> Div {
    row()
        .flex_none()
        .w(px(40.))
        .h(px(22.))
        .rounded_full()
        .px(px(2.))
        .bg(rgb(if on { PINK } else { LINE }))
        .when(on, |s| s.justify_end())
        .child(div().size(px(18.)).rounded_full().bg(rgb(INK)))
}
fn language_name(i: usize) -> Div {
    let (code, name) = &locale::choices()[i];
    let flag = if code == "en" {
        let mut stripes = col()
            .w(px(19.))
            .h(px(13.))
            .relative()
            .bg(rgb(0xffffff))
            .flex_none();
        for i in 0..7 {
            stripes = stripes.child(
                div()
                    .absolute()
                    .top(px(2. * i as f32))
                    .h(px(1.))
                    .w_full()
                    .bg(rgb(0xba2440)),
            );
        }
        stripes.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(8.))
                .h(px(7.))
                .bg(rgb(0x334b91)),
        )
    } else {
        row()
            .text_size(px(10.))
            .text_color(rgb(0xaabad6))
            .child(code.split('_').next().unwrap_or(code).to_uppercase())
    };
    row()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(flag)
        .child(div().min_w_0().truncate().child(name.clone()))
}
impl Form {
    fn marked(&self, control: Control) -> bool {
        self.keyboard && self.focus == control
    }

    fn language_list(&self, cx: &Context<Desk>) -> Div {
        let active = self.picker.unwrap_or(self.language);
        let list = uniform_list(
            "setup-languages",
            locale::choices().len(),
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        key(cx, Act::Choose(i), i == active)
                            .w_full()
                            .h(px(32.))
                            .px_3()
                            .when(i == active, |v| v.bg(rgb(LINE)))
                            .child(language_name(i))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(self.scroll.clone())
        .flex_1()
        .min_h_0();
        col().w_full().h(px(195.)).child(list)
    }
    fn panel(&self, width: f32, height: f32, cx: &Context<Desk>) -> Stateful<Div> {
        use Control::*;
        let [
            title,
            good_luck,
            tips,
            later,
            language,
            hours,
            location,
            start,
            restore,
        ] = labels(self.language);
        let lang = if language == "Language" {
            language.clone()
        } else {
            format!("{language}/Language")
        };
        let header = row()
            .h(px(56.))
            .flex_none()
            .pl(px(20.))
            .pr(px(10.))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(25.))
                    .line_height(px(30.))
                    .font_weight(FontWeight::BOLD)
                    .child(title.clone()),
            )
            .when(self.first, |v| {
                v.child(
                    key(cx, Act::Press(Guide), self.marked(Guide))
                        .h(px(34.))
                        .max_w(px(230.))
                        .rounded_md()
                        .px_2()
                        .mr_2()
                        .text_size(px(14.))
                        .child(div().truncate().child(super::tour::title(self.language))),
                )
            })
            .child(
                key(cx, Act::Press(Restore), self.marked(Restore))
                    .px_2()
                    .gap_1()
                    .h(px(36.))
                    .rounded_md()
                    .bg(rgb(CARD))
                    .when(!self.marked(Restore), |v| v.border_color(rgb(CARD)))
                    .when(self.first && self.marked(Restore), |v| {
                        v.child(restore.clone())
                    })
                    .child(symbol(if self.first { "import" } else { "close" }, 21.)),
            );
        let controls = row()
            .w_full()
            .flex_none()
            .child(
                key(cx, Act::Press(Language), self.marked(Language))
                    .flex_1()
                    .min_w_0()
                    .h(px(50.))
                    .px_3()
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(muted(&lang))
                            .child(language_name(self.language)),
                    )
                    .child(symbol(
                        if self.picker.is_none() { "down" } else { "up" },
                        17.,
                    )),
            )
            .child(
                key(cx, Act::Press(Clock), self.marked(Clock))
                    .flex_1()
                    .min_w_0()
                    .h(px(50.))
                    .px_3()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(17.))
                            .line_height(px(19.))
                            .child(hours.clone()),
                    )
                    .child(toggle(self.h24)),
            );
        let mut body = col()
            .p(px(20.))
            .flex_none()
            .text_size(px(16.))
            .line_height(px(20.))
            .child(
                div()
                    .text_size(px(19.))
                    .line_height(px(22.))
                    .child(good_luck.clone()),
            )
            .child(
                div()
                    .text_size(px(19.))
                    .line_height(px(22.))
                    .text_color(rgb(0xc4c5d3))
                    .child(tips.clone()),
            )
            .child(div().w_full().h(px(2.)).my(px(18.)).bg(rgb(LINE)))
            .child(
                div()
                    .text_size(px(15.))
                    .italic()
                    .text_color(rgb(0x9395a4))
                    .mb(px(9.))
                    .child(format!("{later}:")),
            )
            .child(controls);
        if self.picker.is_some() {
            body = body.child(self.language_list(cx))
        } else {
            body = body.child(
                key(cx, Act::Press(Location), self.marked(Location))
                    .w_full()
                    .px_3()
                    .h(px(50.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(muted(location))
                            .child(div().truncate().child(home().display().to_string())),
                    )
                    .child(symbol("folder", 18.)),
            );
            if self.location {
                let note = "Each profile has its own data folder. Choose a different profile for your next launch. Your files stay in place.";
                body = body
                    .child(div().text_size(px(14.)).mt_2().child(note))
                    .child(
                        key(cx, Act::Profiles, self.keyboard)
                            .mt_2()
                            .justify_center()
                            .h(px(36.))
                            .child(locale::tr("Local profiles")),
                    );
            } else {
                body = body.child(
                    key(cx, Act::Press(Start), self.marked(Start))
                        .mt(px(20.))
                        .w_full()
                        .justify_center()
                        .h(px(70.))
                        .gap_3()
                        .rounded_sm()
                        .text_size(px(34.))
                        .line_height(px(40.))
                        .child(div().text_color(rgb(PINK)).child("✓"))
                        .child(if self.first {
                            start.clone()
                        } else {
                            locale::tr("Save").to_string()
                        }),
                );
            }
        }
        if !self.error.is_empty() {
            body = body.child(
                div()
                    .mt_2()
                    .text_color(rgb(0xffbb84))
                    .child(self.error.clone()),
            )
        }
        col()
            .id("welcome-card")
            .w(px((width * 0.5 + 44.)
                .max(700.)
                .min((width - 34.).max(250.))))
            .max_h(px((height - 52.).max(150.)))
            .overflow_y_scroll()
            .rounded_lg()
            .border_2()
            .border_color(rgb(LINE))
            .bg(rgb(CARD))
            .shadow_lg()
            .child(header)
            .child(body)
    }
}

impl Desk {
    pub(crate) fn welcome_settings(&self, cx: &Context<Self>) -> Div {
        let pack = labels(selected());
        row()
            .gap_2()
            .min_w_0()
            .child(
                key(cx, Act::Toggle, false)
                    .px_2()
                    .gap_2()
                    .h(px(30.))
                    .rounded_md()
                    .child(div().truncate().child(pack[5].clone()))
                    .child(toggle(clock::current())),
            )
            .child(
                key(cx, Act::Edit, false)
                    .h(px(30.))
                    .px_2()
                    .rounded_md()
                    .child(div().truncate().child(pack[6].clone())),
            )
    }

    pub(crate) fn welcome_view(
        &self,
        root: Div,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        if self.welcome.1.is_some() {
            return self.guide_view(root, width, height, cx);
        }
        let Some(form) = &self.welcome.0 else {
            return root;
        };
        // Capture above all desk shortcuts. The top menu remains visible
        // behind the scrim but cannot take a slide, import or start output.
        div()
            .relative()
            .size_full()
            // The component root resolves Tab as an action before key-down
            // capture. Keep focus inside setup on every desktop backend.
            .key_context("Welcome")
            .on_action(cx.listener(|d, _: &super::NextControl, _, cx| {
                cx.stop_propagation();
                if let Some(f) = d.welcome.0.as_mut() {
                    f.key("tab", false);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|d, _: &super::PreviousControl, _, cx| {
                cx.stop_propagation();
                if let Some(f) = d.welcome.0.as_mut() {
                    f.key("tab", true);
                }
                cx.notify();
            }))
            .capture_key_down(cx.listener(Self::welcome_key))
            .child(root)
            .child(
                col()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .font_family(self.themes.family())
                    .text_color(rgb(INK))
                    .child(div().h(px(26.)).flex_none())
                    .child(
                        col()
                            .w_full()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .bg(rgba(0x020409c9))
                            .child(form.panel(width, height, cx)),
                    ),
            )
    }
}
