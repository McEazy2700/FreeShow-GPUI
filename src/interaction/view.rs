use super::{Action, Desk, V, edit, string};
use crate::{Cmd, col, row, theme::chrome, ui::button};
use Action::*;
use gpui::{Context, Div, FontWeight, Stateful, div, prelude::*, px};
use gpui_component::input::Input;

fn bar() -> Div {
    row().flex_none().flex_wrap().gap_2()
}
fn press(cx: &Context<Desk>, label: impl crate::locale::ButtonLabel, a: Action) -> Stateful<Div> {
    button(cx, "", label, Cmd::Interaction(a))
        .rounded_sm()
        .bg(chrome(0x343949))
}
fn selected(b: Stateful<Div>, on: bool) -> Stateful<Div> {
    b.when(on, |b| b.bg(chrome(0x922561)))
}
fn label(text: impl Into<String>) -> Div {
    div()
        .flex_none()
        .font_weight(FontWeight::BOLD)
        .text_color(chrome(0xff64bb))
        .child(text.into())
}
fn note(text: impl Into<String>) -> Div {
    div()
        .flex_none()
        .text_sm()
        .text_color(chrome(0xbcbccc))
        .child(text.into())
}
fn array(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn fields(cx: &Context<Desk>) -> Div {
    let mut items = bar();
    for (name, k) in [
        ("Question", "interaction_question"),
        ("Options", "interaction_input_options"),
        ("Time", "interaction_time"),
        ("People", "interaction_players_count"),
        ("Names", "interaction_players"),
        ("Answer", "interaction_answer"),
        ("Latest", "interaction_player_answer_latest"),
        ("Responses", "interaction_player_answers"),
        ("Percentages", "interaction_option_percentages"),
        ("Leaderboard", "interaction_leaderboard"),
    ] {
        items = items.child(press(cx, name, Copy(k)));
    }
    col().flex_none().gap_2().child(label("Copy field")).child(note("Paste a field into a slide or stage label. Questions, options, timer and count follow the host. Publish results to share names, scores and answers.")).child(items)
}
impl Desk {
    pub(crate) fn interaction_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let p = &self.interaction;
        let mut body = col()
            .id("interaction-list")
            .size_full()
            .overflow_y_scroll()
            .gap_3()
            .p_3();
        body = body.child(
            bar()
                .child(label("Interactions"))
                .child(div().flex_1())
                .child(button(cx, "back", "Show", Cmd::Page("Show"))),
        );
        let back = press(cx, "Cancel", Back);
        if self.locked {
            return main.child(body.child("Output locked. LAN participation stopped."));
        }
        if let Some(h) = &p.live {
            let v = &h.moderator;
            let idx = h.game.active();
            let n = v["inputCount"].as_u64().unwrap_or(0) as usize;
            body = body.child(
                bar()
                    .child(label(string(&v["name"])))
                    .child(format!(
                        "{} participants   •   {} responses    {}",
                        v["players"],
                        v["responses"],
                        string(&v["time"])
                    ))
                    .child(press(cx, "End…", Stop)),
            );
            if h.ending {
                return main.child(
                    body.child("End the interaction and discard session answers and scores?")
                        .child(bar().child(press(cx, "End session", Finish)).child(back)),
                );
            }
            if h.consent {
                return main.child(body.child("Anyone with the invitation on this private network can join and see questions. Requests, names and responses travel without encryption. Only use a trusted LAN. Lock or Clear all stops sharing.")
                    .child(bar().child(press(cx,"Start on LAN",Start)).child(back)));
            }
            if let Some(s) = &h.server {
                body = body.child(
                    bar()
                        .child(press(cx, "Copy invitation", Invite))
                        .child(press(cx, "Stop LAN", Disconnect))
                        .child(note(s.invite.clone())),
                );
            } else {
                body = body.child(
                    bar()
                        .child(press(cx, "Invite participants…", Enable))
                        .child(note("Private rehearsal • no network listener")),
                );
            }
            let next = idx.map_or(0, |i| i + 1);
            let mut actions = bar();
            if let Some(i) = idx {
                actions = actions.child(format!("Question {} / {n}", i + 1));
                if v["revealed"] != true {
                    actions = actions.child(press(cx, "Close and review", Close));
                } else {
                    actions = actions.child(press(
                        cx,
                        if v["options"]["allAtOnce"] == true {
                            "Reopen all"
                        } else {
                            "Reopen question"
                        },
                        Open(i),
                    ));
                    if v["options"]["allAtOnce"] == true {
                        actions = actions
                            .when(i > 0, |d| {
                                d.child(press(cx, "Previous result", Focus(i - 1)))
                            })
                            .when(next < n, |d| d.child(press(cx, "Next result", Focus(next))));
                    }
                }
            }
            if next < n
                && (idx.is_none() || v["revealed"] == true && v["options"]["allAtOnce"] != true)
            {
                actions = actions.child(selected(
                    press(
                        cx,
                        if idx.is_none() {
                            "Begin"
                        } else {
                            "Next question"
                        },
                        Open(next),
                    ),
                    true,
                ));
            }
            body = body.child(actions);
            for q in array(&v["currentInputs"]) {
                body = body.child(label(string(&q["question"])));
                let mut options = bar();
                for (j, opt) in array(&q["options"]).iter().enumerate() {
                    options = options.child(note(format!(
                        "{}   {}",
                        string(&opt["value"]),
                        string(&v["percentages"][j])
                    )));
                }
                body = body.child(options);
            }
            if v["revealed"] == true {
                let status = if h.published {
                    "Results live"
                } else {
                    "Private review"
                };
                body=body.child(bar().child(label(status)).child(press(cx,if h.published{"Hide results"}else{"Publish results"},if h.published{Private}else{Share})))
                .child(note("Publishing may expose names and free text on matching slide fields. Check all responses first."))
                .child(format!("Correct answer   {}",string(&v["currentAnswer"])));
                for reply in array(&v["answers"]) {
                    let val = &reply["value"];
                    let answer = val
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| val.to_string());
                    body = body.child(note(format!("{}    {answer}", string(&reply["name"]))));
                }
                if !array(&v["leaderboard"]).is_empty() {
                    body = body.child(label("Leaderboard"));
                    for entry in array(&v["leaderboard"]) {
                        body = body.child(note(format!(
                            "{}    {}",
                            string(&entry["name"]),
                            entry["score"]
                        )));
                    }
                }
            }
            return main.child(body.child(fields(cx)));
        }
        if let Some(c) = &p.client {
            let v = &c.snapshot;
            body = body.child(
                bar()
                    .child(label(string(&v["name"])))
                    .child(note(c.peer.destination()))
                    .child(press(cx, "Leave", Leave)),
            );
            if !c.error.is_empty() {
                body = body.child(note(c.error.clone()));
            }
            if v.is_null() {
                return main.child(body.child("Joining…"));
            }
            body = body.child(format!("Score   {}     {}", v["score"], string(&v["time"])));
            if array(&v["currentInputs"]).is_empty() {
                body = body.child("Waiting for a question…");
            }
            for (i, (q, form)) in array(&v["currentInputs"]).iter().zip(&c.inputs).enumerate() {
                body = body.child(label(string(&q["question"])));
                if q["answered"] == true {
                    body = body.child(note("Response received"));
                }
                if q["canAnswer"] != true {
                    continue;
                }
                if q["type"] == "multi_choice" {
                    let mut options = bar();
                    for (j, opt) in array(&q["options"]).iter().enumerate() {
                        options = options.child(selected(
                            press(cx, string(&opt["value"]).to_owned(), Vote(i, j)),
                            form.selection.contains(&j),
                        ));
                    }
                    body = body.child(options);
                } else {
                    if q["type"] == "number" {
                        body = body.child(note(format!("Range   {} – {}", q["min"], q["max"])));
                    }
                    body = body.child(Input::new(&form.value));
                }
                body = body.child(bar().child(press(cx, "Submit", Submit(i))));
            }
            return main.child(body);
        }
        if let Some(l) = &p.login {
            if let Some((peer, name)) = &l.reviewed {
                body=body.child(format!("Join {} as {name}?",peer.destination())).child(note("Your chosen name and answers are sent unencrypted and may be displayed publicly. Use a trusted LAN. Leaving this page disconnects.")).child(bar().child(press(cx,"Connect",Connect)).child(back));
            } else {
                body = body
                    .child(label("Join on the same private network"))
                    .child(Input::new(&l.address))
                    .child(Input::new(&l.name))
                    .child(bar().child(press(cx, "Check host", Check)).child(back));
            }
            return main.child(body);
        }
        if let Some((_, doc)) = &p.delete {
            return main.child(
                body.child(format!("Remove {} from the project?", string(&doc["name"])))
                    .child(bar().child(press(cx, "Remove", Delete)).child(back)),
            );
        }
        if let Some(d) = &p.editor {
            let n = array(&d.doc["inputs"]).len();
            body = body
                .child(
                    bar()
                        .child(press(cx, "Save", Save))
                        .child(back)
                        .child(note("Changes are saved with the project.")),
                )
                .child(Input::new(&d.title))
                .child(bar().child(press(cx,if d.advanced{"Hide options"}else{"More options"},Advanced)).child(note(if d.simultaneous{"All at once • no time limit"}else{"One question at a time"})))
                .when(d.advanced,|b|b
                    .child(bar().child(note("Names")).children(["Required","Numbered","Random"].into_iter().enumerate().map(|(i,s)|selected(press(cx,s,Names(i)),i==d.names)))
                    .child(selected(press(cx,"All at once",Simultaneous),d.simultaneous)))
                    .child(bar().child(note("Points")).child(div().w(px(92.)).child(Input::new(&d.points)))
                    .child(note("Review delay")).child(div().w(px(82.)).child(Input::new(&d.reveal)))
                    .child(note("Next question")).child(div().w(px(82.)).child(Input::new(&d.next))))
                    .child(note("Delays in seconds. Leave blank for manual control. Publishing results always requires your review.")))
                .child(
                    bar()
                        .child(note("Timer in seconds • 0 for unlimited"))
                        .child(div().w(px(90.)).child(Input::new(&d.time)))
                        .children(
                            ["Fixed points", "Falloff", "Speed"]
                                .into_iter()
                                .enumerate()
                                .map(|(i, s)| selected(press(cx, s, Score(i)), i == d.score)),
                        ),
                )
                .child(
                    bar()
                        .child(label(format!("Question {} / {n}", d.index + 1)))
                        .when(d.index > 0, |b| {
                            b.child(press(cx, "Previous", Nav(d.index - 1)))
                        })
                        .when(d.index + 1 < n, |b| {
                            b.child(press(cx, "Next", Nav(d.index + 1)))
                        })
                        .child(press(cx, "Add question", Add))
                        .when(n > 1, |b| {
                            b.child(press(cx, "Remove question", DiscardQuestion))
                        }),
                )
                .child(
                    bar().children(
                        ["One choice", "Checkboxes", "Text", "Number", "Heading"]
                            .into_iter()
                            .enumerate()
                            .map(|(i, s)| selected(press(cx, s, Kind(i)), i == d.ty)),
                    ),
                )
                .child(Input::new(&d.prompt));
            if d.ty < 2 {
                body = body
                    .child(note(
                        "One choice per line. Begin correct choices with * or omit for a poll.",
                    ))
                    .child(Input::new(&d.options));
            } else if d.ty < 4 {
                body = body.child(Input::new(&d.answer));
            }
            return main.child(body);
        }
        body = body
            .child(
                bar()
                    .child(selected(press(cx, "New interaction", New), true))
                    .child(press(cx, "Join on LAN…", Join)),
            )
            .child(note(
                "Create a quiz or poll. Choose Host for a local rehearsal before inviting people.",
            ));
        if let Some(list) = edit::store(self.project()).as_object() {
            for (id, doc) in list.iter().take(128) {
                if id.len() > 256 {
                    continue;
                }
                body = body.child(
                    bar()
                        .child(
                            div()
                                .min_w(px(105.))
                                .flex_1()
                                .truncate()
                                .child(string(&doc["name"]).to_owned()),
                        )
                        .child(press(cx, "Host", Host(id.clone())))
                        .child(press(cx, "Edit", Edit(id.clone())))
                        .child(press(cx, "Remove…", Remove(id.clone()))),
                );
            }
        }
        main.child(body.child(fields(cx)))
    }
}
