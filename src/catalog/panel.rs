use super::{Action, Cmd, Context, Desk, PAGE};
use crate::{Input, col, row, ui::button};
use gpui::{Div, div, prelude::*, px};
const PINK: u32 = 0xf0008c;
const CARD: u32 = 0x242832;
const MUTED: u32 = 0xbcbccc;
impl Desk {
    pub(crate) fn catalog_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        if self.migration_visible() {
            return self.migration_panel(main, cx);
        }
        if let Some(view) = self.duplicate_panel(cx) {
            return main.child(view);
        }
        let c = &self.catalog;
        let cmd = |icon: &str, label: &'static str, a| button(cx, icon, label, Cmd::Catalog(a));
        let header = row()
            .flex_wrap()
            .gap_2()
            .p_2()
            .bg(crate::theme::chrome(CARD))
            .child(button(cx, "back", "Project", Cmd::Page("Show")))
            .child("Show library")
            .child(cmd("import", "Copy library folder", Action::Import))
            .child(button(
                cx,
                "import",
                "Import songbooks…",
                Cmd::Open("Songbooks"),
            ))
            .child(self.migration_buttons(cx))
            .child(cmd("refresh", "Reload", Action::Refresh))
            .when_some(c.title.as_ref(), |v, name| {
                v.child(div().w(px(156.)).child(Input::new(name)))
                    .child(cmd("add", "Create", Action::Create))
            })
            .when(c.busy, |v| v.child("Working…"));
        let mut area = col()
            .id("catalog-content")
            .flex_1()
            .overflow_y_scroll()
            .p_3()
            .gap_2();
        if !c.sources.is_empty() {
            area = area.child(
                row()
                    .id("catalog-sources")
                    .overflow_x_scroll()
                    .gap_1()
                    .flex_none()
                    .children(c.sources.iter().enumerate().map(|(i, (dir, name))| {
                        button(
                            cx,
                            "folder",
                            format!("{} · {}", i + 1, name),
                            Cmd::Catalog(Action::Collection(i)),
                        )
                        .when(c.book.as_ref().is_some_and(|b| b.dir == *dir), |v| {
                            v.bg(crate::theme::chrome(CARD))
                        })
                    })),
            );
        }
        let Some(b) = &c.book else {
            return main.child(header).child(area
            .child("Choose the FreeShow data folder containing Shows and Config, or the Shows folder itself.")
            .child("Shows and related settings are copied into a separate library. Local media stays linked to its current files.")
            .child("Songbooks • EasyWorship (SongWords.db with Songs.db), OpenLP, SoftProjector, VideoPsalm, SongBeamer, EasySlides, Quelea, MediaShout, VerseView or labeled lyric text."));
        };
        area = area.child(
            div()
                .truncate()
                .text_color(crate::theme::chrome(MUTED))
                .child(format!(
                    "{} shows  •  {} projects  •  {} skipped  •  {}",
                    b.entries.len(),
                    b.plans.len(),
                    b.skipped,
                    b.source.display()
                )),
        );
        if c.zip_review
            .as_ref()
            .is_some_and(|reviewed| std::sync::Arc::ptr_eq(reviewed, b))
        {
            let private = b.entries.iter().filter(|e| e.private).count();
            let archive = b.entries.iter().filter(|e| e.archived).count();
            return main.child(header).child(area
                .child(format!("Back up the saved library “{}”?",b.name))
                .child(format!("All {} shows, including {private} private and {archive} archived, plus {} projects and related settings.",b.entries.len(),b.plans.len()))
                .child("Contains notes, actions and linked file paths. Check private content before sharing. Skipped documents, unsaved service edits, media files and machine settings are excluded.")
                .child(row().gap_2().child(cmd("export","Save new ZIP…",Action::ZipWrite)).child(cmd("back","Cancel",Action::ZipCancel))));
        }
        if c.preview.is_none() && !b.entries.is_empty() {
            area = area.child(
                row()
                    .flex_none()
                    .gap_2()
                    .child(cmd("export", "Back up library…", Action::ZipReview))
                    .when(!c.filter.service, |r| {
                        r.child(cmd(
                            "duplicate",
                            "Review duplicates…",
                            Action::Duplicates(super::duplicates::Action::Start),
                        ))
                    }),
            );
        }
        if let Some((i, selected)) = &c.preview {
            let mut actions = row()
                .gap_2()
                .flex_wrap()
                .child(cmd("back", "Library", Action::Back));
            if selected.service {
                actions = actions.child(
                    cmd("folder", "Open service copy", Action::OpenService)
                        .bg(crate::theme::chrome(CARD)),
                );
            } else {
                actions = actions
                    .child(
                        cmd("add", "Add to project", Action::Add(false))
                            .bg(crate::theme::chrome(CARD)),
                    )
                    .child(cmd("edit", "Edit copy", Action::Add(true)))
                    .child(cmd("export", "Export show", Action::Export(false)));
            }
            area = area.child(actions.child(cmd("export", "Export project", Action::Export(true))));
            for note in selected.notes.iter().take(4) {
                area = area.child(
                    div()
                        .text_color(crate::theme::chrome(0xffcd75))
                        .truncate()
                        .child(note.clone()),
                );
            }
            if selected.service {
                area = area
                    .child(
                        div()
                            .text_size(px(18.))
                            .child(selected.project.name.clone()),
                    )
                    .child(
                        "Opening archives your current service. Media stays linked to local files.",
                    )
                    .children(
                        selected
                            .project
                            .shows
                            .iter()
                            .take(75)
                            .enumerate()
                            .map(|(i, s)| {
                                row().gap_2().child(format!(
                                    "{}.  {}   ·   {} slides",
                                    i + 1,
                                    s.name(),
                                    s.cues.len()
                                ))
                            }),
                    );
            } else {
                let e = &b.entries[*i];
                area = area.child(
                    row()
                        .flex_wrap()
                        .gap_1()
                        .child(cmd(
                            "",
                            if e.favorite {
                                "★ Favorite"
                            } else {
                                "☆ Favorite"
                            },
                            Action::Favorite,
                        ))
                        .child(cmd(
                            "",
                            if e.archived { "Restore" } else { "Archive" },
                            Action::Archive,
                        ))
                        .child(format!("{} slides  •  {}", e.count, e.author)),
                );
                if e.locked {
                    area = area.child("Locked show");
                } else if let Some(name) = &c.name {
                    area = area.child(
                        row()
                            .gap_2()
                            .flex_wrap()
                            .child(div().w(px(235.)).child(Input::new(name)))
                            .when_some(c.new_category.as_ref(), |v, f| {
                                v.child(div().w(px(180.)).child(Input::new(f)))
                            })
                            .child(cmd("save", "Save name and category", Action::Rename)),
                    );
                    area = area.child(
                        row()
                            .id("catalog-change-category")
                            .overflow_x_scroll()
                            .flex_none()
                            .gap_1()
                            .children(
                                std::iter::once("")
                                    .chain(b.categories.keys().map(String::as_str))
                                    .enumerate()
                                    .map(|(i, key)| {
                                        button(
                                            cx,
                                            "",
                                            b.category(key),
                                            Cmd::Catalog(Action::Category(i)),
                                        )
                                        .when(
                                            c.category == i,
                                            |v| {
                                                v.bg(crate::theme::chrome(CARD))
                                                    .text_color(crate::theme::chrome(PINK))
                                            },
                                        )
                                    }),
                            ),
                    );
                }
                area = area.child(
                    row().flex_wrap().flex_none().gap_2().children(
                        selected
                            .show()
                            .cues
                            .iter()
                            .take(24)
                            .enumerate()
                            .map(|(i, cue)| {
                                col()
                                    .child(crate::screen::slide(
                                        Some(cue),
                                        188.,
                                        false,
                                        false,
                                        &self.fonts,
                                    ))
                                    .child(div().w(px(188.)).truncate().child(format!(
                                        "{}    {}",
                                        i + 1,
                                        cue.group
                                    )))
                            }),
                    ),
                );
            }
            return main.child(header).child(area);
        }
        area = area.child(
            row()
                .gap_1()
                .flex_wrap()
                .child(
                    cmd("shows", "Shows", Action::Services(false))
                        .when(!c.filter.service, |v| v.bg(crate::theme::chrome(CARD))),
                )
                .child(
                    cmd("folder", "Projects", Action::Services(true))
                        .when(c.filter.service, |v| v.bg(crate::theme::chrome(CARD))),
                )
                .child(cmd("save", "Save current show as copy", Action::SaveCopy))
                .child(
                    cmd("", "Archived and private", Action::History)
                        .when(c.filter.history, |v| v.bg(crate::theme::chrome(CARD))),
                ),
        );
        if c.filter.service {
            area = area.child(self.migration_folders(cx));
        }
        if !c.filter.service {
            let mut categories = row()
                .id("catalog-filter")
                .overflow_x_scroll()
                .gap_1()
                .flex_none()
                .child(
                    cmd("", "Favorites", Action::Stars).when(c.filter.favorites, |v| {
                        v.text_color(crate::theme::chrome(PINK))
                    }),
                )
                .child(
                    cmd("", "All", Action::Filter(0)).when(c.filter.category.is_none(), |v| {
                        v.bg(crate::theme::chrome(CARD))
                    }),
                );
            for (i, k) in std::iter::once("")
                .chain(b.categories.keys().map(String::as_str))
                .enumerate()
            {
                categories = categories.child(
                    button(cx, "", b.category(k), Cmd::Catalog(Action::Filter(i + 1)))
                        .when(c.filter.category.as_deref() == Some(k), |v| {
                            v.bg(crate::theme::chrome(CARD))
                        }),
                );
            }
            area = area.child(categories);
        }
        let pages = c.ids.len().div_ceil(PAGE).max(1);
        let page = c.page.min(pages - 1);
        area = area.child(
            row()
                .gap_1()
                .flex_wrap()
                .when_some(c.search.as_ref(), |v, f| {
                    v.child(div().w(px(270.)).child(Input::new(f)))
                })
                .child(format!("{} found", c.ids.len()))
                .child(cmd("previous", "", Action::Page(page.saturating_sub(1))))
                .child(format!("{} / {pages}", page + 1))
                .child(cmd("next", "", Action::Page((page + 1).min(pages - 1)))),
        );
        area = area.children(c.ids.iter().copied().skip(page * PAGE).take(PAGE).map(|i| {
            let (name, info, icon) = if c.filter.service {
                let p = &b.plans[i];
                (
                    p.title.clone(),
                    format!("{} items • {}", p.count, p.folder),
                    "folder",
                )
            } else {
                let e = &b.entries[i];
                (
                    format!("{}{}", if e.favorite { "★  " } else { "" }, e.title),
                    format!(
                        "{} slides • {} • {}",
                        e.count,
                        b.category(&e.category),
                        e.author
                    ),
                    if e.locked { "locked" } else { "shows" },
                )
            };
            button(cx, icon, name, Cmd::Catalog(Action::Preview(i)))
                .justify_start()
                .bg(crate::theme::chrome(CARD))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_color(crate::theme::chrome(MUTED))
                        .child(info),
                )
        }));
        area = area.children(b.warnings.iter().map(|msg| {
            div()
                .text_color(crate::theme::chrome(0xffcf51))
                .truncate()
                .child(msg.clone())
        }));
        main.child(header).child(area)
    }
}
