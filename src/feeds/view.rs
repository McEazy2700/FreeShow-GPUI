use super::{Action, Desk, Input as Source, Stage};
use crate::{Cmd, col, row, theme::chrome, ui::button};
use gpui::{Context, Div, FontWeight, Stateful, div, prelude::*, px};
use gpui_component::input::Input;

fn control(cx: &Context<Desk>, label: &'static str, a: Action) -> Stateful<Div> {
    button(cx, "", label, Cmd::Feed(a))
        .rounded_sm()
        .bg(chrome(0x343949))
}
fn bar() -> Div {
    row().flex_wrap().gap_2().flex_none()
}
fn note(s: impl Into<String>) -> Div {
    div()
        .text_color(chrome(0xbcbccc))
        .text_sm()
        .flex_none()
        .child(s.into())
}
impl Desk {
    pub(crate) fn text_feed_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        use Action::*;
        let mut list = col()
            .id("feed-items")
            .size_full()
            .overflow_y_scroll()
            .gap_3()
            .p_3();
        list = list.child(
            bar()
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(chrome(0xff54b0))
                        .child("Text and RSS feeds"),
                )
                .child(div().flex_1())
                .child(button(cx, "back", "Show", Cmd::Page("Show"))),
        );
        let p = &self.feeds;
        if self.locked {
            return main.child(list.child("Unlock output to change sources."));
        }
        let cancel = control(cx, "Cancel", Cancel);
        match &p.stage {
            Stage::List => {
                list=list.child(bar().child(control(cx,"Add source",Add).bg(chrome(0x733159))).child(note(format!("{} of 16 fields",p.entries.len()))))
                    .child(note("Copy a field into a slide, overlay or stage label. All projects opened this session can display it. Remove private fields before opening another project."))
                    .child(note("Use {txt_notice#2} for the second line of a field named Notice. Lock or Clear all stops automatic updates and retains the last text."));
                for (i, entry) in p.entries.iter().enumerate() {
                    let state = if entry.warning {
                        "Refresh failed • stopped".into()
                    } else if let Some((time, _)) = entry.auto {
                        format!("Live • every {} s", time.as_secs())
                    } else {
                        "Manual".into()
                    };
                    list = list.child(
                        col()
                            .flex_none()
                            .gap_2()
                            .rounded_md()
                            .bg(chrome(0x242832))
                            .p_3()
                            .child(
                                bar()
                                    .child(format!("{{{}}}", entry.source.config.key))
                                    .child(note(entry.source.label()))
                                    .child(note(state)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .child(entry.rows[0].chars().take(256).collect::<String>()),
                            )
                            .child(
                                bar()
                                    .child(control(cx, "Copy field", Copy(i)))
                                    .child(control(cx, "Review refresh", Refresh(i)))
                                    .child(control(
                                        cx,
                                        if entry.auto.is_some() {
                                            "Stop auto"
                                        } else {
                                            "Auto refresh…"
                                        },
                                        Period(i),
                                    ))
                                    .child(control(cx, "Remove…", Remove(i))),
                            ),
                    );
                }
            }
            Stage::Form(f) => {
                list = list
                    .child(note("Field name"))
                    .child(Input::new(&f.name))
                    .child(note(
                        "Separator • leave blank for line breaks in text or a vertical bar in RSS",
                    ))
                    .child(Input::new(&f.divider))
                    .child(bar().child(control(cx, "Choose .txt…", File)).child(cancel))
                    .child(note(
                        "Or enter an HTTPS address. You can check the host before connecting.",
                    ))
                    .child(Input::new(&f.url))
                    .child(
                        bar()
                            .child(control(cx, "Review online text", Address(false)))
                            .child(control(cx, "Review RSS", Address(true)))
                            .child(note("Headlines"))
                            .child(div().w(px(74.)).child(Input::new(&f.count))),
                    );
            }
            Stage::Picking | Stage::Busy => {
                list = list.child("Waiting for source…").child(bar().child(cancel))
            }
            Stage::Confirm(source) => {
                let local = matches!(source.input, Source::File(_));
                list = list
                    .child(note(if local {
                        "Read this local file once"
                    } else {
                        "Send the full HTTPS address to this host once"
                    }))
                    .child(source.label())
                    .child(format!("Field {{{}}}", source.config.key))
                    .child(note("You will see the text privately before publishing."))
                    .child(
                        bar()
                            .child(control(
                                cx,
                                if local {
                                    "Read preview"
                                } else {
                                    "Download preview"
                                },
                                Read,
                            ))
                            .child(cancel),
                    );
            }
            Stage::Review(source, rows, page) => {
                list=list.child(format!("Review {{{}}} • {}",source.config.key,source.label()))
                    .child(note("Publish updates all matching fields immediately. Links and content remain in memory until removed or the application closes."))
                    .child(bar().child(control(cx,"Publish text",Publish).bg(chrome(0x733159))).child(cancel)
                        .when(*page>0,|d|d.child(control(cx,"Previous",Browse(false))))
                        .when(rows.len()>1+(page+1)*12,|d|d.child(control(cx,"Next",Browse(true))))
                        .child(note(format!("{} rows",rows.len()-1))));
                for (i, line) in rows.iter().enumerate().skip(1 + page * 12).take(12) {
                    list = list.child(div().flex_none().text_sm().child(format!("{i}    {line}")));
                }
            }
            Stage::Auto(i) => {
                let source = &p.entries[*i].source;
                list=list.child(format!("Automatic refresh • {}",source.label()))
                    .child(note("Future changes will go directly to the audience without review. Remote sources contact this host on each refresh. Stop updates here, with Lock or with Clear all."))
                    .child(bar().when(matches!(source.input,Source::File(_)),|b|b.child(control(cx,"Every 3 s",Confirm(*i,3))))
                        .child(control(cx,"Every 15 s",Confirm(*i,15))).child(control(cx,"Every minute",Confirm(*i,60)))
                        .child(control(cx,"Every 5 min",Confirm(*i,300))).child(cancel));
            }
            Stage::Delete(i) => {
                list=list.child(format!("Remove {{{}}} from this session?",p.entries[*i].source.config.key))
                    .child(note("Slides using this field will immediately return to saved values or fallback text."))
                    .child(bar().child(control(cx,"Remove field",Forget(*i))).child(cancel));
            }
        }
        main.child(list)
    }
}
