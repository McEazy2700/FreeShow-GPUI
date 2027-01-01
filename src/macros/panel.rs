use super::*;
use model::{Arg, TYPES};

fn bar() -> Div {
    row().flex_none().gap_2().flex_wrap()
}
fn label(s: impl Into<SharedString>) -> Div {
    let s = s.into();
    div()
        .text_color(rgb(0xff60b6))
        .font_weight(FontWeight::BOLD)
        .flex_none()
        .child(s)
}
fn fill(s: impl Into<SharedString>) -> Div {
    let s = s.into();
    div().flex_1().min_w(px(105.)).truncate().child(s)
}
fn button(cx: &Context<Desk>, name: impl crate::locale::ButtonLabel, b: Button) -> Stateful<Div> {
    let name = name.localized();
    let color = match b {
        Button::Play | Button::Quick(_) => 0x256252,
        Button::Arm | Button::ArmOutput | Button::AllowApi => 0x9d145d,
        Button::Stop | Button::RevokeApi(_) | Button::Edit(Edit::Delete) => 0x9c2542,
        _ => 0x343c4e,
    };
    row()
        .id(SharedString::from(format!("macro-{b:?}")))
        .flex_none()
        .px_2()
        .h(px(28.))
        .rounded_sm()
        .bg(rgb(color))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x505f75)))
        .child(name)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.macro_button(b.clone(), w, cx) {
                d.macros.notice = e.to_string();
                d.status = d.macros.notice.clone();
            }
            cx.notify();
        }))
}
impl Desk {
    pub(crate) fn macro_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        let deck = &self.macros;
        let title = if let Some(run) = &deck.running {
            format!("Action {} / {} • Stop", run.next, run.plan.steps.len())
        } else if deck.controller.count() > 0 {
            format!(
                "{} API • {} local • Stop",
                deck.controller.count(),
                deck.armed.len()
            )
        } else if !deck.armed.is_empty() {
            format!("{} armed • Stop", deck.armed.len())
        } else {
            return head;
        };
        head.child(
            div()
                .id("actions-emergency")
                .h_full()
                .child(button(cx, title, Button::Stop).h_full().ml_2()),
        )
    }
    pub(crate) fn macro_buttons(&self, cx: &Context<Self>) -> Div {
        let mut buttons = bar().child(ui::button(cx, "play", "Actions", Page("Actions")));
        for (target, plan) in &self.macros.armed {
            if matches!(target, Target::Button(_)) {
                buttons =
                    buttons.child(button(cx, plan.name.clone(), Button::Quick(target.clone())));
            }
        }
        buttons.child(self.history_link(cx))
    }
    pub(crate) fn macros_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let deck = &self.macros;
        let key = &deck.selected;
        let table = entries(self.project());
        let selected = table.get(key).filter(|doc| doc.is_object());
        let cue_target = Target::Slide(self.selection.show, self.selection.cue);
        let mut top = col().gap_2().flex_none().child(
            bar()
                .child(label("Actions"))
                .child(div().flex_1())
                .child(ui::button(
                    cx,
                    "timer",
                    "Action history",
                    Page("Action history"),
                ))
                .child(ui::button(cx, "back", "Show", Page("Show"))),
        );
        if !deck.notice.is_empty() {
            top = top.child(div().text_color(rgb(0xffcf91)).child(deck.notice.clone()))
        }
        if deck.running.is_some() || !deck.armed.is_empty() || deck.controller.count() > 0 {
            let status = deck
                .running
                .as_ref()
                .map(|r| format!("{} • {} / {}", r.plan.name, r.next, r.plan.steps.len()))
                .unwrap_or_else(|| {
                    if deck.controller.count() > 0 {
                        format!(
                            "{} approved for API • {} armed locally",
                            deck.controller.count(),
                            deck.armed.len()
                        )
                    } else {
                        format!("{} armed for this session", deck.armed.len())
                    }
                });
            top = top.child(bar().child(fill(status)).child(button(
                cx,
                "Stop and disarm",
                Button::Stop,
            )));
        }
        let mut list = col()
            .id(if deck.review.is_some() {
                "action-review"
            } else {
                "action-list"
            })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_2()
            .pr_2();
        let main = main.p_3().gap_3().text_sm().child(top);
        if let Some(plan) = &deck.review {
            list=list.child(label(format!("Review • {}",plan.name)))
                .child("These steps can change live output and play media attached to slides. Arming lasts only for this session. Project edits and output locks disarm actions.");
            for (i, step) in plan.steps.iter().enumerate() {
                list = list.child(div().flex_none().p_2().bg(rgb(0x262b39)).child(format!(
                    "{}   {}",
                    i + 1,
                    step.label
                )));
            }
            let pin = if matches!(plan.target, Target::Slide(..)) {
                "Arm on this slide"
            } else {
                "Pin to Functions"
            };
            list = list.child(
                bar()
                    .child(button(cx, "Cancel", Button::Back))
                    .child(button(cx, "Run once", Button::Play))
                    .child(button(cx, pin, Button::Arm))
                    .when(matches!(plan.target, Target::Button(_)), |d| {
                        d.child(button(cx, "Arm output clicks", Button::ArmOutput))
                    }),
            );
            if matches!(plan.target, Target::Button(_)) {
                list=list.child("Arm output clicks also lets matching slide items run this action on the audience display. Choose Pin to Functions for operator use only.");
                if self.api_running() {
                    list=list.child("Allow authenticated API clients to run these steps repeatedly, including live changes and saved variable edits? Relative steps follow the current selection. Controllers can enable or disable their access until you revoke it.")
                        .child(bar().child(button(cx,"Allow API control",Button::AllowApi)));
                } else {
                    list=list.child("To allow a controller to run this action, start the local API and review it again.");
                }
            }
            return main.child(list);
        }
        list = list.child(label("Project actions")).child(
            bar()
                .child(div().flex_1().min_w(px(140.)).child(Input::new(&deck.name)))
                .child(button(cx, "New", Button::Edit(Edit::Create)))
                .when(selected.is_some(), |d| {
                    d.child(button(cx, "Rename", Button::Edit(Edit::Rename)))
                }),
        );
        let names = table.as_object();
        for (id, doc) in names.into_iter().flatten().take(model::MAX_ACTIONS) {
            if model::checked(id).is_err() {
                continue;
            }
            let name = string(&doc["name"]).chars().take(120).collect::<String>();
            let target = Target::Button(id.clone());
            let mut line = bar()
                .p_1()
                .bg(rgb(if key == id { 0x4c2a48 } else { 0x242832 }))
                .child(fill(name))
                .child(button(cx, "Edit", Button::Select(id.clone())))
                .child(button(cx, "Review", Button::Review(target.clone())));
            if let Some(enabled) = deck.controller.enabled(id) {
                line = line
                    .child(label(if enabled {
                        "API enabled"
                    } else {
                        "API disabled"
                    }))
                    .child(button(cx, "Revoke API", Button::RevokeApi(id.clone())));
            }
            if deck.output_buttons.contains(id) {
                line = line.child(label("Output clicks"));
            }
            if deck.armed.contains_key(&target) {
                line = line
                    .child(button(cx, "Run", Button::Quick(target.clone())))
                    .child(button(cx, "Unpin", Button::Unarm(target)));
            }
            list = list.child(line);
        }
        if names.is_some_and(|n| n.len() > model::MAX_ACTIONS) {
            list = list.child("Showing the first 256 project actions")
        }
        let slide = rows(self.show(), self.cue());
        list = list.child(label(format!(
            "Slide {} • {}",
            self.selection.cue + 1,
            self.show().name()
        )));
        if !slide.is_null()
            && slide
                .as_array()
                .is_some_and(|a| a.iter().any(|v| !immediate(v)))
        {
            let mut link = bar().child(button(
                cx,
                "Review slide actions",
                Button::Review(cue_target.clone()),
            ));
            if deck.armed.contains_key(&cue_target) {
                link = link.child(button(cx, "Disarm slide", Button::Unarm(cue_target)));
            }
            list = list.child(link);
        }
        let Some(doc) = selected else {
            return main.child(list.child("Choose an action or enter a name to create one. Attach an action to a layout slide, then review and arm it to trigger when presented."));
        };
        let bound = slide
            .as_array()
            .is_some_and(|a| a.iter().any(|v| model::linked(v, key)));
        list = list.child(
            bar()
                .child(button(
                    cx,
                    if bound {
                        "Detach from slide"
                    } else {
                        "Attach to slide"
                    },
                    Button::Edit(Edit::Attach(!bound)),
                ))
                .child(button(
                    cx,
                    "Add this slide as a step",
                    Button::Edit(Edit::Current),
                )),
        );
        list=list.child(label(format!("Edit • {}",string(&doc["name"]).chars().take(120).collect::<String>())))
            .child(div().text_color(rgb(0xb8c4d7)).child(format!("Action ID • {key}")))
            .child("Enter a value to add or update a step. Use seconds for waits and seeks. Slide and item numbers start at 1.")
            .child(Input::new(&deck.input));
        let mut tabs = bar();
        let categories = ["Slides", "Clearing", "Timers", "Playback", "Actions"];
        let cuts = [0, 11, 19, 26, 33, TYPES.len()];
        for (i, title) in categories.iter().enumerate() {
            tabs = tabs.child(
                button(cx, *title, Button::Palette(i))
                    .when(i == deck.palette, |b| b.bg(rgb(0x92205b))),
            );
        }
        list = list.child(tabs);
        let tab = deck.palette.min(categories.len() - 1);
        if tab == 4 {
            list = list.child(label(
                "Change variable • Name | operation | value  •  Score | increment | 2",
            ));
        }
        let mut add = bar();
        for (i, t) in TYPES.iter().enumerate().take(cuts[tab + 1]).skip(cuts[tab]) {
            add = add.child(button(cx, format!("+ {}", t.1), Button::Edit(Edit::Add(i))));
        }
        list = list.child(add);
        let triggers = doc["triggers"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        list = list.child(label(format!("{} steps", triggers.len())));
        for (i, k) in triggers.iter().take(model::MAX_STEPS).enumerate() {
            let k = string(k);
            let args = &doc["actionValues"][k];
            let title = model::label(k, args);
            let mut line =
                bar()
                    .p_2()
                    .bg(rgb(0x242832))
                    .child(fill(format!("{}   {}", i + 1, title)));
            if model::spec(k).is_some_and(|t| t.2 != Arg::None) {
                line = line.child(button(cx, "Set value", Button::Edit(Edit::Update(i))));
            }
            if i > 0 {
                line = line.child(button(cx, "↑", Button::Edit(Edit::Shift(i, -1))))
            }
            if i + 1 < triggers.len() {
                line = line.child(button(cx, "↓", Button::Edit(Edit::Shift(i, 1))))
            }
            line = line
                .child(button(cx, "Copy", Button::Edit(Edit::Duplicate(i))))
                .child(button(cx, "Remove", Button::Edit(Edit::Remove(i))));
            list = list.child(line);
        }
        list = list.child(label("Audience buttons • linked repeats share assignments"));
        for layer in self.cue().layers.iter().take(128) {
            let i = layer.item;
            let item = &self.show().data["slides"][&self.cue().id]["items"][i];
            if item.is_null() {
                continue;
            }
            let title = if layer.text.is_empty() {
                string(&item["type"])
            } else {
                &layer.text
            };
            let mut line = bar().child(fill(format!(
                "{}  {}",
                i + 1,
                title.chars().take(36).collect::<String>()
            )));
            for (edge, assign, remove) in [
                ("press", "On press", "Remove press"),
                ("release", "On release", "Remove release"),
            ] {
                let slot = string(&item["button"][edge]);
                if !slot.is_empty() && slot != key {
                    line = line.child(fill(format!("{edge} • {}", string(&table[slot]["name"]))));
                } else {
                    line = line.child(button(
                        cx,
                        if slot == key { remove } else { assign },
                        Button::Edit(Edit::Bind(i, edge, slot != key)),
                    ));
                }
            }
            list = list.child(line);
        }
        let mut manage = bar().child(button(cx, "Duplicate action", Button::Edit(Edit::Copy)));
        if deck.deleting {
            manage = manage
                .child("Linked buttons will stop working.")
                .child(button(cx, "Cancel", Button::CancelDelete))
                .child(button(cx, "Confirm delete", Button::Edit(Edit::Delete)));
        } else {
            manage = manage.child(button(cx, "Delete action…", Button::Delete));
        }
        main.child(list.child(manage))
    }
}
