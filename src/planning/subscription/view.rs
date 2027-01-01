use super::{
    Command, Desk, Event, PAGE, Stage,
    review::{Change, Review},
};
use crate::{Cmd, col, row, theme::chrome, ui::button};
use gpui::{Context, Div, FontWeight, Stateful, div, prelude::*, px, rgb};
use gpui_component::input::Input;

fn act(cx: &Context<Desk>, label: &'static str, op: Command) -> Stateful<Div> {
    button(cx, "", label, Cmd::Plan(super::super::Action::Feed(op))).bg(chrome(0x343949))
}
fn note(text: impl Into<String>) -> Div {
    div()
        .text_color(chrome(0xbcbccc))
        .text_size(px(12.))
        .child(text.into())
}
fn excerpt(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().take(135) {
        if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    if text.chars().nth(135).is_some() {
        out.push('…');
    }
    out
}
fn show_event(e: &Event) -> Div {
    let time = if e.all_day {
        format!("{} – {} • All day", e.from.date(), e.to.date())
    } else {
        format!(
            "{} – {}",
            e.from.format(crate::welcome::clock::date_pattern()),
            e.to.format(crate::welcome::clock::date_pattern())
        )
    };
    let mut card = col()
        .gap_1()
        .child(
            row()
                .gap_2()
                .child(
                    div()
                        .size(px(10.))
                        .flex_none()
                        .rounded_sm()
                        .bg(rgb(e.color)),
                )
                .child(div().font_weight(FontWeight::BOLD).child(excerpt(&e.name))),
        )
        .child(note(format!("{time} • {}", e.frequency.name())));
    if !e.location.trim().is_empty() {
        card = card.child(note(excerpt(&e.location)));
    }
    if !e.notes.trim().is_empty() {
        card = card.child(note(excerpt(&e.notes)));
    }
    card
}
fn changes(mut view: Div, r: &Review, cx: &Context<Desk>) -> Div {
    let [added, updated, overrides, missing] = r.counts;
    let pages = r.changes.len().div_ceil(PAGE).max(1);
    view=view
        .child(format!("Review changes from {}",r.link.host))
        .child(format!("{added} new • {updated} updated • {} removed • {} unchanged • {} protected",r.removed(),r.equal,r.skipped))
        .child(note("Times are local. Matching imported UIDs are updated, including edits made locally. Native events are protected. Imported reminders cannot run actions."))
        .when(overrides!=0,|v|v.child(note(format!("{overrides} existing occurrence overrides are replaced by their parent series."))))
        .when(missing!=0,|v|v.child(row().gap_2().flex_wrap().child(format!("{missing} unchanged events are no longer in this feed"))
            .child(act(cx,if r.cleanup{"Keep missing events"}else{"Also remove missing events"},Command::Cleanup))))
        .child(row().gap_2().flex_wrap()
            .child(act(cx,"Cancel",Command::Cancel))
            .child(act(cx,if added+updated+r.removed()==0{"Keep session link"}else if r.removed()!=0{"Apply including removals"}else{"Apply changes"},Command::Apply)
                .bg(chrome(if r.removed()!=0{0x752737}else{0x733159})))
            .when(r.page>0,|v|v.child(act(cx,"Previous",Command::Turn(false))))
            .when(pages>1,|v|v.child(format!("Page {} of {pages}",r.page+1)))
            .when(r.page+1<pages,|v|v.child(act(cx,"Next",Command::Turn(true)))));
    for delta in r.changes.iter().skip(r.page * PAGE).take(PAGE) {
        let (name, ink, first, second) = match *delta {
            Change::Add(i) => ("New", 0x74edad, &r.after.events[i], None),
            Change::Update(j, i) => (
                "Update",
                0xffc87f,
                &r.before.events[j],
                Some(&r.after.events[i]),
            ),
            Change::Override(j) => ("Remove old override", 0xff91a9, &r.before.events[j], None),
            Change::Missing(j) if r.cleanup => {
                ("Remove missing", 0xff91a9, &r.before.events[j], None)
            }
            Change::Missing(j) => ("Keep missing", 0xbcbccc, &r.before.events[j], None),
        };
        let mut card = col()
            .gap_1()
            .flex_none()
            .p_2()
            .rounded_md()
            .bg(chrome(0x242832))
            .child(
                div()
                    .text_color(rgb(ink))
                    .font_weight(FontWeight::BOLD)
                    .child(name),
            )
            .child(show_event(first));
        if let Some(new) = second {
            card = card
                .child(note(if first.source != new.source {
                    "Replace with • schedule or recurrence changed"
                } else {
                    "Replace with"
                }))
                .child(show_event(new));
        }
        view = view.child(card);
    }
    view
}
impl Desk {
    pub(in crate::planning) fn feed_panel(&self, cx: &Context<Self>) -> Div {
        let feeds = &self.planner.feeds;
        let view = col().w_full().gap_3().child(
            row()
                .flex_wrap()
                .gap_3()
                .child(act(cx, "Back to calendar", Command::Close))
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(19.))
                        .child("Calendar feeds"),
                ),
        );
        match &feeds.stage{
            Stage::Input(field)=>{
                let mut view=view.child("Import or refresh a calendar")
                    .child(note("Paste a private HTTPS or webcal link. It stays in memory for this session. Only events you apply are saved. There is no background refresh."))
                    .child(div().w_full().flex_none().child(Input::new(field)))
                    .child(row().child(act(cx,"Review host",Command::Prepare).bg(chrome(0x733159))));
                if !feeds.sources.is_empty(){view=view.child("Session links").child(note("Forgetting a link keeps its events in your calendar."));}
                for (i,source) in feeds.sources.iter().enumerate(){
                    view=view.child(row().gap_2().flex_wrap().child(format!("{}   {}",i+1,source.link.host))
                        .child(act(cx,"Refresh",Command::Refresh(i)))
                        .child(act(cx,"Forget",Command::Forget(i))));
                }
                view
            }
            Stage::Confirm(link)=>view.child("Confirm the calendar provider")
                .child(div().font_weight(FontWeight::BOLD).child(format!("https://{}",link.host)))
                .child(note("Download once over HTTPS from the host above. Your private path and query go only to this provider. Redirects are blocked. Nothing is saved until you approve the preview."))
                .child(row().gap_2().flex_wrap().child(act(cx,"Cancel",Command::Cancel))
                    .child(act(cx,"Download preview",Command::Download).bg(chrome(0x733159)))),
            Stage::Busy(_)=>view.child("Downloading and checking the calendar…")
                .child(row().child(act(cx,"Cancel",Command::Cancel))),
            Stage::Check(r)=>changes(view,r,cx),
            Stage::Closed=>view,
        }
    }
}
