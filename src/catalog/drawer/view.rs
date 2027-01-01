use super::*;
use crate::{col, row, theme::chrome, ui::button};
use gpui::{ClickEvent, Div, IntoElement, Render, Stateful, div, prelude::*, px, uniform_list};
use gpui_component::input::Input;
const DARK: u32 = 0x191923;
const PANEL: u32 = 0x242832;
const MUTED: u32 = 0xbcbccc;
const SELECTED: u32 = 0x254760;
const ACCENT: u32 = 0xff63b1;

#[derive(Clone)]
pub(crate) struct Dragging(pub u64, pub usize, String);
impl Render for Dragging {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .h(px(34.))
            .max_w(px(280.))
            .truncate()
            .px_2()
            .bg(chrome(DARK))
            .text_color(chrome(ACCENT))
            .child(self.2.clone())
    }
}
fn action(
    cx: &Context<Desk>,
    symbol: &str,
    name: impl crate::locale::ButtonLabel,
    a: Action,
) -> Stateful<Div> {
    button(cx, symbol, name, Cmd::Pool(a)).px_1().gap_1()
}
impl Desk {
    pub(crate) fn pool_controls(&self, mut controls: Div, cx: &Context<Self>) -> Div {
        if self.pool.active() {
            controls = controls.child(action(cx, "back", "Project", Action::Current));
        }
        if !matches!(self.pool.source, Some(Source::Library(_))) {
            controls = controls.child(action(cx, "shows", "All shows", Action::Library));
        }
        if self.pool.copied() {
            controls = controls
                .child(action(cx, "duplicate", "Copied", Action::Recall))
                .child(action(cx, "close", "", Action::Clear));
        }
        controls
    }
    pub(crate) fn pool_panel(
        &self,
        width: f32,
        h: f32,
        bar: Stateful<Div>,
        controls: Div,
        cx: &Context<Self>,
    ) -> Div {
        let mut controls = self.pool_controls(controls, cx);
        let pane = col().flex_none().h(px(h)).bg(chrome(PANEL)).child(bar);
        let p = &self.pool;
        let Some(s) = &p.source else {
            return pane
                .child(controls)
                .child(div().p_3().child("Loading shows…"));
        };
        let count = p.results.marked.len();
        let total = p.results.ids.len();
        if width < 1080.
            && let Some(q) = p.query()
        {
            controls = controls.child(div().w(px(160.)).flex_none().child(Input::new(q)));
        }
        controls = controls
            .child(
                div()
                    .max_w(px(165.))
                    .truncate()
                    .text_color(chrome(ACCENT))
                    .child(s.name().to_owned()),
            )
            .child(action(cx, "", p.options.filter.label(), Action::Filter).bg(chrome(PANEL)))
            .child(action(cx, "", p.options.sort.label(), Action::Cycle))
            .child(action(
                cx,
                if p.options.reverse ^ p.options.sort.time_index().is_some() {
                    "down"
                } else {
                    "up"
                },
                "",
                Action::Reverse,
            ))
            .child(action(
                cx,
                "",
                if count == total && total != 0 {
                    "Deselect"
                } else {
                    "Select all"
                },
                Action::SelectAll,
            ))
            .child(div().text_color(chrome(MUTED)).whitespace_nowrap().child(
                if p.search.is_some() {
                    "Searching…".to_owned()
                } else {
                    format!("{count} / {total}")
                },
            ))
            .when(count > 0 && !p.options.archived, |d| {
                d.child(
                    action(
                        cx,
                        "add",
                        if p.busy {
                            "Adding…"
                        } else {
                            "Add to project"
                        },
                        Action::Add(None),
                    )
                    .bg(chrome(DARK)),
                )
            })
            .when(matches!(s, Source::Library(_)), |d| {
                let mut d = d.child(button(cx, "folder", "Library", Cmd::Page("Library")));
                if count != 0 && !p.busy && !self.catalog.busy && !self.locked {
                    let on = !p.options.archived;
                    let label = match (on, p.confirm) {
                        (true, false) => "Archive",
                        (true, true) => "Confirm archive",
                        (false, false) => "Restore",
                        (false, true) => "Confirm restore",
                    };
                    d = d.child(action(
                        cx,
                        "",
                        label,
                        Action::SetArchive(p.choice, on, p.confirm),
                    ));
                    if p.confirm {
                        d = d.child(action(cx, "close", "Cancel", Action::CancelArchive));
                    } else if self.api_running() && self.library_archive_target().is_some() {
                        d = d.child(action(
                            cx,
                            "",
                            self.archive_access_label(crate::api::archive::Source::Show, on),
                            Action::ArchiveAccess(p.choice),
                        ));
                    }
                }
                d.child(action(
                    cx,
                    "",
                    if p.options.archived {
                        "Back to shows"
                    } else {
                        "Archived shows"
                    },
                    Action::Archived,
                ))
            });
        let pane = pane.child(controls.id("source-controls").overflow_x_scroll());
        if total == 0 && p.search.is_none() {
            return pane.child(
                div()
                    .p_3()
                    .text_color(chrome(MUTED))
                    .child(if p.options.archived { "No matching archived copies. Private shows and archived categories are in Library." } else { "No matching shows" }),
            );
        }
        let list = uniform_list(
            "source-shows",
            total,
            cx.processor(|d, range: std::ops::Range<usize>, _, cx| {
                let p = &d.pool;
                let rev = p.revision;
                let archived = p.options.archived;
                range
                    .filter_map(|pos| {
                        let s = p.source.as_ref()?;
                        let e = s.entry(*p.results.ids.get(pos)?)?;
                        let count = p.results.marked.len();
                        let selected = p.results.marked.contains(&pos);
                        let name = if count > 1 && selected {
                            format!("{count} shows")
                        } else {
                            e.title.clone()
                        };
                        let when = p.options.sort.time_index().and_then(|i| {
                            let ms = e.timestamps[i];
                            if ms <= 0 {
                                return None;
                            }
                            chrono::DateTime::from_timestamp_millis(ms)
                                .map(|t| t.format("%Y-%m-%d").to_string())
                        });
                        let title = format!(
                            "{}{}{}",
                            if e.favorite { "★   " } else { "" },
                            if e.locked { "🔒  " } else { "" },
                            e.title
                        );
                        Some(
                            row()
                                .h(px(32.))
                                .w_full()
                                .bg(chrome(if selected { SELECTED } else { DARK }))
                                .child(
                                    row()
                                        .id(("pool-item", pos))
                                        .h_full()
                                        .px_3()
                                        .flex_1()
                                        .min_w_0()
                                        .cursor_pointer()
                                        .hover(|v| {
                                            v.bg(chrome(if selected { 0x305d80 } else { 0x303848 }))
                                        })
                                        .child(
                                            div()
                                                .w(px(32.))
                                                .text_color(chrome(ACCENT))
                                                .child(if selected { "✓" } else { "" }),
                                        )
                                        .when(!e.number.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .w(px(62.))
                                                    .text_color(chrome(ACCENT))
                                                    .truncate()
                                                    .child(e.number.clone()),
                                            )
                                        })
                                        .child(div().flex_1().min_w_0().truncate().child(title))
                                        .when_some(when, |d, t| {
                                            d.child(
                                                div()
                                                    .w(px(100.))
                                                    .text_color(chrome(MUTED))
                                                    .child(t),
                                            )
                                        })
                                        .child(
                                            div()
                                                .w(px(200.))
                                                .truncate()
                                                .text_color(chrome(MUTED))
                                                .child(e.author.clone()),
                                        )
                                        .child(
                                            div()
                                                .w(px(148.))
                                                .truncate()
                                                .text_color(chrome(ACCENT))
                                                .child(s.category(e)),
                                        )
                                        .child(
                                            div()
                                                .w(px(88.))
                                                .text_color(chrome(MUTED))
                                                .child(format!("{} slides", e.count)),
                                        )
                                        .on_click(cx.listener(move |d, e: &ClickEvent, w, cx| {
                                            let mut m = e.modifiers();
                                            if let ClickEvent::Mouse(ev) = e {
                                                m.control |= ev.down.modifiers.control;
                                                m.platform |= ev.down.modifiers.platform;
                                                m.shift |= ev.down.modifiers.shift;
                                            }
                                            let a = if !archived && e.click_count() == 2 {
                                                Action::Add(Some(pos))
                                            } else {
                                                Action::Pick(
                                                    rev,
                                                    pos,
                                                    m.control || m.platform,
                                                    m.shift,
                                                )
                                            };
                                            d.handle(Cmd::Pool(a), w, cx)
                                        }))
                                        .when(!archived, |d| {
                                            d.on_drag(Dragging(rev, pos, name), |info, _, _, cx| {
                                                cx.new(|_| info.clone())
                                            })
                                        }),
                                )
                                .when(!archived, |d| {
                                    d.child(action(cx, "add", "Add", Action::Add(Some(pos))).mr_2())
                                })
                                .when(archived, |d| {
                                    d.child(
                                        div().text_color(chrome(MUTED)).mr_2().child("Archived"),
                                    )
                                }),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(p.scroll.clone())
        .flex_1();
        pane.child(list)
    }
}
