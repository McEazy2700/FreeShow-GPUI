use super::{Indicator, V, agenda, from_layer};
use crate::{Cmd, Desk, Field, col, field, json, row, string, ui::button, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{App, Context, Div, Window, div, prelude::*, px};
use gpui_component::input::Input;

#[derive(Debug, Clone)]
pub(crate) enum Change {
    New(&'static str),
    Timer(String),
    Mode(&'static str),
    Toggle(&'static str),
    Count(i64),
    Days(i64),
    Schedule,
    Meta,
    Frame(&'static str),
    Color(u32),
}
pub(crate) struct Inputs {
    date: Field,
    window: Field,
}
impl Inputs {
    pub(crate) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            date: field("", "YYYY-MM-DD HH:MM", 1, w, cx),
            window: field("", "HH:MM-HH:MM", 1, w, cx),
        }
    }
    pub(crate) fn values(&self, cx: &App) -> [String; 2] {
        [value(&self.date, cx), value(&self.window, cx)]
    }
    pub(crate) fn load(&self, data: &V, w: &mut Window, cx: &mut Context<Desk>) {
        let time = |key: &str| data[key].as_str().unwrap_or("00:00");
        let date = if data["enableStartDate"] == true {
            format!("{} {}", string(&data["startDate"]), time("startTime"))
        } else {
            String::new()
        };
        let window = if data["justOneDay"] == true {
            format!("{}-{}", time("fromTime"), time("toTime"))
        } else {
            String::new()
        };
        self.date.update(cx, |f, cx| f.set_value(date, w, cx));
        self.window.update(cx, |f, cx| f.set_value(window, w, cx));
    }
}
fn style(raw: &str, key: &str, replacement: &str) -> String {
    let mut out = raw
        .split(';')
        .filter(|s| {
            !s.trim().is_empty() && !s.split_once(':').is_some_and(|(k, _)| k.trim() == key)
        })
        .collect::<Vec<_>>()
        .join(";");
    if !out.is_empty() {
        out.push(';');
    }
    out.push_str(&format!("{key}:{replacement};"));
    out
}
fn geometry(raw: &str, preset: &str) -> Result<String> {
    let rect = match preset {
        "Top" => [110, 42, 1700, 130],
        "Bottom" => [110, 908, 1700, 130],
        "Round" => [735, 315, 450, 450],
        "Middle" => [130, 210, 1660, 660],
        "Corner" => [1380, 42, 470, 140],
        _ => anyhow::bail!("Invalid position"),
    };
    let mut out = raw.to_owned();
    for (key, n) in ["left", "top", "width", "height"].iter().zip(rect) {
        out = style(&out, key, &format!("{n}px"));
    }
    Ok(out)
}
fn schedule(v: &mut V, [date, window]: [String; 2]) -> Result<()> {
    v["enableStartDate"] = json!(!date.trim().is_empty());
    if v["enableStartDate"] == true {
        let (date, time) = date
            .trim()
            .split_once(' ')
            .unwrap_or((date.trim(), "00:00"));
        v["startDate"] = json!(date);
        v["startTime"] = json!(time.trim());
    }
    v["justOneDay"] = json!(!window.trim().is_empty());
    if v["justOneDay"] == true {
        let (start, end) = window
            .split_once(['-', '–'])
            .context("Use a range such as 09:00-12:00")?;
        ensure!(
            !start.trim().is_empty() && !end.trim().is_empty(),
            "Enter both times"
        );
        v["fromTime"] = json!(start.trim());
        v["toTime"] = json!(end.trim());
    }
    agenda::Window::read(v, chrono::Local::now().naive_local())?;
    Ok(())
}
pub(crate) fn write(
    items: &mut Vec<V>,
    index: Option<usize>,
    op: Change,
    inputs: [String; 2],
) -> Result<()> {
    use Change::*;
    let Some(i) = index else {
        let New(kind) = op else {
            anyhow::bail!("Choose an existing live item")
        };
        let (preset, size, key, data) = match kind {
            "timer" => (
                "Corner",
                94,
                "timer",
                json!({"id":"","viewType":"time","padding":true,"showHours":true}),
            ),
            "events" => (
                "Middle",
                70,
                "events",
                json!({"maxEvents":5,"startDaysFromToday":0}),
            ),
            "slide_tracker" => (
                "Bottom",
                74,
                "tracker",
                json!({"type":"number","accent":"#ff268f"}),
            ),
            _ => anyhow::bail!("Unknown live item"),
        };
        let style = geometry(&format!("font-size:{size}px;color:#ffffff;"), preset)?;
        items.push(json!({"id":crate::show::id(),"type":kind,"style":style,(key):data}));
        return Ok(());
    };
    let old = items.get(i).context("Item no longer exists")?;
    ensure!(
        old["locked"] != true && old["readOnly"] != true,
        "This item is locked"
    );
    let parsed = Indicator::read(old).context("Select a timer, event list or progress tracker")?;
    let key = if parsed.kind == "slide_tracker" {
        "tracker"
    } else {
        parsed.kind
    };
    let mut next = old.clone();
    let v = &mut next[key];
    match op {
        Timer(id) if key == "timer" => {
            v["id"] = json!(id);
            next.as_object_mut().unwrap().remove("timerId");
        }
        Mode(mode) if key == "timer" && matches!(mode, "time" | "line" | "circle") => {
            v["viewType"] = json!(mode)
        }
        Mode(mode)
            if key == "tracker" && matches!(mode, "number" | "bar" | "group" | "project") =>
        {
            v["type"] = json!(mode)
        }
        Meta if key == "tracker" => {
            v["projectMetadata"] = json!(match string(&v["projectMetadata"]) {
                "author" => "artist",
                "artist" => "key",
                "key" => "bpm",
                "bpm" => "name",
                _ => "author",
            })
        }
        Toggle(flag) => {
            let default = match (key, flag) {
                ("timer", "showHours" | "padding") => true,
                ("timer", "circleMask") | ("tracker", "oneLetter" | "childProgress") => false,
                _ => anyhow::bail!("Invalid item option"),
            };
            v[flag] = json!(!v[flag].as_bool().unwrap_or(default));
        }
        Count(delta) if key == "events" => {
            v["maxEvents"] = json!(
                agenda::number(&v["maxEvents"], 5)
                    .saturating_add(delta)
                    .clamp(0, 128)
            )
        }
        Days(delta) if key == "events" => {
            v["enableStartDate"] = json!(false);
            v["startDaysFromToday"] = json!(
                agenda::number(&v["startDaysFromToday"], 0)
                    .saturating_add(delta)
                    .clamp(-36500, 36500)
            );
        }
        Schedule if key == "events" => schedule(v, inputs)?,
        Frame(preset) => next["style"] = json!(geometry(string(&next["style"]), preset)?),
        Color(c) => {
            let color = format!("#{:06x}", c & 0xffffff);
            if key == "tracker" {
                v["accent"] = json!(color);
            } else {
                next["style"] = json!(style(string(&next["style"]), "color", &color));
            }
        }
        _ => anyhow::bail!("Choose a matching item"),
    }
    ensure!(
        Indicator::read(&next).is_some(),
        "Invalid live item settings"
    );
    items[i] = next;
    Ok(())
}

fn line() -> Div {
    row().flex_wrap().gap_1().flex_none()
}
impl Desk {
    pub(crate) fn indicator_controls(&self, cx: &Context<Self>) -> Div {
        use Change::*;
        let mut body = col()
            .gap_1()
            .flex_none()
            .child(div().text_sm().child("Live items"))
            .child(
                line().children(
                    [
                        ("Timer", "timer"),
                        ("Events", "events"),
                        ("Progress", "slide_tracker"),
                    ]
                    .map(|(title, key)| {
                        button(cx, "", title, Cmd::Indicator(None, New(key))).px_1()
                    }),
                ),
            );
        let mut schedule_visible = false;
        for layer in self.cue().layers.iter().filter(|l| from_layer(l).is_some()) {
            let i = layer.item;
            let widget = from_layer(layer).unwrap();
            let data = &widget.options;
            let item = |caption: &str, op: Change, on: bool| {
                button(cx, "", caption.to_owned(), Cmd::Indicator(Some(i), op))
                    .px_1()
                    .when(on, |v| {
                        v.bg(crate::theme::chrome(0xb51c69))
                            .text_color(crate::theme::accent_text())
                    })
            };
            let title = match widget.kind {
                "events" => "Events",
                "timer" => "Timer",
                _ => "Progress",
            };
            body = body.child(line().child(format!("{title}  #{}", i + 1)).child(button(
                cx,
                "delete",
                "",
                Cmd::RemoveWidget(i),
            )));
            match widget.kind {
                "timer" => {
                    let selected = string(&data["id"]);
                    let options = self.planner.timer_choices().collect::<Vec<_>>();
                    let current = options.iter().position(|(key, _)| *key == selected);
                    let name = current
                        .map(|n| options[n].1)
                        .unwrap_or(if selected.is_empty() {
                            "Auto"
                        } else {
                            "Saved timer"
                        });
                    let after = current.map_or(0, |n| n + 1);
                    let next = options.get(after).map_or("", |t| t.0);
                    body = body
                        .child(
                            line()
                                .child(item("Auto", Timer(String::new()), selected.is_empty()))
                                .child(item(&format!("{name} ›"), Timer(next.to_owned()), false)),
                        )
                        .child(
                            line().children(
                                [("Time", "time"), ("Bar", "line"), ("Circle", "circle")]
                                    .map(|(name, k)| item(name, Mode(k), data["viewType"] == k)),
                            ),
                        )
                        .child(
                            line()
                                .child(item(
                                    "Hours",
                                    Toggle("showHours"),
                                    data["showHours"] != false,
                                ))
                                .child(item("Pad", Toggle("padding"), data["padding"] != false))
                                .child(item(
                                    "Ring",
                                    Toggle("circleMask"),
                                    data["circleMask"] == true,
                                )),
                        );
                }
                "events" => {
                    schedule_visible = true;
                    let count = agenda::number(&data["maxEvents"], 5);
                    let days = agenda::number(&data["startDaysFromToday"], 0);
                    let count = if count == 0 {
                        "All".into()
                    } else {
                        count.to_string()
                    };
                    body = body
                        .child(
                            line()
                                .child(item("−", Count(-1), false))
                                .child(format!("Events {count}"))
                                .child(item("+", Count(1), false)),
                        )
                        .child(
                            line()
                                .child(item("−", Days(-1), false))
                                .child(format!("Days {days:+}"))
                                .child(item("+", Days(1), false)),
                        )
                        .child(
                            line()
                                .child(button(cx, "", "Load", Cmd::LoadIndicator(i)))
                                .child(item("Apply dates", Schedule, false)),
                        );
                }
                _ => {
                    body = body.child(
                        line().children(
                            [
                                ("Number", "number"),
                                ("Bar", "bar"),
                                ("Groups", "group"),
                                ("Project", "project"),
                            ]
                            .map(|(name, k)| item(name, Mode(k), data["type"] == k)),
                        ),
                    );
                    if data["type"] == "group" {
                        body = body.child(
                            line()
                                .child(item(
                                    "Initials",
                                    Toggle("oneLetter"),
                                    data["oneLetter"] == true,
                                ))
                                .child(item(
                                    "Children",
                                    Toggle("childProgress"),
                                    data["childProgress"] == true,
                                )),
                        );
                    } else if data["type"] == "project" {
                        body = body.child(item(
                            data["projectMetadata"].as_str().unwrap_or("name"),
                            Meta,
                            false,
                        ));
                    }
                }
            }
            body = body
                .child(
                    line().children(
                        ["Top", "Middle", "Bottom", "Corner", "Round"]
                            .map(|k| item(k, Frame(k), false)),
                    ),
                )
                .child(
                    line().children(
                        [0xffffff, 0xffcd62, 0x70e6a0, 0x6abfff, 0xf35cad, 0x191923]
                            .map(|c| item("", Color(c), false).bg(gpui::rgb(c)).size(px(18.))),
                    ),
                );
        }
        if schedule_visible {
            body = body
                .child(
                    div()
                        .text_size(px(12.))
                        .child("Start date and time, or blank for a relative day"),
                )
                .child(Input::new(&self.indicator_inputs.date))
                .child(
                    div()
                        .text_size(px(12.))
                        .child("One-day time range, or blank for all upcoming events"),
                )
                .child(Input::new(&self.indicator_inputs.window));
        }
        body
    }
}
