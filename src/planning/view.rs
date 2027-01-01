use super::model::*;
use super::{Action, EventForm};
use crate::{Cmd, Desk, Field, col, row};
use chrono::{Datelike, Days, Local};
use gpui::{prelude::*, *};
use gpui_component::input::Input;

const PANEL: u32 = 0x242832;
const RAISED: u32 = 0x343a49;
const ACCENT: u32 = 0xf0008c;
const MUTED: u32 = 0xbcbccc;
const FOCUS: u32 = 0x733159;

fn button(
    cx: &Context<Desk>,
    label: impl crate::locale::ButtonLabel,
    action: Action,
) -> Stateful<Div> {
    let key = SharedString::from(format!("planner-{action:?}"));
    row()
        .id(key)
        .px_2()
        .h(px(29.))
        .gap_1()
        .flex_none()
        .cursor_pointer()
        .justify_center()
        .bg(crate::theme::chrome(RAISED))
        .hover(|s| s.bg(crate::theme::chrome(0x454d61)))
        .active(|s| {
            s.bg(crate::theme::chrome(FOCUS))
                .text_color(crate::theme::accent_text())
        })
        .child(div().min_w_0().truncate().child(label.localized()))
        .on_click(cx.listener(move |d, _, w, cx| d.handle(Cmd::Plan(action.clone()), w, cx)))
}
fn caption(text: &str) -> Div {
    div()
        .text_color(crate::theme::chrome(0xff6cb4))
        .font_weight(FontWeight::BOLD)
        .child(text.to_owned())
}
fn field(label: &'static str, input: &Field) -> Div {
    col()
        .gap_1()
        .min_w_0()
        .flex_1()
        .child(
            div()
                .text_color(crate::theme::chrome(MUTED))
                .child(crate::locale::tr(label)),
        )
        .child(Input::new(input))
}
fn checkbox(cx: &Context<Desk>, title: &str, checked: bool, action: Action) -> Stateful<Div> {
    button(
        cx,
        &format!("{}  {title}", if checked { "✓" } else { "○" }),
        action,
    )
    .when(checked, |d| {
        d.bg(crate::theme::chrome(FOCUS))
            .text_color(crate::theme::accent_text())
    })
}
fn space() -> Div {
    div().flex_1()
}
fn action_name(action: &Trigger) -> &'static str {
    match action {
        Trigger::Notice => "Reminder",
        Trigger::Show(_) => "Start show",
        Trigger::Timer(_) => "Start timer",
        Trigger::Next => "Next slide",
        Trigger::Previous => "Previous slide",
        Trigger::Clear => "Clear all",
    }
}
fn confirm(cx: &Context<Desk>, action: Action, delete: &'static str) -> Div {
    row()
        .gap_1()
        .child(button(cx, "Cancel", Action::Dismiss))
        .child(button(cx, delete, action).bg(rgb(0x91263f)))
}
impl Desk {
    pub fn timer_tray(&self, cx: &Context<Self>) -> (Div, Div) {
        let header = row()
            .gap_2()
            .child(
                button(cx, "+  Timer", Action::NewTimer)
                    .bg(crate::theme::chrome(FOCUS))
                    .text_color(crate::theme::accent_text()),
            )
            .child(button(cx, "Pause all", Action::PauseAll))
            .child(button(cx, "Stop all", Action::ResetAll))
            .child(self.timer_undo_buttons(cx));
        (header, self.timer_rows(900., cx))
    }
    pub fn planning_panel(&self, main: Div, width: f32, cx: &Context<Self>) -> Div {
        let mut panel = col()
            .id("planning")
            .size_full()
            .overflow_y_scroll()
            .p_3()
            .gap_2();
        if let Some(message) = &self.planner.load_error {
            panel = panel.child(
                div()
                    .text_color(crate::theme::chrome(0xffce56))
                    .child(message.clone()),
            );
        }
        let content = if self.page == "Timers" {
            self.timer_editor(width, cx)
        } else if self.planner.feeds.opened() {
            self.feed_panel(cx)
        } else if let Some(form) = &self.planner.event_form {
            self.event_editor(form, cx)
        } else {
            self.calendar(width, cx)
        };
        main.child(panel.child(content.flex_none()))
    }
    fn timer_rows(&self, width: f32, cx: &Context<Self>) -> Div {
        let p = &self.planner;
        let tick = p.tick();
        let mut list = col().w_full().gap_1().flex_none();
        let mut rows = p.timers().collect::<Vec<_>>();
        rows.sort_by_cached_key(|t| t.name.to_lowercase());
        if rows.is_empty() {
            return list.child(
                div()
                    .p_2()
                    .text_color(crate::theme::chrome(MUTED))
                    .child("Add a timer or choose a calendar event to count down to."),
            );
        }
        for t in rows {
            let run = p.running.get(&t.id).copied().unwrap_or_default();
            let live = t.display(&run, tick, &p.library.events);
            let selected = self
                .screen
                .named_timer
                .as_ref()
                .is_some_and(|v| v.id == t.id);
            let key = || t.id.clone();
            let category = match t.target {
                Target::Counter if t.start < t.end => "Count up",
                Target::Counter => "Countdown",
                Target::Clock(_) => "Clock",
                Target::Event(_) => "Event",
            };
            let details = row()
                .gap_2()
                .min_w_0()
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::BOLD)
                                .child(t.name.clone()),
                        )
                        .child(
                            div()
                                .text_color(crate::theme::chrome(MUTED))
                                .text_size(px(11.))
                                .child(category),
                        ),
                )
                .child(
                    div()
                        .text_size(px(19.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(live.color))
                        .child(live.label),
                );
            let controls = if p.confirmation.as_deref() == Some(t.id.as_str()) {
                confirm(cx, Action::ConfirmTimer(key()), "Delete timer")
            } else {
                row()
                    .gap_1()
                    .flex_wrap()
                    .when(t.target == Target::Counter, |d| {
                        d.child(button(
                            cx,
                            if run.running() && !t.finished(&run, tick) {
                                "Pause"
                            } else {
                                "Play"
                            },
                            Action::Toggle(key()),
                        ))
                        .child(button(cx, "Reset", Action::Reset(key())))
                    })
                    .child(
                        button(
                            cx,
                            if selected {
                                crate::locale::tr("Hide")
                            } else {
                                crate::locale::show_verb()
                            },
                            Action::Show(key()),
                        )
                        .when(selected, |d| {
                            d.bg(crate::theme::chrome(FOCUS))
                                .text_color(crate::theme::accent_text())
                        }),
                    )
                    .child(button(cx, "Edit", Action::EditTimer(key())))
                    .child(button(cx, "Delete", Action::DeleteTimer(key())))
            };
            let content = if width >= 600. {
                row().gap_3().child(details.flex_1()).child(controls)
            } else {
                col().gap_2().child(details).child(controls)
            };
            let line = col()
                .bg(crate::theme::chrome(PANEL))
                .px_2()
                .py_1()
                .gap_1()
                .flex_none()
                .border_l_2()
                .border_color(crate::theme::chrome(if selected { ACCENT } else { RAISED }))
                .child(content)
                .when_some(live.progress, |d, v| {
                    d.child(div().h(px(2.)).w(relative(v)).bg(rgb(live.color)))
                });
            list = list.child(line);
        }
        list
    }
    fn timer_undo_buttons(&self, cx: &Context<Self>) -> Div {
        let history = &self.planner.timer_history;
        row()
            .gap_1()
            .when(history.has(false), |d| {
                d.child(button(cx, "Undo timer edit", Action::TimerHistory(false)))
            })
            .when(history.has(true), |d| {
                d.child(button(cx, "Redo timer edit", Action::TimerHistory(true)))
            })
    }
    fn timer_editor(&self, width: f32, cx: &Context<Self>) -> Div {
        let p = &self.planner;
        let f = &p.timer_form;
        let t = &f.spec;
        let editing = p.spec(&t.id).is_some();
        let kind = match &t.target {
            Target::Counter => "Counter",
            Target::Clock(_) => "Time of day",
            Target::Event(_) => "Until event",
        };
        let mut content = col()
            .gap_2()
            .p_3()
            .bg(crate::theme::chrome(PANEL))
            .child(
                row()
                    .gap_2()
                    .child(caption(if editing { "Edit timer" } else { "New timer" }))
                    .child(space())
                    .child(button(cx, "+  New", Action::NewTimer))
                    .child(
                        button(cx, "Save timer", Action::SaveTimer)
                            .bg(crate::theme::chrome(FOCUS))
                            .text_color(crate::theme::accent_text()),
                    ),
            )
            .when(
                p.timer_history.has(false) || p.timer_history.has(true),
                |d| d.child(self.timer_undo_buttons(cx)),
            )
            .child(row().gap_2().child(field("Name", &f.name)).child(
                col().gap_1().child("Type").child(button(
                    cx,
                    &format!("{kind}   ›"),
                    Action::ChangeTarget,
                )),
            ));
        content = match &t.target {
            Target::Counter => content
                .child(
                    row()
                        .gap_2()
                        .child(field("Start", &f.start))
                        .child(field("End", &f.end))
                        .child(field("Warn at", &f.warn)),
                )
                .child(div().text_color(crate::theme::chrome(MUTED)).child(
                    "Enter seconds, MM:SS or HH:MM:SS. To count up, set End higher than Start.",
                )),
            Target::Clock(_) => content.child(
                row()
                    .gap_2()
                    .child(field("Local target time", &f.clock))
                    .child(field("Warn at", &f.warn)),
            ),
            Target::Event(id) => content
                .child(row().child(field("Warn at", &f.warn)))
                .child(caption("Calendar event"))
                .when(p.library.events.is_empty(), |d| {
                    d.child("Create a calendar event first.")
                })
                .child(
                    row()
                        .gap_1()
                        .flex_wrap()
                        .children(p.library.events.iter().map(|e| {
                            button(
                                cx,
                                &format!("{}  {}", e.from.format("%d %b"), e.name),
                                Action::ChooseEvent(e.id.clone()),
                            )
                            .max_w(px(220.))
                            .when(e.id == *id, |d| {
                                d.bg(crate::theme::chrome(FOCUS))
                                    .text_color(crate::theme::accent_text())
                            })
                        })),
                ),
        };
        col()
            .gap_3()
            .child(
                content.child(
                    row()
                        .gap_1()
                        .flex_wrap()
                        .child(checkbox(cx, "Hours", t.hours, Action::Hours))
                        .child(checkbox(cx, "Overflow", t.overflow, Action::Overflow))
                        .child(checkbox(cx, "Flash", t.flash, Action::WarnFlash))
                        .when(t.target == Target::Counter, |d| {
                            d.child(checkbox(cx, "Progress bar", t.bar, Action::Bar))
                        }),
                ),
            )
            .child(
                row()
                    .gap_1()
                    .child(caption("Timers"))
                    .child(space())
                    .child(button(cx, "Pause all", Action::PauseAll))
                    .child(button(cx, "Stop all", Action::ResetAll)),
            )
            .child(self.timer_rows(width, cx))
    }
    fn calendar(&self, width: f32, cx: &Context<Self>) -> Div {
        let p = &self.planner;
        let date = p.day;
        let today = Local::now().date_naive();
        let first = date.with_day(1).unwrap();
        let anchor = first
            .checked_sub_days(Days::new(first.weekday().num_days_from_monday() as u64))
            .unwrap();
        let mut calendar =
            col()
                .gap_1()
                .child(
                    row()
                        .gap_1()
                        .flex_wrap()
                        .child(button(cx, "‹", Action::Month(-1)))
                        .child(
                            div()
                                .text_size(px(18.))
                                .font_weight(FontWeight::BOLD)
                                .px_2()
                                .child(date.format("%B %Y").to_string()),
                        )
                        .child(button(cx, "›", Action::Month(1)))
                        .child(button(cx, "Today", Action::Today))
                        .child(button(cx, "Import .ics", Action::ImportCalendar))
                        .child(button(
                            cx,
                            "Calendar feeds",
                            Action::Feed(super::subscription::Command::Open),
                        ))
                        .child(button(cx, "Export .ics", Action::ExportCalendar))
                        .child(space())
                        .child(
                            button(cx, "+  Event", Action::NewEvent)
                                .bg(crate::theme::chrome(FOCUS))
                                .text_color(crate::theme::accent_text()),
                        ),
                )
                .child(row().gap_1().children(
                    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map(|day| {
                        div()
                            .flex_1()
                            .text_center()
                            .text_color(crate::theme::chrome(MUTED))
                            .child(day)
                    }),
                ));
        for week in 0..6 {
            let mut cells = row().gap_1();
            for col in 0..7 {
                let day = anchor.checked_add_days(Days::new(week * 7 + col)).unwrap();
                let mut events = p
                    .library
                    .events
                    .iter()
                    .filter(|e| e.overlaps(day).is_some());
                let first = events.next();
                let more = events.count();
                let selected = day == date;
                let cell =
                    crate::col()
                        .flex_1()
                        .min_w_0()
                        .h(px(if width >= 620. { 54. } else { 44. }))
                        .gap_1()
                        .px_1()
                        .py_1()
                        .id(SharedString::from(format!("day-{day}")))
                        .bg(crate::theme::chrome(if selected { FOCUS } else { PANEL }))
                        .border_1()
                        .border_color(crate::theme::chrome(if day == today {
                            ACCENT
                        } else {
                            PANEL
                        }))
                        .when(day.month() != date.month(), |d| d.opacity(0.55))
                        .cursor_pointer()
                        .hover(|d| d.bg(crate::theme::chrome(RAISED)))
                        .on_click(cx.listener(move |d, _, w, cx| {
                            d.handle(Cmd::Plan(Action::Day(day)), w, cx)
                        }))
                        .child(
                            row()
                                .child(day.day().to_string())
                                .child(space())
                                .when(more > 0, |d| d.child(format!("+{more}"))),
                        )
                        .when_some(first, |d, e| {
                            d.child(
                                div()
                                    .border_l_2()
                                    .border_color(rgb(e.color))
                                    .pl_1()
                                    .truncate()
                                    .text_size(px(11.))
                                    .child(e.name.clone()),
                            )
                        });
                cells = cells.child(cell);
            }
            calendar = calendar.child(cells);
        }
        calendar = calendar.child(
            row()
                .gap_1()
                .pt_2()
                .flex_wrap()
                .child(caption(&date.format("%A, %d %B").to_string()))
                .child(space())
                .child(
                    button(
                        cx,
                        if p.schedule.paused {
                            "Resume schedule"
                        } else {
                            "Pause schedule"
                        },
                        Action::PauseSchedule,
                    )
                    .when(p.schedule.paused, |d| {
                        d.bg(crate::theme::chrome(FOCUS))
                            .text_color(crate::theme::accent_text())
                    }),
                ),
        );
        let mut events = p
            .library
            .events
            .iter()
            .filter_map(|e| Some((e.overlaps(date)?, e)))
            .collect::<Vec<_>>();
        events.sort_by_key(|(when, _)| *when);
        if events.is_empty() {
            return calendar.child(
                div()
                    .text_color(crate::theme::chrome(MUTED))
                    .p_2()
                    .child("No events on this date."),
            );
        }
        for (start, e) in events {
            let end = start.checked_add_signed(e.to - e.from).unwrap_or(start);
            let range = if e.all_day {
                "All day".into()
            } else if end.date() == start.date() {
                format!(
                    "{} – {}",
                    start.format(crate::welcome::clock::pattern(false)),
                    end.format(crate::welcome::clock::pattern(false))
                )
            } else {
                let pattern = if crate::welcome::clock::current() {
                    "%d %b %H:%M"
                } else {
                    "%d %b %-I:%M %p"
                };
                format!("{} – {}", start.format(pattern), end.format(pattern))
            };
            let card = col()
                .bg(crate::theme::chrome(PANEL))
                .border_l_2()
                .border_color(rgb(e.color))
                .p_2()
                .gap_1()
                .child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .child(div().font_weight(FontWeight::BOLD).child(range))
                        .child(e.name.clone())
                        .child(space())
                        .child(button(cx, "Edit", Action::EditEvent(e.id.clone()))),
                )
                .when(!e.location.is_empty(), |v| {
                    v.child(
                        div()
                            .text_color(crate::theme::chrome(MUTED))
                            .child(e.location.clone()),
                    )
                })
                .when(!e.notes.is_empty(), |v| v.child(e.notes.clone()))
                .child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .child(if let Some(s) = &e.source {
                            format!("iCalendar • {}", s.zone_name())
                        } else {
                            action_name(&e.action).to_owned()
                        })
                        .child(e.frequency.name())
                        .child(space())
                        .child(button(
                            cx,
                            "Create countdown",
                            Action::EventTimer(e.id.clone()),
                        )),
                );
            calendar = calendar.child(card);
        }
        calendar
    }
    fn event_editor(&self, f: &EventForm, cx: &Context<Self>) -> Div {
        let p = &self.planner;
        let e = &f.event;
        let editing = p.library.events.iter().any(|a| a.id == e.id);
        let mut form = col()
            .gap_2()
            .p_3()
            .bg(crate::theme::chrome(PANEL))
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(caption(if editing { "Edit event" } else { "New event" }))
                    .child(space())
                    .child(button(cx, "Cancel", Action::CancelEvent))
                    .child(
                        button(cx, "Save event", Action::SaveEvent)
                            .bg(crate::theme::chrome(FOCUS))
                            .text_color(crate::theme::accent_text()),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .child(field("Name", &f.name))
                    .child(field("Location", &f.location)),
            );
        if let Some(source) = &e.source {
            form=form.child(caption(&format!("iCalendar • {} • {}",source.zone_name(),e.frequency.name())))
                .child(format!("{} – {}",e.from,e.to))
                .child(div().text_color(crate::theme::chrome(MUTED)).child("Update dates and repeat rules in the original calendar, then reimport it. Imported events cannot run actions."));
        } else {
            form = form
                .child(
                    row()
                        .gap_2()
                        .child(field("Start date", &f.start))
                        .child(field("End date", &f.end)),
                )
                .child(
                    row()
                        .gap_2()
                        .child(checkbox(cx, "All day", e.all_day, Action::AllDay))
                        .when(!e.all_day, |d| {
                            d.child(field("From", &f.from_time))
                                .child(field("To", &f.to_time))
                        }),
                )
                .child(
                    row()
                        .gap_2()
                        .flex_wrap()
                        .child(caption("Repeat"))
                        .child(button(
                            cx,
                            &format!("{}   ›", e.frequency.name()),
                            Action::Repeat,
                        )),
                );
            if e.frequency != Frequency::Once {
                form=form.child(row().gap_2().child(field("Every",&f.interval))
                .child(field("Occurrences",&f.count)).child(field("Through",&f.until)))
                .child(div().text_color(crate::theme::chrome(MUTED)).child("Edit and delete apply to the whole series. Leave both limits blank to repeat indefinitely."));
            }
            form = form.child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(caption("At start"))
                    .child(button(
                        cx,
                        &format!("{}   ›", action_name(&e.action)),
                        Action::ChangeAction,
                    )),
            );
            form = match &e.action {
                Trigger::Show(key) => form.child(row().gap_1().flex_wrap().children(
                    self.project().shows.iter().map(|show| {
                        button(
                            cx,
                            show.name().to_owned(),
                            Action::SetAction(Trigger::Show(show.key.clone())),
                        )
                        .max_w(px(210.))
                        .when(show.key == *key, |d| {
                            d.bg(crate::theme::chrome(FOCUS))
                                .text_color(crate::theme::accent_text())
                        })
                    }),
                )),
                Trigger::Timer(key) => form
                    .when(p.library.timers.is_empty(), |d| {
                        d.child("Save a timer in Timers first.")
                    })
                    .child(
                        row()
                            .gap_1()
                            .flex_wrap()
                            .children(p.library.timers.iter().map(|timer| {
                                button(
                                    cx,
                                    &timer.name,
                                    Action::SetAction(Trigger::Timer(timer.id.clone())),
                                )
                                .max_w(px(210.))
                                .when(timer.id == *key, |d| {
                                    d.bg(crate::theme::chrome(FOCUS))
                                        .text_color(crate::theme::accent_text())
                                })
                            })),
                    ),
                _ => form,
            };
            if e.action != Trigger::Notice {
                form=form.child(div().text_color(crate::theme::chrome(0xffce56)).child("This action changes live output. It runs only while the app is open, unlocked and outside Edit."));
            }
        }
        form = form
            .child(row().gap_2().child(caption("Color")).children(
                [0xf0008c, 0x945bff, 0x418ff5, 0x14b48a, 0xffb641, 0xe65070].map(|c| {
                    button(cx, "", Action::Color(c))
                        .size(px(24.))
                        .bg(rgb(c))
                        .when(c == e.color, |b| b.border_2().border_color(rgb(0xffffff)))
                }),
            ))
            .child(Input::new(&f.notes).h(px(74.)));
        if editing {
            let series = e.frequency != Frequency::Once;
            if p.confirmation.as_ref() == Some(&e.id) {
                form = form.child(confirm(
                    cx,
                    Action::ConfirmEvent(e.id.clone()),
                    if series {
                        "Delete series"
                    } else {
                        "Delete event"
                    },
                ));
            } else {
                form = form.child(button(
                    cx,
                    if series {
                        "Delete series…"
                    } else {
                        "Delete event…"
                    },
                    Action::DeleteEvent(e.id.clone()),
                ));
            }
        }
        form
    }
}
