use super::{Entry, Source};
use crate::*;
use chrono::{DateTime, Local};
use std::time::SystemTime;

pub(super) fn elapsed(now: SystemTime, time: SystemTime) -> String {
    let seconds = now.duration_since(time).unwrap_or_default().as_secs();
    match seconds {
        0..=1 => "Just now".into(),
        2..=59 => format!("{seconds}s ago"),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86400),
    }
}
impl Entry {
    pub(super) fn title(&self) -> String {
        let mut name = self.event.name.replace('_', " ");
        if let Some(letter) = name.get_mut(..1) {
            letter.make_ascii_uppercase();
        }
        if self.count > 1 {
            name.push_str(&format!(" (×{})", self.count));
        }
        name
    }
    fn render_row(&self, index: usize, now: SystemTime) -> Div {
        let time = DateTime::<Local>::from(self.time);
        let absolute = if time.date_naive() == DateTime::<Local>::from(now).date_naive() {
            time.format(welcome::clock::pattern(true)).to_string()
        } else {
            time.format(welcome::clock::date_pattern()).to_string()
        };
        let color = match self.event.source {
            Source::Remote | Source::Api | Source::ApiSequence => 0x394460,
            Source::Midi | Source::Osc => 0x265653,
            Source::Slide | Source::SlideSequence | Source::Automatic => 0x513851,
            _ => 0x3c4252,
        };
        row()
            .h(px(38.))
            .gap_2()
            .px_3()
            .w_full()
            .when(index % 2 == 0, |d| d.bg(theme::chrome(0x252935)))
            .child(div().flex_1().min_w_0().truncate().child(self.title()))
            .child(
                div()
                    .flex_none()
                    .rounded_sm()
                    .bg(theme::chrome(color))
                    .px_2()
                    .py_1()
                    .text_xs()
                    .child(self.event.source.label()),
            )
            .child(
                div()
                    .w(px(78.))
                    .flex_none()
                    .text_right()
                    .text_xs()
                    .text_color(rgb(0xbcbccc))
                    .child(elapsed(now, self.time)),
            )
            .child(div().flex_none().text_right().text_xs().child(absolute))
    }
}
impl Desk {
    pub(crate) fn action_history_tick(&self) -> bool {
        self.page == "Action history" && !self.macros.history.0.is_empty()
    }
    pub(crate) fn history_link(&self, cx: &Context<Self>) -> Div {
        let mut line = row().gap_2().child(ui::button(
            cx,
            "timer",
            "Action history",
            Page("Action history"),
        ));
        if let Some(entry) = self.macros.history.0.front() {
            line = line.child(
                div()
                    .max_w(px(232.))
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(0xbcbccc))
                    .child(entry.title()),
            );
        }
        div().child(div().id("history-in-functions").child(line))
    }
    pub(crate) fn clear_action_history(&mut self, cx: &mut Context<Self>) {
        if self.page == "Action history" {
            self.macros.history.clear();
            cx.notify();
        }
    }
    pub(crate) fn action_history_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let n = self.macros.history.0.len();
        let header = row()
            .id("history-commands")
            .gap_2()
            .flex_wrap()
            .flex_none()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .child("Action history"),
            )
            .child(div().flex_1())
            .when(n > 0, |bar| {
                bar.child(
                    row()
                        .id("clear-action-history")
                        .px_2()
                        .h(px(30.))
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|v| v.bg(theme::chrome(0x90314c)))
                        .child(locale::tr("Clear history"))
                        .on_click(cx.listener(|d, _, w, cx| {
                            w.focus(&d.focus);
                            d.clear_action_history(cx);
                        })),
                )
            })
            .child(ui::button(cx, "play", "Actions", Page("Actions")))
            .child(ui::button(cx, "back", "Show", Page("Show")));
        let main = main.p_3().gap_2().text_sm().child(header);
        if n == 0 {
            return main.child(
                div()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .items_center()
                    .text_color(rgb(0xbcbccc))
                    .child("No actions in this session."),
            );
        }
        let list = uniform_list(
            "action-history",
            n,
            cx.processor(|d, range: std::ops::Range<usize>, _, _| {
                let now = SystemTime::now();
                range
                    .filter_map(|i| {
                        d.macros
                            .history
                            .0
                            .get(i)
                            .map(|entry| entry.render_row(i, now))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0();
        main.child(div().text_xs().text_color(rgb(0xbcbccc)).child(
            "This session only · Newest first · Consecutive repeats from one source are grouped.",
        ))
        .child(list)
    }
}
