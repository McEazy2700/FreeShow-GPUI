use super::*;
use crate::{Input, col, row, theme::chrome, ui::button};
use gpui::{Div, div, prelude::*, px};

impl Desk {
    pub(crate) fn quick_panel(&self, main: Div, width: f32, cx: &Context<Self>) -> Div {
        let Some(d) = &self.quick else { return main };
        let press = |icon: &str, label: &'static str, a| button(cx, icon, label, Cmd::Quick(a));
        let mut panel = main.p_2().gap_2();
        if d.busy {
            return panel.child("Building slide preview…");
        }
        let mut header = row()
            .flex_none()
            .gap_2()
            .flex_wrap()
            .child(if d.source.is_none() {
                "New show from text"
            } else {
                "Quick edit"
            });
        if d.discard {
            header = header
                .child("Discard this draft?")
                .child(press("back", "Keep editing", Action::Back))
                .child(press("delete", "Discard changes", Action::ConfirmDiscard));
            return panel.child(header);
        }
        if let Some(review) = &d.preview {
            let s = &review.show;
            let pages = s.cues.len().div_ceil(18).max(1);
            let page = d.page.min(pages - 1);
            let stale = d
                .source
                .as_ref()
                .is_some_and(|old| !self.project().shows.iter().any(|s| Arc::ptr_eq(old, s)));
            header = header
                .child(press("back", "Edit text", Action::Back))
                .when(!stale, |v| {
                    v.child(
                        press(
                            "save",
                            if d.source.is_none() {
                                "Create show"
                            } else {
                                "Apply changes"
                            },
                            Action::Apply(false),
                        )
                        .bg(chrome(0x343a49)),
                    )
                })
                .when(d.source.is_some(), |v| {
                    v.child(press("duplicate", "Save as copy", Action::Apply(true)))
                });
            panel = panel
                .child(header)
                .child(div().truncate().child(s.name().to_owned()))
                .child(
                    row()
                        .flex_wrap()
                        .gap_1()
                        .child(format!(
                            "{} slides   •   {} groups   •   {} linked repeats",
                            s.cues.len(),
                            s.groups.len(),
                            review.links
                        ))
                        .when(pages > 1, |v| {
                            v.child(press("previous", "", Action::Page(page.saturating_sub(1))))
                                .child(format!("{} / {pages}", page + 1))
                                .child(press("next", "", Action::Page((page + 1).min(pages - 1))))
                        }),
                )
                .when(stale, |v| {
                    v.child("Source changed. Save a separate copy to keep your draft.")
                })
                .when(review.removed > 0, |v| {
                    v.child(div().text_color(chrome(0xffcd75)).child(format!(
                        "{} group occurrences removed from this layout",
                        review.removed
                    )))
                })
                .when(review.forks > 0, |v| {
                    v.child(format!(
                        "{} groups separated to preserve other uses",
                        review.forks
                    ))
                });
            let w = ((width - 55.) / if width > 680. { 3. } else { 2. }).clamp(100., 310.);
            return panel.child(
                col()
                    .id("quick-preview")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(
                        row().flex_wrap().gap_2().flex_none().children(
                            s.cues
                                .iter()
                                .enumerate()
                                .skip(page * 18)
                                .take(18)
                                .map(|(i, c)| {
                                    col()
                                        .w(px(w))
                                        .gap_1()
                                        .child(
                                            div().text_color(gpui::rgb(c.accent)).truncate().child(
                                                format!(
                                                    "{}    {}{}",
                                                    i + 1,
                                                    c.group,
                                                    if c.disabled {
                                                        "   •   Skipped"
                                                    } else {
                                                        ""
                                                    }
                                                ),
                                            ),
                                        )
                                        .child(crate::screen::slide(
                                            Some(c),
                                            w,
                                            false,
                                            false,
                                            &self.fonts,
                                        ))
                                        .when(!c.notes.is_empty(), |v| {
                                            v.child(
                                                div()
                                                    .truncate()
                                                    .text_color(chrome(0xbcbccc))
                                                    .child(format!("Notes  •  {}", c.notes)),
                                            )
                                        })
                                }),
                        ),
                    ),
            );
        }
        header = header
            .child(div().min_w(px(135.)).flex_1().child(Input::new(&d.title)))
            .child(press("close", "Cancel", Action::Discard))
            .child(press("show", "Review slides", Action::Review).bg(chrome(0x343a49)));
        let current = d.mode.as_ref().map_or(0, |p| p.0);
        let groups = row()
            .id("quick-groups")
            .overflow_x_scroll()
            .gap_1()
            .flex_none()
            .children(self.groups.rules.groups.iter().map(|g| {
                let label = g.label();
                button(cx, "add", label.clone(), Cmd::Quick(Action::Insert(label)))
                    .text_color(gpui::rgb(g.rgb()))
            }));
        let tools = row()
            .id("quick-tools")
            .overflow_x_scroll()
            .gap_1()
            .flex_none()
            .child(div().w(px(105.)).child(Input::new(&d.find)))
            .child(div().w(px(128.)).child(Input::new(&d.replace)))
            .child(press("", "Replace all", Action::Replace))
            .child(press("", "A−", Action::Zoom(-2)))
            .child(press("", "A+", Action::Zoom(2)))
            .child(press("", "Chords −1", Action::Transpose(-1)))
            .child(press("", "Chords +1", Action::Transpose(1)));
        panel.child(header)
            .when(d.boxes>1,|v|v.child(row().id("quick-boxes").overflow_x_scroll().gap_1().flex_none().children((0..=d.boxes).map(|i|{
                button(cx,"",if i==0{"All boxes".into()}else{format!("Box {i}")},Cmd::Quick(Action::FocusBox(i))).when(i==current,|v|v.bg(chrome(0x343a49)))
            }))))
            .when(current==0,|v|v.child(groups))
            .child(tools)
            .child(div().flex_1().min_h_0().child(Input::new(&d.body).h_full().text_size(px(d.zoom as f32))))
            .child(div().text_color(chrome(0xbcbccc)).text_size(px(12.)).child(if current==0{
                "[Group] starts a section. A blank line adds a slide. Use [#1] and [#2:es] for text boxes, --- on its own line for notes, and x2 for a linked repeat."
            }else{"Edit this text box across slides. Leave [#0] where the box is absent. Switch to All boxes before rearranging slides."}))
    }
}
