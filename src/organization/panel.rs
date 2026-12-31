use super::*;
use crate::{Input, col, row, ui::button};
use gpui::{Div, Stateful, div, prelude::*, px};
const CARD: u32 = 0x242832;
const LIGHT: u32 = 0x2f3542;
const PINK: u32 = 0xff63b1;
const MUTED: u32 = 0xbcbccc;
const PAGE: usize = 24;
fn btn(
    cx: &Context<Desk>,
    icon: &str,
    label: impl crate::locale::ButtonLabel,
    a: Action,
) -> Stateful<Div> {
    button(cx, icon, label, Cmd::Organize(a))
}
fn chip(
    cx: &Context<Desk>,
    name: impl crate::locale::ButtonLabel,
    a: Action,
    on: bool,
) -> Stateful<Div> {
    btn(cx, "", name, a).when(on, |v| {
        v.bg(crate::theme::chrome(LIGHT))
            .text_color(crate::theme::chrome(PINK))
    })
}
fn input(f: &Field, n: f32) -> Div {
    div().w(px(n)).child(Input::new(f))
}
fn page_buttons(cx: &Context<Desk>, page: usize, total: usize) -> Div {
    let n = total.div_ceil(PAGE).max(1);
    row()
        .gap_1()
        .child(format!("{total} results"))
        .when(n > 1, |r| {
            r.child(btn(
                cx,
                "previous",
                "",
                Action::Page(page.saturating_sub(1)),
            ))
            .child(format!("{} / {n}", page + 1))
            .child(btn(cx, "next", "", Action::Page((page + 1).min(n - 1))))
        })
}
impl Desk {
    pub(crate) fn organization_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let o = &self.organization;
        let header = row()
            .flex_wrap()
            .gap_1()
            .p_2()
            .bg(crate::theme::chrome(CARD))
            .child(button(cx, "back", "Show", Cmd::Page("Show")))
            .child(chip(
                cx,
                "Show categories",
                Action::Projects(false),
                !o.projects,
            ))
            .child(chip(
                cx,
                "Project folders",
                Action::Projects(true),
                o.projects,
            ))
            .child(button(cx, "folder", "Library", Cmd::Page("Library")));
        let body = if o.projects {
            self.folders_panel(cx)
        } else {
            self.categories_panel(cx)
        };
        main.child(header).child(body)
    }
    fn folders_panel(&self, cx: &Context<Self>) -> Stateful<Div> {
        let o = &self.organization;
        let shelf = &o.shelf;
        let mut area = col()
            .id("org-projects")
            .flex_1()
            .overflow_y_scroll()
            .gap_2()
            .p_2();
        let folder = shelf.items.get(&o.folder);
        let path = shelf.path(&o.folder);
        area = area.child(
            row()
                .gap_1()
                .flex_none()
                .child(btn(cx, "refresh", "", Action::Reload))
                .child(btn(cx, "folder", "Home", Action::Browse(String::new())))
                .when_some(folder, |r, item| {
                    r.child(btn(cx, "up", "", Action::Browse(item.parent.clone())))
                        .child(div().flex_1().truncate().child(path))
                }),
        );
        if o.busy {
            return area.child("Working…");
        }
        if !o.loaded {
            return area.child("Reload to open your project folders");
        }
        if let Some(f) = &o.name {
            let line = row().gap_1().flex_wrap().flex_none().child(input(f, 205.));
            area = if let Some((key, item)) = o
                .selection
                .as_ref()
                .and_then(|k| shelf.items.get(k).map(|i| (k, i)))
            {
                let other = item.parent != o.folder;
                area.child(
                    div()
                        .text_color(crate::theme::chrome(MUTED))
                        .truncate()
                        .child(format!("Selected    {}", shelf.path(key))),
                )
                .child(
                    line.child(btn(cx, "edit", "Rename", Action::Rename))
                        .when(other && &o.folder != key, |v| {
                            v.child(btn(cx, "folder", "Move here", Action::Move))
                        })
                        .when(
                            item.count.is_none() && shelf.contents(key).is_empty(),
                            |v| v.child(btn(cx, "delete", "Remove empty folder", Action::Delete)),
                        )
                        .child(btn(cx, "close", "Cancel", Action::Cancel)),
                )
                .child("Open a different folder to move the selected item.")
            } else {
                area.child(line.child(btn(cx,"add","New folder",Action::Create(false)))
                    .child(btn(cx,"save","Save project copy",Action::Create(true)).bg(crate::theme::chrome(CARD))))
                    .child(div().text_color(crate::theme::chrome(MUTED)).child("Leave the name blank to use the project title. Media stays linked. Opening a copy backs up your current service."))
            };
        }
        let entries = shelf.contents(&o.folder);
        let page = o.page.min(entries.len().saturating_sub(1) / PAGE);
        area.child(page_buttons(cx, page, entries.len())).children(
            entries
                .into_iter()
                .skip(page * PAGE)
                .take(PAGE)
                .map(|(key, item)| {
                    let (icon, action) = if item.count.is_some() {
                        ("shows", Action::Open(key.clone()))
                    } else {
                        ("folder", Action::Browse(key.clone()))
                    };
                    row()
                        .flex_none()
                        .gap_1()
                        .child(
                            btn(cx, icon, item.name.clone(), action)
                                .justify_start()
                                .flex_1()
                                .min_w_0()
                                .bg(crate::theme::chrome(CARD))
                                .when_some(item.count, |v, n| {
                                    v.child(
                                        div()
                                            .flex_1()
                                            .text_right()
                                            .truncate()
                                            .text_color(crate::theme::chrome(MUTED))
                                            .child(format!("{}   •   {n} shows", item.date)),
                                    )
                                }),
                        )
                        .child(btn(cx, "edit", "Manage", Action::Choose(key.clone())))
                }),
        )
    }
    fn categories_panel(&self, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.project();
        let o = &self.organization;
        let filter = &o.filter;
        let chip_for = |f: Filter| {
            chip(
                cx,
                f.label(p).to_owned(),
                Action::Filter(f.clone()),
                filter == &f,
            )
        };
        let mut area = col()
            .id("org-shows")
            .flex_1()
            .overflow_y_scroll()
            .gap_2()
            .p_2()
            .child(
                row().flex_wrap().flex_none().gap_1().children(
                    [
                        Filter::All,
                        Filter::Visible,
                        Filter::Favorites,
                        Filter::Unlabeled,
                        Filter::Archive,
                    ]
                    .into_iter()
                    .map(chip_for),
                ),
            );
        let mut tabs = row().id("org-tabs").flex_none().overflow_x_scroll().gap_1();
        let mut count = 0;
        for (smart, key) in [(false, "categories"), (true, "gpuiSmartCategories")] {
            let mut items = categories::doc(p)[key]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, v)| v["name"].is_string())
                .take(1000)
                .collect::<Vec<_>>();
            items.sort_by_cached_key(|(_, v)| {
                (v["isArchive"] == true, categories::title(v).to_lowercase())
            });
            for (k, v) in items {
                let f = if smart {
                    Filter::Smart(k.clone())
                } else {
                    Filter::Category(k.clone())
                };
                let prefix = if smart {
                    "◆  "
                } else if v["isArchive"] == true {
                    "Archived  ·  "
                } else {
                    ""
                };
                let short = categories::title(v).chars().take(60).collect::<String>();
                tabs = tabs.child(chip(
                    cx,
                    format!("{prefix}{short}"),
                    Action::Filter(f.clone()),
                    filter == &f,
                ));
                count += 1;
            }
        }
        if count > 0 {
            area = area.child(tabs);
        }
        let regular = matches!(filter, Filter::Category(_));
        let can_assign = regular || *filter == Filter::Unlabeled;
        let editable = regular || matches!(filter, Filter::Smart(_));
        if let (Some(title), Some(rule)) = (&o.title, &o.rule) {
            let mut line = row()
                .flex_wrap()
                .gap_1()
                .flex_none()
                .child(input(title, 178.))
                .child(btn(cx, "add", "New category", Action::New(false)));
            if editable {
                line = line.child(btn(cx, "save", "Update", Action::Update));
            }
            if let Filter::Category(k) = filter {
                let archived = categories::doc(p)["categories"][k]["isArchive"] == true;
                line = line.child(btn(
                    cx,
                    "",
                    if archived { "Restore" } else { "Archive" },
                    Action::Archive,
                ));
            }
            if editable {
                line = line.child(btn(
                    cx,
                    "delete",
                    if regular {
                        "Remove empty"
                    } else {
                        "Remove rule"
                    },
                    Action::Remove,
                ));
            }
            area = area.child(line).child(
                row()
                    .flex_wrap()
                    .gap_1()
                    .flex_none()
                    .child(
                        div()
                            .text_color(crate::theme::chrome(MUTED))
                            .child("Smart rule"),
                    )
                    .children(
                        Kind::ALL
                            .into_iter()
                            .map(|k| chip(cx, k.label(), Action::Kind(k), o.kind == k)),
                    )
                    .when(o.kind.needs_text(), |v| v.child(input(rule, 134.)))
                    .child(btn(cx, "add", "New smart category", Action::New(true))),
            );
        }
        let picking = o.picking && can_assign;
        let use_hits = self.finder.active && !picking;
        let total = if use_hits {
            self.finder.results.len()
        } else {
            p.shows.len()
        };
        let page = o.page.min(total.saturating_sub(1) / PAGE);
        let mut bar = row()
            .flex_wrap()
            .gap_2()
            .flex_none()
            .p_1()
            .bg(crate::theme::chrome(CARD))
            .child(
                div()
                    .max_w(px(200.))
                    .truncate()
                    .child(filter.label(p).to_owned()),
            )
            .when(can_assign, |v| {
                v.child(chip(
                    cx,
                    if picking {
                        "Done"
                    } else if regular {
                        "Assign shows"
                    } else {
                        "Clear assignments"
                    },
                    Action::Picking,
                    picking,
                ))
            });
        if use_hits && self.finder.pending {
            bar = bar.child("Searching…");
        } else {
            bar = bar.child(page_buttons(cx, page, total));
        }
        area = area.child(bar);
        for r in (page * PAGE..total).take(PAGE) {
            let (i, n) = if use_hits {
                self.finder.results[r]
            } else {
                (r, 0)
            };
            let Some(s) = p.shows.get(i) else { continue };
            let name = categories::name(p, s);
            let star = favorite(s);
            let entry =
                &p.interchange_data.as_deref().unwrap_or(&V::Null)["entries"][&s.key]["entry"];
            let read_only =
                s.data["locked"] == true || !matches!(string(&entry["type"]), "" | "show");
            let assigned = match filter {
                Filter::Category(k) => categories::category(s) == k,
                Filter::Unlabeled => categories::category(s).is_empty(),
                _ => false,
            };
            area = area.child(
                row()
                    .id(("org-show", r))
                    .flex_none()
                    .gap_1()
                    .bg(crate::theme::chrome(CARD))
                    .when(!read_only, |v| {
                        v.child(chip(
                            cx,
                            if star { "★" } else { "☆" },
                            Action::Star(i),
                            star,
                        ))
                    })
                    .child(
                        button(
                            cx,
                            if read_only { "locked" } else { "shows" },
                            format!("{}   {}", i + 1, s.name()),
                            Cmd::Locate(i, n),
                        )
                        .flex_1()
                        .min_w_0()
                        .justify_start(),
                    )
                    .child(
                        div()
                            .w(px(124.))
                            .truncate()
                            .text_color(crate::theme::chrome(MUTED))
                            .child(name.to_owned()),
                    )
                    .when(picking && !read_only, |v| {
                        if assigned {
                            v.child(div().w(px(74.)).text_center().child("✓"))
                        } else {
                            v.child(
                                btn(
                                    cx,
                                    "",
                                    if regular { "Assign" } else { "Clear" },
                                    Action::Assign(i),
                                )
                                .w(px(74.)),
                            )
                        }
                    }),
            );
        }
        area
    }
}
