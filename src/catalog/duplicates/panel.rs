use super::*;
use crate::{Cmd, col, row, theme::chrome, ui::button};
use gpui::{Div, Stateful, div, prelude::*, px};
use model::CopyInfo;

const CARD: u32 = 0x242832;
const DIM: u32 = 0xbcbccc;
const PICKED: u32 = 0x38324a;
const ACCENT: u32 = 0xff88bd;

fn btn(cx: &Context<Desk>, label: impl crate::locale::ButtonLabel, a: Action) -> Stateful<Div> {
    button(
        cx,
        "",
        label,
        Cmd::Catalog(super::super::Action::Duplicates(a)),
    )
}
fn date(t: i64) -> String {
    chrono::DateTime::from_timestamp_millis(t)
        .filter(|_| t > 0)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "unknown".into())
}

fn pages(
    cx: &Context<Desk>,
    count: usize,
    current: usize,
    what: &'static str,
    change: impl Fn(usize) -> Action,
) -> Div {
    row()
        .gap_1()
        .flex_none()
        .when(current > 0, |r| {
            r.child(btn(cx, "Previous", change(current.saturating_sub(1))))
        })
        .child(format!("{what} {} / {count}", current + 1))
        .when(current + 1 < count, |r| {
            r.child(btn(cx, "Next", change(current + 1)))
        })
}

fn summary(book: &Book, row: &CopyInfo, pos: usize) -> Div {
    let e = &book.entries[row.index];
    let label = if e.favorite { "★ " } else { "" };
    col()
        .gap_1()
        .flex_none()
        .child(format!("{}. {label}{}", pos + 1, e.title))
        .child(div().text_color(chrome(DIM)).child(format!(
            "Created {}   ·   Modified {}   ·   {} slides   ·   {}   {}",
            date(row.dates[1]),
            date(row.dates[0]),
            e.count,
            book.category(&e.category),
            e.author
        )))
}

