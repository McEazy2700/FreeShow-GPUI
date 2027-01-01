use super::{Desk, Line, Mode, Target, extras, notes, reference, string};
use crate::{Cmd, col, color, dynamic, row, screen::slide, theme, ui::button};
use gpui::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, list, prelude::FluentBuilder, px, rgb,
};

const PANEL: u32 = 0x242832;
const DARK: u32 = 0x191923;
const LIGHT: u32 = 0x2f3542;
const MUTED: u32 = 0xbcbccc;
const PINK: u32 = 0xf0008c;

fn short(text: &str, n: usize) -> String {
    let mut chars = text.chars();
    let mut summary: String = chars.by_ref().take(n).collect();
    if chars.next().is_some() {
        summary.push('…');
    }
    summary
}

impl Desk {
    pub(crate) fn focus_header(&self, width: f32, cx: &Context<Self>) -> Div {
        let i = self
            .focus_mode
            .visible
            .unwrap_or(self.selection.show)
            .min(self.project().shows.len() - 1);
        let p = self.project();
        let mode = self.prefs.mode;
        row()
            .h(px(38.))
            .flex_none()
            .gap_1()
            .px_1()
            .bg(theme::chrome(LIGHT))
            .child(button(cx, "back", "Exit Focus", Cmd::FocusMode).bg(theme::chrome(DARK)))
            .when(i > 0, |h| {
                h.child(button(cx, "previous", "", Cmd::Select(i.saturating_sub(1))))
            })
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_weight(FontWeight::BOLD)
                    .child(format!(
                        "{} / {}   {}",
                        i + 1,
                        p.shows.len(),
                        short(p.shows[i].name(), 160)
                    )),
            )
            .when(i + 1 < p.shows.len(), |h| {
                h.child(button(cx, "next", "", Cmd::Select(i + 1)))
            })
            .when(width > 660., |h| {
                h.child(button(cx, "", mode.label(), Cmd::ViewMode(mode.next())))
            })
            .when(width > 770. && mode.tiled(), |h| {
                h.child(button(cx, "remove", "", Cmd::Zoom(1)))
                    .child(format!("{}×", p.cols))
                    .child(button(cx, "add", "", Cmd::Zoom(-1)))
            })
            .when(width > 590. && i == self.selection.show, |h| {
                h.child(button(cx, "edit", "Edit", Cmd::Page("Edit")))
            })
            .child(
                button(cx, "outputs", "", Cmd::ToggleOutput(false))
                    .when(self.outputs[0].is_some(), |b| b.bg(rgb(0x752737))),
            )
    }
    pub(crate) fn focus_sidebar(&self, right: Div, cx: &Context<Self>) -> Div {
        let layout = notes(self.show());
        let cue = self.cue().notes.trim();
        right.child(
            col()
                .id("focus-notes")
                .overflow_y_scroll()
                .flex_1()
                .min_h_0()
                .bg(theme::chrome(PANEL))
                .p_2()
                .gap_2()
                .child(row().justify_between().child("Notes").child(button(
                    cx,
                    "edit",
                    "Edit slide",
                    Cmd::Page("Edit"),
                )))
                .when(!cue.is_empty(), |d| d.child(short(cue, 8192)))
                .when(!layout.is_empty(), |d| {
                    d.child(div().text_color(theme::chrome(MUTED)).child("Layout"))
                        .child(short(layout, 8192))
                })
                .when(cue.is_empty() && layout.is_empty(), |d| {
                    d.child(
                        div()
                            .text_color(theme::chrome(MUTED))
                            .child("No notes on the selected slide or layout."),
                    )
                }),
        )
    }
    pub(crate) fn focus_panel(&self, main: Div, width: f32, cx: &Context<Self>) -> Div {
        let state = self.focus_mode.list.clone();
        main.child(
            list(
                state,
                cx.processor(move |d, i: usize, _, cx| {
                    d.focus_line(i, width, cx).into_any_element()
                }),
            )
            .size_full(),
        )
    }
    fn focus_line(&self, index: usize, width: f32, cx: &Context<Self>) -> Div {
        let book = &self.focus_mode.book;
        let Some(line) = book.lines.get(index) else {
            return div().h(px(1.));
        };
        let p = self.project();
        let i = match *line {
            Line::Extra { before, slot } => {
                let Some(item) = extras(p, before).get(slot) else {
                    return div().h(px(1.));
                };
                let kind = string(&item["type"]);
                let section = kind == "section";
                let label = short(string(&item["name"]), 180);
                let note = short(string(&item["notes"]).trim(), 1024);
                if kind == "DIVIDER" {
                    return div().h(px(9.)).bg(theme::chrome(PANEL));
                }
                return col()
                    .w_full()
                    .py_2()
                    .px_3()
                    .gap_1()
                    .bg(theme::chrome(PANEL))
                    .border_l_4()
                    .border_color(rgb(color(string(&item["color"]), PINK)))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .child(if section {
                                if label.is_empty() {
                                    "Section".to_string()
                                } else {
                                    label
                                }
                            } else {
                                format!("{}   ·   {} unavailable", label, short(kind, 60))
                            }),
                    )
                    .when(!note.is_empty(), |r| {
                        r.child(div().text_color(theme::chrome(MUTED)).child(note))
                    });
            }
            Line::Heading(i) | Line::Notes(i) | Line::Slides(i, _) => i,
        };
        let Some(s) = p.shows.get(i) else {
            return div().h(px(1.));
        };
        let live = self
            .screen
            .position
            .as_ref()
            .filter(|(key, _)| key == &s.key)
            .map(|(_, n)| *n);
        let selected = i == self.selection.show;
        let mode = self.prefs.mode;
        let r = match *line {
            Line::Heading(_) => {
                let entry = reference(p, s);
                let layout = string(&s.data["layouts"][s.layout()]["name"]);
                let kind = match string(&entry["type"]) {
                    "video" => "Video",
                    "image" => "Image",
                    "audio" => "Audio",
                    "overlay" => "Overlay",
                    _ => layout,
                };
                return row()
                    .w_full()
                    .h(px(38.))
                    .gap_2()
                    .px_2()
                    .bg(theme::chrome(if selected { LIGHT } else { PANEL }))
                    .border_l_4()
                    .border_color(theme::chrome(if selected { PINK } else { DARK }))
                    .child(
                        div()
                            .text_color(theme::chrome(MUTED))
                            .child((i + 1).to_string()),
                    )
                    .child(
                        button(cx, "", short(s.name(), 180), Cmd::Select(i))
                            .flex_1()
                            .min_w_0()
                            .justify_start()
                            .font_weight(FontWeight::BOLD),
                    )
                    .when(width > 350. && !kind.is_empty(), |h| {
                        h.child(
                            div()
                                .max_w(px(width * 0.27))
                                .text_color(theme::chrome(MUTED))
                                .truncate()
                                .child(short(kind, 80)),
                        )
                    })
                    .when(live.is_some(), |h| {
                        h.child(
                            div()
                                .px_1()
                                .bg(theme::chrome(PINK))
                                .text_color(theme::accent_text())
                                .child("LIVE"),
                        )
                    })
                    .child(s.cues.len().to_string());
            }
            Line::Notes(_) => {
                return div()
                    .w_full()
                    .px_3()
                    .py_2()
                    .text_color(theme::chrome(MUTED))
                    .child(short(notes(s), 1024));
            }
            Line::Slides(_, r) => r,
            Line::Extra { .. } => unreachable!(),
        };
        let cols = if mode.tiled() { p.cols.max(1) } else { 1 };
        let cw = ((width - 8.) / cols as f32).floor().max(13.);
        let tw = cw - 10.;
        let mut line = row().w_full().pl(px(4.)).overflow_hidden();
        let Some(sheet) = book.entries.get(i) else {
            return line.h(px(1.));
        };
        let mut grid = dynamic::Grid::new(p, i);
        for &n in sheet.rows.row(r) {
            let Some(original) = s.cues.get(n) else {
                continue;
            };
            let resolved = grid.resolve(n, Some(self));
            let cue = resolved.as_ref().unwrap_or(original);
            let target = Target::new(s, i, n);
            let active = live.is_some_and(|j| {
                j == n
                    || (mode == Mode::Groups
                        && s.cues.get(j).is_some_and(|other| other.index == cue.index))
            });
            let mut card = col()
                .id(SharedString::from(format!("focus-{i}-{n}")))
                .w(px(cw))
                .flex_none()
                .p(px(3.))
                .overflow_hidden()
                .border_2()
                .border_color(theme::chrome(if active {
                    PINK
                } else if selected && n == self.selection.cue {
                    0x67dcff
                } else {
                    DARK
                }))
                .when(cue.disabled, |c| c.opacity(0.4))
                .cursor_pointer()
                .hover(|c| c.bg(theme::chrome(LIGHT)))
                .on_click(cx.listener(move |d, event, w, cx| d.focus_click(&target, event, w, cx)));
            let caption = format!(
                "{}    {}{}",
                n + 1,
                cue.group,
                if cue.delay > 0 { "    ◷" } else { "" }
            );
            if mode.tiled() {
                let simple = mode == Mode::Simple;
                card = card
                    .h(px(tw * 9. / 16. + if simple { 14. } else { 36. }))
                    .child(slide(Some(cue), tw, false, false, &self.fonts))
                    .child(
                        div()
                            .w_full()
                            .h(px(if simple { 2. } else { 24. }))
                            .truncate()
                            .px_1()
                            .text_center()
                            .text_size(px(12.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(cue.accent))
                            .bg(theme::chrome(0x161620))
                            .border_b_2()
                            .border_color(rgb(cue.accent))
                            .when(!simple, |c| c.child(caption)),
                    );
            } else {
                let lyrics = mode == Mode::Lyrics;
                let compact = mode == Mode::Text;
                let h = if compact {
                    54.
                } else if lyrics {
                    114.
                } else {
                    132.
                };
                card = card.h(px(h)).bg(theme::chrome(PANEL)).child(
                    row()
                        .h(px(h - 12.))
                        .gap_2()
                        .overflow_hidden()
                        .child(
                            div()
                                .w(px(96.))
                                .flex_none()
                                .text_color(rgb(cue.accent))
                                .truncate()
                                .child(caption),
                        )
                        .when(mode == Mode::List && cw > 380., |r| {
                            r.child(slide(Some(cue), 170., false, false, &self.fonts))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_size(px(if lyrics { 20. } else { 15. }))
                                .line_height(px(if lyrics { 24. } else { 18. }))
                                .child(if compact {
                                    cue.text.replace('\n', " • ").into()
                                } else {
                                    cue.text.clone()
                                }),
                        ),
                );
            }
            line = line.child(card);
        }
        line
    }
}
