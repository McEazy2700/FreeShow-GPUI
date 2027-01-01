use super::*;
use crate::{Cmd, Input, col, row, theme::chrome, ui::button};
use gpui::{Div, Stateful, div, prelude::*, px};
const CARD: u32 = 0x242832;
const WARN: u32 = 0xffcd75;
const MUTED: u32 = 0xbcbccc;
const PAGE: usize = 24;
fn btn(
    cx: &Context<Desk>,
    icon: &str,
    label: impl crate::locale::ButtonLabel,
    a: Action,
) -> Stateful<Div> {
    button(
        cx,
        icon,
        label,
        Cmd::Catalog(super::super::Action::Migration(a)),
    )
}
fn pager(cx: &Context<Desk>, current: usize, count: usize) -> Div {
    let pages = count.div_ceil(PAGE).max(1);
    row().gap_1().flex_none().when(pages > 1, |r| {
        r.child(btn(
            cx,
            "previous",
            "",
            Action::More(current.saturating_sub(1)),
        ))
        .child(format!("{} / {pages}", current + 1))
        .child(btn(
            cx,
            "next",
            "",
            Action::More((current + 1).min(pages - 1)),
        ))
    })
}
impl Desk {
    pub(in crate::catalog) fn migration_buttons(&self, cx: &Context<Self>) -> Div {
        let can_review = self
            .catalog
            .book
            .as_ref()
            .is_some_and(|b| b.migration.is_some());
        row()
            .flex_wrap()
            .gap_1()
            .child(btn(cx, "import", "Backup ZIP", Action::Backup))
            .child(button(cx, "folder", "S3 backups", Cmd::Page("S3")))
            .child(btn(
                cx,
                "folder",
                "Documents / FreeShow",
                Action::DefaultFolder,
            ))
            .when(can_review, |v| {
                v.child(btn(cx, "", "Import report", Action::Report))
            })
    }
    pub(in crate::catalog) fn migration_folders(&self, cx: &Context<Self>) -> Div {
        let c = &self.catalog;
        let Some(report) = c.book.as_ref().and_then(|b| b.migration.as_ref()) else {
            return div();
        };
        let folder = c.filter.folder.unwrap_or(0);
        let mut dirs = report
            .folders
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, v)| v.parent == folder)
            .collect::<Vec<_>>();
        dirs.sort_by_cached_key(|(_, v)| v.name.to_lowercase());
        let page = c.migration.page.min(dirs.len().saturating_sub(1) / PAGE);
        let path = if c.filter.folder.is_some() {
            report.path(folder)
        } else {
            "All nested projects".into()
        };
        col()
            .gap_1()
            .flex_none()
            .child(
                row()
                    .gap_1()
                    .flex_none()
                    .child(btn(cx, "", "All", Action::Folder(None)))
                    .child(btn(cx, "folder", "Home", Action::Folder(Some(0))))
                    .when(folder != 0, |r| {
                        r.child(btn(
                            cx,
                            "up",
                            "",
                            Action::Folder(report.folders.get(folder).map(|v| v.parent)),
                        ))
                    })
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_color(chrome(MUTED))
                            .child(path),
                    )
                    .child(pager(cx, page, dirs.len())),
            )
            .when(!dirs.is_empty(), |v| {
                v.child(
                    row()
                        .id("migration-folders")
                        .overflow_x_scroll()
                        .gap_1()
                        .flex_none()
                        .children(dirs.into_iter().skip(page * PAGE).take(PAGE).map(|(i, d)| {
                            btn(cx, "folder", d.name.clone(), Action::Folder(Some(i)))
                                .bg(chrome(CARD))
                        })),
                )
            })
    }
    pub(in crate::catalog) fn migration_visible(&self) -> bool {
        self.catalog.migration.report
    }
    pub(in crate::catalog) fn migration_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let c = &self.catalog;
        let wizard = &c.migration;
        let pending = wizard.pending.is_some();
        let book = wizard
            .pending
            .as_ref()
            .map(|v| &v.book)
            .or(c.book.as_deref());
        let Some((b, r)) = book.and_then(|b| b.migration.as_ref().map(|r| (b, r))) else {
            return main.child(btn(cx, "back", "Library", Action::Library));
        };
        let mut header = row().gap_1().flex_none().flex_wrap().p_2().bg(chrome(CARD));
        if pending {
            header = header
                .child("Check library")
                .when_some(wizard.name.as_ref(), |v, f| {
                    v.child(div().w(px(185.)).child(Input::new(f)))
                })
                .child(btn(cx, "save", "Keep a copy", Action::Confirm).bg(chrome(0x343a49)))
                .child(btn(cx, "close", "Cancel", Action::Cancel));
        } else {
            header = header
                .child(btn(cx, "back", "Library", Action::Library))
                .child("Import report")
                .child(div().truncate().child(b.name.clone()));
        }
        let mut area=col().id("migration-report").flex_1().overflow_y_scroll().gap_2().p_3()
            .child(div().truncate().text_color(chrome(MUTED)).child(b.source.display().to_string()))
            .child(format!("{} shows  •  {} projects  •  {} folders  •  {} categories",b.entries.len(),b.plans.len(),r.folders.len().saturating_sub(1),b.categories.len()))
            .child(format!("{} private shows  •  {} archived projects  •  {} ignored or deleted entries",r.private,r.archived,r.ignored))
            .child(div().text_color(chrome(WARN)).child(format!("{} shows skipped  •  {} empty or incomplete projects  •  {} unverified media links",b.skipped,r.unavailable,r.unverified)))
            .child("Media stays linked. Review cues and actions before presenting. Server, account and hardware settings are excluded.");
        if pending {
            area=area.child("This copy is temporary. Keeping it adds a separate library without opening a service or changing settings.");
            for p in b.plans.iter().filter(|p| !p.archived).take(6) {
                area = area.child(div().truncate().child(format!(
                    "{}  /  {}   •   {} items",
                    r.path(r.folder_of(&p.key)),
                    p.title,
                    p.count
                )));
            }
            let titles = b
                .entries
                .iter()
                .filter(|e| !e.private && !e.archived)
                .take(6)
                .map(|v| v.title.as_str())
                .collect::<Vec<_>>()
                .join("   •   ");
            if !titles.is_empty() {
                area = area.child(div().truncate().text_color(chrome(MUTED)).child(titles));
            }
        }
        for msg in b.warnings.iter().chain(&r.notes) {
            area = area.child(div().truncate().text_color(chrome(WARN)).child(msg.clone()));
        }
        if !r.preserved.is_empty() {
            area = area.child(div().text_color(chrome(MUTED)).child(format!(
                "Stored for reference only • {}",
                r.preserved.join(", ")
            )));
        }
        if r.mode.is_some() || r.columns.is_some() || r.panes.is_object() {
            let mode = r.mode.map_or("Existing view", |m| m.label());
            let sizes = r
                .panes
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, v)| format!("{k} {v}"))
                .collect::<Vec<_>>()
                .join("  ");
            area = area.child(
                row()
                    .flex_wrap()
                    .gap_1()
                    .flex_none()
                    .child(format!(
                        "{mode}  {}  {sizes}",
                        r.columns
                            .map_or_else(String::new, |n| format!("{n} columns"))
                    ))
                    .when(!pending, |v| {
                        v.child(btn(cx, "grid", "Apply to operator view", Action::View))
                    }),
            );
        }
        let general = r.general.summary();
        if !general.is_empty() {
            area = area.child(
                col()
                    .flex_none()
                    .gap_1()
                    .child(general)
                    .child("Number and letter shortcuts can present slides immediately.")
                    .when(!pending, |v| {
                        v.child(btn(
                            cx,
                            "settings",
                            "Apply general settings",
                            Action::General,
                        ))
                    }),
            );
        }
        if let Some(code) = &r.language {
            area = area.child(
                row()
                    .gap_2()
                    .child(format!("Language   •   {code}"))
                    .when(!pending, |v| {
                        v.child(btn(cx, "text", "Use language", Action::Language))
                    }),
            );
        }
        let page = wizard.page.min(r.assets.len().saturating_sub(1) / PAGE);
        area = area.child(
            row()
                .gap_1()
                .flex_none()
                .child(format!("{} saved resources", r.assets.len()))
                .child(pager(cx, page, r.assets.len())),
        );
        if !pending && !r.assets.is_empty() {
            area=area.child("Add individual copies below. Overlays go to the active project. Other items go to their respective libraries.");
        }
        for (i, asset) in r.assets.iter().enumerate().skip(page * PAGE).take(PAGE) {
            area = area.child(
                row()
                    .gap_1()
                    .flex_none()
                    .p_1()
                    .bg(chrome(CARD))
                    .child(
                        div()
                            .w(px(92.))
                            .text_color(chrome(MUTED))
                            .child(asset.kind.title()),
                    )
                    .child(div().flex_1().truncate().child(asset.title.clone()))
                    .when(!pending, |v| {
                        v.child(btn(cx, "add", "Add copy", Action::Install(i)))
                    }),
            );
        }
        main.child(header).child(area)
    }
}