fn excerpt(text: &str) -> String {
    if text.trim().is_empty() {
        return "No static text".into();
    }
    let mut chars = text.chars();
    let mut out = chars
        .by_ref()
        .take(190)
        .collect::<String>()
        .replace('\n', "  /  ");
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn mark(cx: &Context<Desk>, pos: usize, picked: bool) -> Stateful<Div> {
    btn(
        cx,
        if picked {
            "✓ Selected for archive"
        } else {
            "Select for archive"
        },
        Action::Toggle(pos),
    )
    .when(picked, |d| d.text_color(chrome(ACCENT)))
}

impl Desk {
    pub(in crate::catalog) fn duplicate_panel(&self, cx: &Context<Self>) -> Option<Div> {
        let s = self.catalog.duplicates.as_ref()?;
        if !s.active(self.catalog.book.as_ref()) {
            return None;
        }
        let b = &s.book;
        let header = row()
            .flex_none()
            .gap_2()
            .px_2()
            .py_1()
            .bg(chrome(CARD))
            .child(btn(
                cx,
                if self.catalog.busy {
                    "Cancel"
                } else {
                    "Back to library"
                },
                Action::Close,
            ))
            .child("Review duplicates")
            .child(
                div()
                    .truncate()
                    .text_color(chrome(DIM))
                    .child(b.name.clone()),
            );
        let main = col().flex_1().min_h_0().child(header);
        if self.catalog.busy || s.review.is_none() {
            let note = if s.review.is_some() {
                "Checking copies before archive…"
            } else {
                "Comparing local copies…"
            };
            return Some(main.child(div().p_3().child(note)));
        }
        let review = s.review.as_ref()?;
        let mut area = col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .p_3()
            .id("duplicate-review")
            .overflow_y_scroll();
        if review.groups.is_empty() {
            return Some(main.child(area.child(
                "No similar titles among the unlocked public shows matching your filters.",
            )));
        }
        if let Some(list) = &s.confirm {
            let n = list.len().div_ceil(PAGE).max(1);
            let page = s.page.min(n - 1);
            area=area.child("Only the listed copies in this library will be archived. Original files, saved services and the current project stay unchanged.")
                .child("Recover a copy from Archived and private → Restore.")
                .child(row().gap_2().flex_none().flex_wrap()
                    .child(btn(cx,"Back to selection",Action::Back))
                    .child(pages(cx,n,page,"Page",Action::Page))
                    .when(!self.locked,|r|r.child(btn(cx,format!("Confirm archive ({})",list.len()),Action::Confirm).bg(chrome(0x752737))))
                    .when(self.locked,|r|r.child("Unlock the desk first")));
            for &(g, p) in list.iter().skip(page * PAGE).take(PAGE) {
                let item = &review.groups[g].rows[p];
                area = area.child(
                    summary(b, item, p)
                        .p_2()
                        .bg(chrome(PICKED))
                        .child(div().truncate().child(excerpt(&item.text))),
                );
            }
            return Some(main.child(area));
        }
        let group = &review.groups[s.group];
        if let Some((pos, part)) = s.inspect
            && let Some(item) = group.rows.get(pos)
        {
            let picked = s.picked.contains(&item.index);
            const PART: usize = 2400;
            let n = item.text.chars().count().div_ceil(PART).max(1);
            let part = part.min(n - 1);
            let section = item
                .text
                .chars()
                .skip(part * PART)
                .take(PART)
                .collect::<String>();
            return Some(
                main.child(
                    area.child(
                        row()
                            .gap_2()
                            .flex_none()
                            .flex_wrap()
                            .child(btn(cx, "Back to group", Action::Back))
                            .child(pages(cx, n, part, "Text", |j| Action::Inspect(pos, j)))
                            .child(mark(cx, pos, picked)),
                    )
                    .child(summary(b, item, pos))
                    .child(div().p_3().flex_none().bg(chrome(CARD)).child(section)),
                ),
            );
        }
        area=area.child(format!("{} groups   ·   {} copies in the current filters   ·   {} selected for archive",review.groups.len(),review.count,s.picked.len()))
            .child("Select manually or replace the selection across all groups. Matching text ignores styles, notes, live fields and media. Date choices can select shows with different text.")
            .child(row().flex_none().flex_wrap().gap_2()
                .child(btn(cx,"Select matching text",Action::Suggest(Preset::Matching)))
                .child(btn(cx,"Keep last modified",Action::Suggest(Preset::Modified)))
                .child(btn(cx,"Keep first created",Action::Suggest(Preset::Created)))
                .when(!s.picked.is_empty(),|r|r.child(btn(cx,"Clear selection",Action::Clear))
                    .child(btn(cx,format!("Review archive ({})",s.picked.len()),Action::Review).bg(chrome(PICKED)))))
            .child(row().flex_none().flex_wrap().gap_2()
                .child(pages(cx,review.groups.len(),s.group,"Group",Action::Group))
                .child(div().max_w(px(360.)).truncate().text_color(chrome(ACCENT)).child(group.title.clone())));
        let n = group.rows.len().div_ceil(PAGE).max(1);
        let page = s.page.min(n - 1);
        if n > 1 {
            area = area.child(pages(cx, n, page, "Page", Action::Page));
        }
        for (pos, item) in group.rows.iter().enumerate().skip(page * PAGE).take(PAGE) {
            let picked = s.picked.contains(&item.index);
            area = area.child(
                summary(b, item, pos)
                    .p_2()
                    .bg(chrome(if picked { PICKED } else { CARD }))
                    .child(div().truncate().child(excerpt(&item.text)))
                    .child(
                        row()
                            .gap_2()
                            .flex_none()
                            .flex_wrap()
                            .child(mark(cx, pos, picked))
                            .when(!item.text.trim().is_empty(), |r| {
                                r.child(btn(cx, "Inspect text", Action::Inspect(pos, 0)))
                            })
                            .when_some(item.same_as, |r, i| {
                                r.child(format!("Same text as copy {}", i + 1))
                            }),
                    ),
            );
        }
        Some(main.child(area))
    }
}
