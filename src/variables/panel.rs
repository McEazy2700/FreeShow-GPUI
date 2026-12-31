use super::*;
use crate::{
    Cmd, col, row,
    theme::{accent_text, chrome},
};
use gpui::{Div, FontWeight, SharedString, Stateful, div, prelude::*, px};
use gpui_component::input::Input;
use model::{array, normalized};

fn button(cx: &Context<Desk>, text: impl crate::locale::ButtonLabel, a: Action) -> Stateful<Div> {
    row()
        .id(SharedString::from(format!("variables-{a:?}")))
        .flex_none()
        .px_2()
        .h(px(28.))
        .rounded_sm()
        .justify_center()
        .bg(chrome(0x343a49))
        .cursor_pointer()
        .hover(|s| s.bg(chrome(0x505769)))
        .active(|s| s.bg(chrome(0xc60876)).text_color(accent_text()))
        .child(text.localized())
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            d.handle(Cmd::Variable(a.clone()), w, cx);
        }))
}
fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .text_color(chrome(0xbcbccc))
        .child(text.into())
}
fn line() -> Div {
    row().gap_1().flex_none().flex_wrap()
}
fn control(title: &str, f: &Field, width: f32) -> Div {
    col()
        .w(px(width))
        .gap_1()
        .child(note(title.to_owned()))
        .child(Input::new(f))
}
fn accent(b: Stateful<Div>) -> Stateful<Div> {
    b.bg(chrome(0xc60876)).text_color(accent_text())
}
fn form(f: &Form, cx: &Context<Desk>) -> (Div, Div) {
    let title = if f.old.is_some() { "Edit" } else { "New" };
    let head = row()
        .flex_1()
        .gap_2()
        .child(format!("{title} {}", f.kind.title()))
        .child(accent(button(cx, "Save & update", Action::Save)))
        .child(button(cx, "Cancel", Action::Cancel))
        .child(note("Changes go live on save."));
    let mut body = col().gap_2().flex_none();
    let mut first = line()
        .child(control("Name", &f.name, 214.))
        .child(control("Tags", &f.tags, 221.));
    let edit = |s: &str, e| button(cx, s.to_owned(), Action::Change(e));
    if f.kind == Kind::Number {
        for (k, label) in ["Value", "Default", "Step", "Minimum", "Maximum"]
            .into_iter()
            .enumerate()
        {
            first = first.child(control(label, &f.cells[k], 104.));
        }
        return (head, body.child(first));
    }
    if f.kind == Kind::Text {
        first = first
            .child(accent(edit(
                if f.flag { "Enabled" } else { "Disabled" },
                Edit::Flag,
            )))
            .child(note("Text can contain timer, variable and slide fields."));
        return (head, body.child(first).child(Input::new(&f.cells[0])));
    }
    let random = f.kind == Kind::Random;
    first = first
        .child(edit("‹", Edit::Previous))
        .child(note(format!(
            "{} {} / {}",
            if random { "Range" } else { "Row" },
            f.row + 1,
            f.rows.len()
        )))
        .child(edit("›", Edit::Next))
        .child(edit("Add", Edit::Add))
        .child(edit("Remove", Edit::Remove))
        .child(edit("Move up", Edit::Left))
        .child(edit("Move down", Edit::Right));
    let mut values = line();
    if random {
        for (i, title) in ["Range name", "First number", "Last number"]
            .into_iter()
            .enumerate()
        {
            values = values.child(control(title, &f.cells[i], 155.));
        }
        values = values
            .child(edit(
                if f.disabled {
                    "Disabled range"
                } else {
                    "Enabled range"
                },
                Edit::Disabled,
            ))
            .child(edit(
                if f.flag {
                    "✓ Each number once"
                } else {
                    "Allow repeats"
                },
                Edit::Flag,
            ));
        values = values.child(edit(
            if f.animate { "✓ Animate" } else { "Animate" },
            Edit::Animate,
        ));
        if f.animate {
            values = values
                .child(edit(
                    if f.linear {
                        "Count to result"
                    } else {
                        "Roll digits"
                    },
                    Edit::Linear,
                ))
                .child(control("Seconds", &f.duration, 88.));
        }
    } else {
        first = first.child(edit("Add column", Edit::Column)).child(edit(
            if f.row == f.active {
                "✓ Active row"
            } else {
                "Make active"
            },
            Edit::Active,
        ));
        for (i, (key, cell)) in f.headers.iter().zip(&f.cells).enumerate() {
            values = values.child(
                col()
                    .w(px(227.))
                    .gap_1()
                    .child(
                        row()
                            .gap_1()
                            .child(div().flex_1().min_w_0().child(Input::new(key)))
                            .child(edit("×", Edit::DropColumn(i))),
                    )
                    .child(Input::new(cell)),
            );
        }
        values = values.child(note(
            "Column names above, row values below. × removes the column from every row on save.",
        ));
    }
    body = body.child(first).child(values);
    (head, body)
}

