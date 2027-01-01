use super::*;
use crate::{col, row, theme::chrome, ui::button};
use gpui::{Div, FontWeight, Stateful, div, prelude::*, px, uniform_list};
use gpui_component::input::Input;

const INK: u32 = 0x191923;
const CARD: u32 = 0x242832;
const ACCENT: u32 = 0xff63b1;
const MUTED: u32 = 0xbcbccc;

fn nav(
    cx: &Context<Desk>,
    icon: &str,
    label: impl crate::locale::ButtonLabel,
    n: Nav,
) -> Stateful<Div> {
    button(cx, icon, label, Cmd::Organize(Action::Home(n)))
        .gap_1()
        .px_1()
}
fn line() -> Div {
    row().w_full().flex_none().gap_1().flex_wrap()
}
fn selected(d: Stateful<Div>) -> Stateful<Div> {
    d.bg(chrome(INK)).text_color(chrome(ACCENT))
}
fn note(label: String) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(chrome(MUTED))
        .w_full()
        .flex_none()
        .whitespace_nowrap()
        .overflow_hidden()
        .child(label)
}
#[derive(Clone)]
struct Moving {
    shelf: std::sync::Weak<Shelf>,
    key: String,
    name: String,
}
impl Render for Moving {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .max_w(px(230.))
            .bg(chrome(INK))
            .border_1()
            .border_color(chrome(ACCENT))
            .px_2()
            .py_1()
            .child(div().truncate().child(self.name.clone()))
    }
}
fn destination(d: Stateful<Div>, target: String, cx: &Context<Desk>) -> Stateful<Div> {
    d.drag_over::<Moving>(|d, _, _, _| d.bg(chrome(0x64304c)))
        .on_drop(cx.listener(move |desk, item: &Moving, w, cx| {
            if item.shelf.ptr_eq(&Arc::downgrade(&desk.organization.shelf)) {
                desk.handle(
                    Cmd::Organize(Action::Home(Nav::MoveTo(item.key.clone(), target.clone()))),
                    w,
                    cx,
                );
            }
        }))
}
impl Desk {
    pub(crate) fn project_home(&self, pane: Div, cx: &Context<Self>) -> Div {
        let o = &self.organization;
        let r = &o.rail;
        let header = row()
            .w_full()
            .flex_none()
            .bg(chrome(INK))
            .child(
                nav(cx, "project", self.project().name.clone(), Nav::Back)
                    .flex_1()
                    .min_w_0()
                    .justify_start()
                    .font_weight(FontWeight::BOLD),
            )
            .child(button(cx, "folder", "", Cmd::Open("Project")))
            .child(button(cx, "add", "", Cmd::NewProject));
        let tabs = [
            (Tab::Projects, "Projects"),
            (Tab::Recent, "Recent"),
            (Tab::Templates, "Templates"),
            (Tab::Archive, "Archive"),
        ];
        let mut pane = pane.child(header).child(
            col()
                .flex_none()
                .p_1()
                .gap_1()
                .children(tabs.chunks(2).map(|pair| {
                    row()
                        .w_full()
                        .gap_1()
                        .children(pair.iter().map(|&(tab, label)| {
                            let b = nav(cx, "", label, Nav::Tab(tab))
                                .flex_1()
                                .min_w_0()
                                .when(r.tab == tab, selected);
                            if tab == Tab::Projects {
                                destination(b, String::new(), cx)
                            } else {
                                b
                            }
                        }))
                }))
                .when_some(r.query.as_ref(), |p, f| {
                    p.child(div().w_full().child(Input::new(f)))
                }),
        );
        if o.busy {
            return pane.child(div().p_2().child("Working…"));
        }
        if !o.loaded {
            return pane.child(button(
                cx,
                "refresh",
                "Reload projects",
                Cmd::Organize(Action::Reload),
            ));
        }
        let order = match r.sort {
            Sort::Name => "Name",
            Sort::Count => "Shows",
            Sort::Date => "Date",
        };
        pane = pane.child(
            row()
                .w_full()
                .flex_none()
                .px_1()
                .bg(chrome(CARD))
                .when(r.tab != Tab::Recent, |d| {
                    d.child(nav(cx, "down", order, Nav::Sort))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_center()
                        .child(note(r.rows.len().to_string())),
                )
                .child(button(cx, "refresh", "", Cmd::Organize(Action::Reload)))
                .child(nav(cx, "save", "", Nav::Form)),
        );
        let list = uniform_list(
            "saved-projects",
            r.rows.len(),
            cx.processor(|d, range: std::ops::Range<usize>, _, cx| {
                let o = &d.organization;
                range
                    .map(|i| {
                        let (key, depth) = &o.rail.rows[i];
                        let item = &o.shelf.items[key];
                        let folder = item.count.is_none();
                        let action = if folder {
                            Action::Home(Nav::Folder(key.clone()))
                        } else {
                            Action::Open(key.clone())
                        };
                        let icon = if folder {
                            if o.rail.expanded.contains(key) {
                                "down"
                            } else {
                                "next"
                            }
                        } else if item.template {
                            "templates"
                        } else {
                            "project"
                        };
                        let info = match item.count {
                            Some(1) if item.date.is_empty() => "1 show".into(),
                            Some(n) if item.date.is_empty() => format!("{n} shows"),
                            Some(1) => format!("{}  ·  1 show", item.date),
                            Some(n) => format!("{}  ·  {n} shows", item.date),
                            None if o.folder == *key => "Current folder".to_owned(),
                            None => "Folder".to_owned(),
                        };
                        let drag = Moving {
                            shelf: Arc::downgrade(&o.shelf),
                            key: key.clone(),
                            name: item.name.clone(),
                        };
                        let link = button(cx, icon, "", Cmd::Organize(action))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .gap_1()
                            .px_1()
                            .justify_start()
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(item.name.clone()))
                                    .child(note(info)),
                            )
                            .on_drag(drag, |item, _, _, cx| cx.new(|_| item.clone()));
                        let link = if folder {
                            destination(link, key.clone(), cx)
                        } else {
                            link
                        };
                        row()
                            .w_full()
                            .h(px(46.))
                            .pl(px((*depth).min(6) as f32 * 9.))
                            .border_b_1()
                            .border_color(chrome(CARD))
                            .when(o.selection.as_ref() == Some(key) || o.folder == *key, |d| {
                                d.bg(chrome(INK))
                            })
                            .child(link)
                            .child(nav(cx, "edit", "", Nav::Manage(key.clone())))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(r.scroll.clone())
        .flex_1()
        .min_h_0();
        if r.rows.is_empty() {
            let msg = if !r.filter.is_empty() {
                "No matching projects"
            } else {
                match r.tab {
                    Tab::Projects => "Save a copy of the current service or create a folder.",
                    Tab::Recent => "Open a saved project to see it here.",
                    Tab::Templates => {
                        "Use the edit button on a saved project to mark it as a template."
                    }
                    Tab::Archive => "Archived projects will appear here.",
                }
            };
            pane = pane.child(div().p_2().text_color(chrome(MUTED)).child(msg));
        }
        pane = pane.child(list);
        if r.form {
            return pane.child(self.project_inspector(cx));
        }
        pane.child(
            line()
                .bg(chrome(CARD))
                .justify_between()
                .child(nav(cx, "save", "Save copy", Nav::Form))
                .child(
                    button(cx, "shows", "Library", Cmd::Page("Library"))
                        .px_1()
                        .gap_1(),
                ),
        )
    }
    fn project_inspector(&self, cx: &Context<Self>) -> Stateful<Div> {
        let o = &self.organization;
        let r = &o.rail;
        let choice = o
            .selection
            .as_ref()
            .and_then(|k| o.shelf.items.get(k).map(|i| (k, i)));
        let title = choice.map_or("New copy or folder", |(_, i)| i.name.as_str());
        let mut box_ui = col()
            .id("project-inspector")
            .w_full()
            .flex_none()
            .max_h(px(270.))
            .overflow_y_scroll()
            .p_1()
            .gap_1()
            .bg(chrome(INK))
            .child(
                row()
                    .flex_none()
                    .w_full()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(chrome(ACCENT))
                            .child(title.to_owned()),
                    )
                    .when(
                        choice.is_some_and(|(_, i)| i.count.is_some() && !i.archived)
                            && !r.history
                            && r.confirm.is_none(),
                        |h| h.child(nav(cx, "shows", "Shows", Nav::BrowseShows)),
                    )
                    .child(nav(cx, "close", "", Nav::Cancel)),
            );
        if let Some((Nav::Update, _)) = &r.confirm {
            return box_ui
                .child(div().child(format!(
                    "Save “{}” over this copy? Keep the previous version in History.",
                    self.project().name
                )))
                .child(nav(cx, "save", "Confirm update", Nav::Update));
        }
        if let Some((Nav::Restore(id), _)) = &r.confirm {
            return box_ui
                .child("Restore this version? The current copy moves to History.")
                .child(nav(cx, "undo", "Confirm restore", Nav::Restore(id.clone())));
        }
        if let Some((_, item)) = choice
            && r.history
        {
            return box_ui
                .child(nav(cx, "back", "Details", Nav::History))
                .children(item.versions.iter().enumerate().map(|(i, v)| {
                    let stamp = chrono::DateTime::from_timestamp_millis(v.saved_at)
                        .filter(|_| v.saved_at != 0)
                        .map(|t| {
                            t.with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M")
                                .to_string()
                        })
                        .unwrap_or_else(|| "Original".into());
                    col()
                        .flex_none()
                        .child(note(format!(
                            "{}  ·  {stamp}  ·  {} {}",
                            i + 1,
                            v.count,
                            if v.count == 1 { "show" } else { "shows" }
                        )))
                        .child(
                            line()
                                .child(nav(cx, "show", "Open", Nav::Review(v.id.clone())))
                                .when(!item.archived, |d| {
                                    d.child(nav(cx, "undo", "Restore", Nav::Restore(v.id.clone())))
                                }),
                        )
                }));
        }
        let parent = if o.folder.is_empty() {
            "Projects".to_owned()
        } else {
            o.shelf.path(&o.folder)
        };
        box_ui = box_ui
            .child(note(format!("Destination  ·  {parent}")))
            .when_some(o.name.as_ref(), |d, f| {
                d.child(div().w_full().flex_none().child(Input::new(f)))
            });
        if let Some((key, i)) = choice {
            box_ui = box_ui.child(
                line()
                    .child(button(cx, "edit", "Rename", Cmd::Organize(Action::Rename)))
                    .when(i.parent != o.folder && key != &o.folder, |d| {
                        d.child(button(
                            cx,
                            "folder",
                            "Move here",
                            Cmd::Organize(Action::Move),
                        ))
                    }),
            );
            if i.count.is_none() {
                return box_ui.when(o.shelf.contents(key).is_empty(), |d| {
                    d.child(button(
                        cx,
                        "delete",
                        "Remove empty folder",
                        Cmd::Organize(Action::Delete),
                    ))
                });
            }
            let mut actions = line()
                .child(nav(cx, "duplicate", "Duplicate", Nav::Duplicate))
                .child(nav(
                    cx,
                    "",
                    if i.archived { "Unarchive" } else { "Archive" },
                    Nav::Archive(!i.archived),
                ));
            if !i.archived {
                actions = actions
                    .child(nav(
                        cx,
                        "templates",
                        if i.template {
                            "Remove template flag"
                        } else {
                            "Use as template"
                        },
                        Nav::Template(!i.template),
                    ))
                    .child(nav(cx, "save", "Update copy", Nav::Update));
            }
            if !i.versions.is_empty() {
                actions = actions.child(nav(
                    cx,
                    "clock",
                    format!("History ({})", i.versions.len()),
                    Nav::History,
                ));
            }
            if self.api_running() && self.project_archive_target().is_some() {
                actions = actions.child(nav(
                    cx,
                    "",
                    self.archive_access_label(crate::api::archive::Source::Project, !i.archived),
                    Nav::ArchiveAccess,
                ));
            }
            box_ui.child(actions)
        } else {
            box_ui.child(
                line()
                    .child(button(
                        cx,
                        "save",
                        "Save copy",
                        Cmd::Organize(Action::Create(true)),
                    ))
                    .child(button(
                        cx,
                        "folder",
                        "New folder",
                        Cmd::Organize(Action::Create(false)),
                    )),
            )
        }
    }
}
