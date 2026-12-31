use super::{Face, Frame, V, string};
use chrono::{NaiveTime, TimeZone, Timelike};

pub(crate) struct Reading {
    pub shown: i64,
    pub left: i64,
    pub start: i64,
    pub end: i64,
    pub warn: Option<i64>,
    pub flash: bool,
    pub overflow: bool,
    pub running: bool,
    pub counter: bool,
}

fn field(v: &V, name: &str, expand: &mut impl FnMut(&str) -> String) -> i64 {
    let dynamic = string(&v[format!("{name}Dynamic")]);
    if !dynamic.is_empty() && dynamic.len() <= 256 {
        let result = expand(dynamic);
        if let Ok(n) = result.trim().parse::<i64>() {
            return n;
        }
    }
    v[name]
        .as_i64()
        .or_else(|| string(&v[name]).parse().ok())
        .unwrap_or(0)
}

fn fallback(v: &V, f: &Frame<'_>, mut expand: impl FnMut(&str) -> String) -> Option<Reading> {
    let start = field(v, "start", &mut expand);
    let end = field(v, "end", &mut expand);
    let counter = matches!(string(&v["type"]), "" | "counter");
    let overflow = v["overflow"] == true;
    let (shown, left) = if counter {
        let shown = v["value"].as_i64().unwrap_or(start);
        (
            shown,
            if start < end {
                end.saturating_sub(shown)
            } else {
                shown.saturating_sub(end)
            },
        )
    } else {
        let seconds = match string(&v["type"]) {
            "clock" => {
                let s = string(&v["time"]);
                let time = NaiveTime::parse_from_str(s, "%H:%M:%S")
                    .or_else(|_| NaiveTime::parse_from_str(s, "%H:%M"))
                    .ok()?;
                let local = f.now.date_naive().and_time(time);
                (chrono::Local.from_local_datetime(&local).earliest()? - f.now).num_seconds()
            }
            "event" => f
                .desk?
                .planner
                .indicator_event_seconds(string(&v["event"]), f.now.naive_local())?,
            _ => v["value"].as_i64()?,
        };
        (if overflow { seconds } else { seconds.max(0) }, seconds)
    };
    Some(Reading {
        shown,
        left,
        start,
        end,
        counter,
        overflow,
        warn: (v["warn"] == true).then_some(v["warnOffset"].as_i64().unwrap_or(30)),
        flash: v["warnFlash"] == true,
        running: true,
    })
}

pub(super) fn label(seconds: i64, hours: bool, pad: bool) -> String {
    let n = seconds.unsigned_abs();
    let day = n / 86400;
    let hh = n / 3600 % 24;
    let mm = n / 60 % 60 + if hours { 0 } else { hh * 60 };
    let mut out = if seconds < 0 {
        "-".to_owned()
    } else {
        String::new()
    };
    if day > 0 {
        out.push_str(&format!("{day}, "));
    }
    let width = if pad { 2 } else { 1 };
    if hours && hh > 0 {
        out.push_str(&format!("{hh:0width$}:{mm:02}"));
    } else {
        out.push_str(&format!("{mm:0width$}"));
    }
    out.push_str(&format!(":{:02}", n % 60));
    out
}
pub(super) fn resolve(v: &V, f: &Frame<'_>, expand: impl FnMut(&str) -> String) -> (Face, String) {
    let key;
    let raw_id = string(&v["id"]);
    let id = if raw_id.is_empty()
        && (v["type"].is_string() || v["start"].is_number() || v["end"].is_number())
    {
        key = format!("{}-{}-{}", f.show.key, f.show.cues[f.index].id, f.item);
        key.as_str()
    } else {
        raw_id
    };
    let saved = &f.manifest["timers"][id];
    let config = if saved.is_object() { saved } else { v };
    let live = f
        .desk
        .and_then(|d| d.planner.indicator_timer(id, config["value"].is_number()));
    let r = live
        .or_else(|| fallback(config, f, expand))
        .unwrap_or(Reading {
            shown: 0,
            left: 0,
            start: 0,
            end: 0,
            warn: None,
            flash: false,
            overflow: false,
            running: false,
            counter: false,
        });
    let text = label(r.shown, v["showHours"] != false, v["padding"] != false);
    let min = r.start.min(r.end);
    let range = r.start.abs_diff(r.end);
    let amount = if range == 0 {
        0.
    } else {
        (r.shown.saturating_sub(min) as f32 / range as f32).clamp(0., 1.)
    };
    let face = match string(&v["viewType"]) {
        "line" => Face::Bar(amount, None),
        "circle" => Face::Circle(amount, v["circleMask"] == true),
        _ => {
            let overflow = r.overflow && (r.shown < 0 || r.left < 0 || !r.counter && r.left == 0);
            let warn = r.warn.is_some_and(|n| r.left <= n);
            let color = if overflow {
                Some(crate::show::color(
                    string(&config["overflowColor"]),
                    0xff4136,
                ))
            } else if warn && (!r.running || !r.flash || f.now.second().is_multiple_of(2)) {
                Some(crate::show::color(string(&config["warnColor"]), 0xff8000))
            } else {
                None
            };
            Face::Text(color)
        }
    };
    (face, text)
}