fn caption(v: &V, kind: Kind) -> String {
    let text = match kind {
        Kind::Number => v
            .get("number")
            .or_else(|| v.get("default"))
            .map_or_else(|| "0".into(), |n| n.to_string()),
        Kind::Random => {
            let last = &v["setLog"][0];
            if last.is_object() {
                format!("{}  {}", string(&last["name"]), string(&last["number"]))
            } else {
                "Ready to draw".into()
            }
        }
        Kind::Text => {
            if v["enabled"] == false {
                "Disabled".into()
            } else {
                string(&v["text"]).to_owned()
            }
        }
        Kind::Rows => {
            let i = v["activeTextSet"].as_u64().unwrap_or(0) as usize;
            let rows = array(&v["textSets"]);
            let data = rows.get(i).map_or(String::new(), |row| {
                array(&v["textSetKeys"])
                    .iter()
                    .take(4)
                    .filter_map(|k| row[string(k)].as_str())
                    .collect::<Vec<_>>()
                    .join(" • ")
            });
            format!("{} / {}   {data}", i.saturating_add(1), rows.len())
        }
    };
    text.lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect()
}
fn card(key: &str, v: &V, kind: Kind, reveal: Option<&str>, cx: &Context<Desk>) -> Div {
    let op = |title: &str, trigger: &'static str| {
        button(
            cx,
            title.to_owned(),
            Action::Trigger(key.to_owned(), trigger),
        )
    };
    let mut buttons = line();
    if !protected(v) {
        buttons = match kind {
            Kind::Number => buttons
                .child(op("−", "decrement"))
                .child(accent(op("+", "increment")))
                .child(op("Reset", "reset")),
            Kind::Text => buttons.child(op(
                if v["enabled"] == false {
                    "Enable"
                } else {
                    "Disable"
                },
                "enabled",
            )),
            Kind::Random => buttons
                .child(accent(op("Draw", "randomize")))
                .child(op("Reset", "reset")),
            Kind::Rows => buttons
                .child(op("‹", "previous"))
                .child(accent(op("›", "next")))
                .child(op("First", "reset")),
        };
        buttons = buttons
            .child(button(cx, "Edit", Action::Edit(key.into())))
            .child(button(cx, "Duplicate", Action::Duplicate(key.into())));
    }
    if kind == Kind::Random {
        buttons = buttons.child(button(cx, "History", Action::History(key.into())));
    }
    let mut foot = line().child(button(cx, "Copy field", Action::Copy(key.into())));
    if model::has_lock(v) {
        foot = foot.child(note("Read-only"));
    } else {
        foot = foot.child(button(
            cx,
            if protected(v) { "Unlock" } else { "Protect" },
            Action::Protect(key.into()),
        ));
        if !protected(v) {
            foot = foot.child(button(cx, "Delete", Action::Delete(key.into())));
        }
    }
    let name = string(&v["name"]);
    col()
        .w(px(334.))
        .flex_none()
        .rounded_sm()
        .p_2()
        .gap_1()
        .bg(chrome(0x191923))
        .child(
            row()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .font_weight(FontWeight::BOLD)
                        .child(name.to_owned()),
                )
                .child(note(kind.title())),
        )
        .child(
            div()
                .truncate()
                .text_size(px(19.))
                .line_height(px(26.))
                .child(reveal.map_or_else(|| caption(v, kind), str::to_owned)),
        )
        .child(note(format!("{{${}}}", normalized(name))).truncate())
        .child(buttons)
        .child(foot)
}
impl Desk {
    pub(crate) fn variable_tray(&self, cx: &Context<Desk>) -> (Div, Div) {
        const PAGE: usize = 32;
        let panel = &self.variables;
        let table = store(self.project());
        if let Some(f) = &panel.form {
            return form(f, cx);
        }
        if let Some((key, verb, v)) = &panel.confirm {
            let action = if *verb == "Delete" {
                Action::Delete(key.clone())
            } else {
                Action::Protect(key.clone())
            };
            let head = line()
                .child(accent(button(cx, format!("Confirm {verb}"), action)))
                .child(button(cx, "Cancel", Action::Cancel));
            return (
                head,
                col()
                    .child(format!("{verb} {}?", string(&v["name"])))
                    .child(note(
                        "This change affects the live output and saved project.",
                    )),
            );
        }
        if let Some((key, n)) = &panel.history {
            let v = &table[key];
            let mut head = line()
                .child(button(cx, "Back", Action::Cancel))
                .child(format!("{} • Draw history", string(&v["name"])));
            let log = array(&v["setLog"]);
            let log = &log[usize::from(panel.reveal(v).is_some()).min(log.len())..];
            let pages = log.len().div_ceil(PAGE).max(1);
            let page = (*n).min(pages - 1);
            if pages > 1 {
                head = head
                    .child(button(cx, "‹", Action::LogPage(page.saturating_sub(1))))
                    .child(note(format!("{} / {pages}", page + 1)))
                    .child(button(cx, "›", Action::LogPage((page + 1).min(pages - 1))));
            }
            let body = if log.is_empty() {
                col().child(note("No draws yet."))
            } else {
                col()
                    .gap_1()
                    .children(log.iter().skip(page * PAGE).take(PAGE).map(|row| {
                        note(format!(
                            "{}   {}",
                            string(&row["name"]),
                            string(&row["number"])
                        ))
                    }))
            };
            return (head, body);
        }
        let mut list = table
            .as_object()
            .into_iter()
            .flat_map(|m| m.iter())
            .filter_map(|(k, v)| {
                let kind = Kind::read(v).ok()?;
                let name = string(&v["name"]);
                let matches = panel.filter.is_empty()
                    || name.to_lowercase().contains(&panel.filter)
                    || array(&v["tags"])
                        .iter()
                        .any(|t| string(t).to_lowercase().contains(&panel.filter));
                matches.then_some((name.to_lowercase(), k, v, kind))
            })
            .collect::<Vec<_>>();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        let pages = list.len().div_ceil(PAGE).max(1);
        let page = panel.page.min(pages - 1);
        let mut head = row()
            .gap_1()
            .child(div().w(px(176.)).child(Input::new(&panel.query)))
            .child(button(cx, "Find", Action::Find))
            .child(button(cx, "All", Action::Clear));
        for kind in Kind::ALL {
            head = head.child(button(cx, format!("+ {}", kind.title()), Action::New(kind)));
        }
        if pages > 1 {
            head = head
                .child(button(cx, "‹", Action::Page(page.saturating_sub(1))))
                .child(note(format!("{} / {pages}", page + 1)))
                .child(button(cx, "›", Action::Page((page + 1).min(pages - 1))));
        }
        let content = if list.is_empty() {
            col().gap_1().child(note("Create a project variable, then copy its field into a slide, overlay or stage label."))
                .child(note("For a variable named Host, use {$host}. For the Name column of a text set, use {$team__name}."))
        } else {
            line().gap_2().children(
                list.into_iter()
                    .skip(page * PAGE)
                    .take(PAGE)
                    .map(|(_, k, v, kind)| card(k, v, kind, panel.reveal(v), cx)),
            )
        };
        (
            div()
                .flex_1()
                .min_w_0()
                .child(head.id("variables-tools").overflow_x_scroll()),
            content,
        )
    }
}
