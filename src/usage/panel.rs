use super::{
    Action, Format, PER_PAGE, Panel,
    model::{Entry, LIMIT},
};
use crate::{Cmd, Desk, col, row, theme::chrome, ui::button};
use gpui::{Context, Div, FontWeight, Stateful, div, prelude::*, px};
use gpui_component::input::Input;

const MUTED: u32 = 0xbcbccc;
const SURFACE: u32 = 0x242832;
const ACTIVE: u32 = 0x206452;
const PINK: u32 = 0xff54b0;

fn choice(cx: &Context<Desk>, name: &'static str, action: Action) -> Stateful<Div> {
    button(cx, "", name, Cmd::Usage(action)).bg(chrome(0x343c4e))
}
fn group() -> Div {
    row().flex_wrap().gap_1().flex_none()
}
fn note(s: impl Into<String>) -> Div {
    div().text_color(chrome(MUTED)).child(s.into())
}
fn pair(primary: impl Into<String>, secondary: impl Into<String>) -> Div {
    col()
        .min_w_0()
        .flex_1()
        .child(div().truncate().child(primary.into()))
        .child(note(secondary).truncate().text_size(px(12.)))
}
fn line(e: &Entry, count: Option<usize>) -> Div {
    let stamp = e.local_time();
    let artist = ["author", "artist", "composer"]
        .into_iter()
        .map(|k| e.field(k))
        .find(|v| !v.is_empty())
        .unwrap_or("—");
    let number = e.field("CCLI");
    row()
        .bg(chrome(SURFACE))
        .h(px(49.))
        .gap_2()
        .px_2()
        .flex_none()
        .when_some(count, |d, n| {
            d.child(
                div()
                    .w(px(52.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(chrome(PINK))
                    .child(format!("{n}×")),
            )
        })
        .child(
            div().w(px(104.)).child(pair(
                stamp.format("%Y-%m-%d").to_string(),
                stamp
                    .format(crate::welcome::clock::pattern(true))
                    .to_string(),
            )),
        )
        .child(pair(&e.name, artist))
        .child(pair(
            e.field("title"),
            if number.is_empty() {
                e.field("copyright").to_string()
            } else {
                format!("CCLI {number}")
            },
        ))
}
impl Panel {
    fn history_controls(&self, cx: &Context<Desk>) -> Div {
        use Action::*;
        let mut actions = group()
            .child(choice(
                cx,
                if self.archived {
                    "Current log"
                } else {
                    "View archive"
                },
                ArchiveView,
            ))
            .child(choice(
                cx,
                if self.summary {
                    "Chronology"
                } else {
                    "Song totals"
                },
                Totals,
            ));
        if !self.results.is_empty() {
            actions = actions
                .child(choice(cx, "Export JSON", Export(Format::Json)))
                .child(choice(cx, "Export CSV", Export(Format::Csv)))
                .child(choice(cx, "Totals CSV", Export(Format::Totals)));
        }
        if !self.enabled && !self.memory {
            actions = actions.child(choice(cx, "Import JSON…", Import));
            if !self.source().is_empty() {
                let op = if self.archived { Restore } else { Archive };
                let replace = self.log.all.len() + self.log.archive.len() > LIMIT;
                let label = match (self.archived, self.confirm == Some(op), replace) {
                    (true, false, _) => "Restore log",
                    (true, true, _) => "Restore all entries?",
                    (false, false, _) => "Archive & reset",
                    (false, true, true) => "Replace exported archive?",
                    (false, true, false) => "Archive entire log?",
                };
                actions = actions.child(choice(cx, label, op));
                if self.confirm == Some(op) {
                    actions = actions.child(choice(cx, "Cancel", Cancel));
                }
            }
        }
        actions
    }
}
impl Desk {
    pub(crate) fn usage_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        if !self.usage.enabled
            && !self
                .usage
                .writer
                .as_ref()
                .is_some_and(super::Writer::failed)
        {
            return head;
        }
        let failed = self
            .usage
            .writer
            .as_ref()
            .is_some_and(super::Writer::failed);
        head.child(
            button(
                cx,
                "",
                if failed {
                    "Log unsaved"
                } else {
                    "Logging songs"
                },
                Cmd::Page("Usage"),
            )
            .h_full()
            .bg(chrome(if failed { 0x852d43 } else { ACTIVE })),
        )
    }
    pub(crate) fn usage_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        use Action::*;
        let p = &self.usage;
        let mut body = col()
            .id("usage-panel")
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .gap_2()
            .child(
                group()
                    .child(button(cx, "back", "Settings", Cmd::Page("Settings")))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(19.))
                            .child("Song usage"),
                    ),
            );
        if p.loading {
            return main.child(body.child(note("Reading local history…")));
        }
        if p.writer.is_none() && !p.memory {
            return main.child(
                body.child(note(p.error.clone()))
                    .child(choice(cx, "Retry", RetryOpen)),
            );
        }
        body=body.child(note("Logs text shows when a live audience window paints them. Use Rehearsal during practice. History stays in this profile. Lyrics and notes are excluded."));
        if p.memory {
            body = body.child(note(
                "Memory only. Export any unsaved entries before closing the app.",
            ));
        } else {
            let permitted = p.permission == Some(self.api_generation()) && self.api_running();
            body = body.child(
                group()
                    .child(
                        choice(
                            cx,
                            if p.enabled {
                                "Pause logging"
                            } else {
                                "Log this session"
                            },
                            Toggle,
                        )
                        .bg(chrome(if p.enabled {
                            ACTIVE
                        } else {
                            0x343c4e
                        })),
                    )
                    .child(choice(cx, "Rehearsal", Rehearsal).bg(chrome(
                        if !p.enabled && !permitted {
                            ACTIVE
                        } else {
                            0x343c4e
                        },
                    )))
                    .child(choice(
                        cx,
                        if p.songs_only {
                            "Songs only"
                        } else {
                            "All text shows"
                        },
                        Scope,
                    ))
                    .when(self.api_running(), |d| {
                        d.child(choice(
                            cx,
                            if permitted {
                                "Revoke API control"
                            } else {
                                "Allow this API session"
                            },
                            AllowApi,
                        ))
                    }),
            );
            if permitted {
                body = body.child(note(
                    "The local API can pause or resume logging. Rehearsal revokes this permission.",
                ));
            }
            if p.songs_only {
                body = body.child(note(
                    "Includes category song, CCLI, composer, artist, key or a Chorus group.",
                ));
            }
            if p.writer.as_ref().is_some_and(super::Writer::failed) {
                body=body.child(note("Disk write failed. Check storage and retry, or export the log before leaving."))
                    .child(group().child(choice(cx,"Retry save",Retry)).child(choice(cx,if p.confirm==Some(KeepInMemory){"Stop saving until restart?"}else{"Keep in memory"},KeepInMemory)));
            }
        }
        let archive = p.log.archive.len();
        body=body.child(note(format!("Current {} / {LIMIT}    •    Archive {archive} / {LIMIT}    •    Oldest entries rotate into the archive.",p.log.all.len())));
        if let Some([q, from, to]) = &p.fields {
            body = body.child(
                group()
                    .child(div().w(px(235.)).child(Input::new(q)))
                    .child(div().w(px(158.)).child(Input::new(from)))
                    .child(div().w(px(158.)).child(Input::new(to)))
                    .child(choice(cx, "Apply filter", Filter))
                    .child(choice(cx, "Reset filters", ResetFilter)),
            );
        }
        if let Some(items) = &p.importing {
            body = body
                .child(note(format!(
                    "Import {} entries? Exact repeats will be skipped. First entry • {}",
                    items.len(),
                    items.front().map_or("", |r| &r.name)
                )))
                .child(
                    group()
                        .child(choice(cx, "Import entries", Accept))
                        .child(choice(cx, "Cancel", Cancel)),
                );
        } else if p.busy {
            body = body.child(note("Waiting for file…"));
        } else {
            body = body.child(p.history_controls(cx));
        }
        let total = if p.summary {
            p.totals.len()
        } else {
            p.results.len()
        };
        let pages = total.div_ceil(PER_PAGE).max(1);
        let page = p.page.min(pages - 1);
        let caption = format!(
            "{}   •   {} uses   •   {} titles   •   Page {} / {pages}",
            if p.archived { "Archive" } else { "Current" },
            p.results.len(),
            p.totals.len(),
            page + 1
        );
        body = body.child(
            group()
                .child(div().text_color(chrome(PINK)).child(caption))
                .when(page > 0, |d| {
                    d.child(choice(cx, "Previous", Page(page.saturating_sub(1))))
                })
                .when(page + 1 < pages, |d| {
                    d.child(choice(cx, "Next", Page(page + 1)))
                }),
        );
        if total == 0 {
            body = body.child(note("No entries match this view."));
        }
        for i in page * PER_PAGE..((page + 1) * PER_PAGE).min(total) {
            body = body.child(if p.summary {
                line(&p.totals[i].0, Some(p.totals[i].1))
            } else {
                line(&p.results[i], None)
            });
        }
        main.child(body)
    }
}
