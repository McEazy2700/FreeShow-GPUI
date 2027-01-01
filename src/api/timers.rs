//! Upstream timer commands. Only saved, local timer definitions can be
//! edited. Imported slide timers and transport state are separate.
use super::{
    Library, Planner, Run, Screen, Target, TimerSpec,
    model::{time, timer_color},
};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value as V, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TimerEdit {
    id: String,
    field: Field,
}
#[derive(Debug, Clone, PartialEq, Eq)]
enum Field {
    Name(String),
    Start(i64),
    End(i64),
    ShowHours(bool),
    Overflow(bool),
    Warning(bool),
    WarnOffset(i64),
    WarnFlash(bool),
    WarnColor(u32),
    OverflowColor(u32),
    Bar(bool),
    Clock(String),
    Event(String),
}

fn safe_text(s: &str) -> bool {
    !s.trim().is_empty()
        && s.len() <= 256
        && s.chars().count() <= 128
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}

fn amount(value: &V) -> Result<i64> {
    // FreeShow accepts number strings. Avoid the coercion of null, whitespace,
    // arrays and booleans to zero, or rounding a fractional duration silently.
    let n = match value {
        V::String(s) => {
            let digits = s.trim();
            ensure!(
                s.len() <= 32 && digits.bytes().all(|b| b.is_ascii_digit()),
                "Expected whole seconds"
            );
            digits.parse::<i64>().context("Invalid timer duration")?
        }
        V::Number(n) => {
            let val = n.as_f64().context("Invalid timer duration")?;
            ensure!(val.is_finite() && val.fract() == 0., "Use whole seconds");
            val as i64
        }
        _ => anyhow::bail!("Expected seconds"),
    };
    ensure!((0..=315_360_000).contains(&n), "Invalid timer duration");
    Ok(n)
}

impl TimerEdit {
    pub(crate) fn parse(data: &V) -> Result<Self> {
        let id = data["id"]
            .as_str()
            .filter(|s| safe_text(s))
            .context("Invalid timer ID")?;
        let value = &data["value"];
        let text = || {
            value
                .as_str()
                .filter(|s| safe_text(s))
                .context("Invalid timer text")
        };
        let flag = || value.as_bool().context("Expected a boolean timer setting");
        let color = || timer_color(text()?).context("Expected a #RRGGBB color");
        let field = match data["key"].as_str().context("Missing timer field")? {
            "name" => Field::Name(text()?.trim().to_owned()),
            "start" => Field::Start(amount(value)?),
            "end" => Field::End(amount(value)?),
            "showHours" => Field::ShowHours(flag()?),
            "overflow" => Field::Overflow(flag()?),
            "warn" => Field::Warning(flag()?),
            "warnOffset" => {
                let n = amount(value)?;
                ensure!(n > 0, "Use a positive warning offset");
                Field::WarnOffset(n)
            }
            "warnFlash" => Field::WarnFlash(flag()?),
            "warnColor" => Field::WarnColor(color()?),
            "overflowColor" => Field::OverflowColor(color()?),
            "viewType" => Field::Bar(match text()? {
                "line" => true,
                "time" => false,
                _ => anyhow::bail!("Use time or line"),
            }),
            "time" => {
                let s = text()?;
                let parsed = time(s)?;
                let full = parsed.to_string();
                ensure!(s == full || s == &full[..5], "Use HH:MM or HH:MM:SS");
                Field::Clock(full)
            }
            "event" => Field::Event(text()?.to_owned()),
            _ => anyhow::bail!("Unsupported timer field"),
        };
        Ok(Self {
            id: id.to_owned(),
            field,
        })
    }
    pub(super) fn propose(self, library: &Library) -> Result<(TimerSpec, TimerSpec)> {
        let before = library
            .timers
            .iter()
            .find(|t| t.id == self.id)
            .context("Choose a saved local timer")?;
        let mut t = before.clone();
        match self.field {
            Field::Name(v) => t.name = v,
            Field::Start(v) | Field::End(v) => {
                ensure!(
                    t.target == Target::Counter,
                    "Only counters have start and end values"
                );
                if matches!(self.field, Field::Start(_)) {
                    t.start = v;
                } else {
                    t.end = v;
                }
                ensure!(t.start != t.end, "Use different start and end times");
            }
            Field::ShowHours(v) => t.hours = v,
            Field::Overflow(v) => t.overflow = v,
            Field::Warning(v) => {
                if t.warn.is_some() != v {
                    t.set_warning(v)
                }
            }
            Field::WarnOffset(v) => {
                if t.warn.is_some() {
                    t.warn = Some(v);
                } else {
                    t.inactive_warn = Some(v);
                }
            }
            Field::WarnFlash(v) => t.flash = v,
            Field::WarnColor(v) => t.warn_color = Some(v),
            Field::OverflowColor(v) => t.overflow_color = Some(v),
            Field::Bar(v) => t.bar = v,
            Field::Clock(v) => {
                ensure!(matches!(t.target, Target::Clock(_)), "Choose a clock timer");
                t.target = Target::Clock(v);
            }
            Field::Event(v) => {
                ensure!(
                    matches!(t.target, Target::Event(_))
                        && library.events.iter().any(|e| e.id == v),
                    "Choose an existing event for an event timer"
                );
                t.target = Target::Event(v);
            }
        }
        Ok((before.clone(), t))
    }
}

fn elapsed(spec: &TimerSpec, value: i64) -> Result<std::time::Duration> {
    ensure!(
        spec.target == Target::Counter,
        "Only counters can be positioned"
    );
    let n = if spec.start < spec.end {
        value.checked_sub(spec.start)
    } else {
        spec.start.checked_sub(value)
    }
    .context("Invalid timer position")?;
    ensure!(
        n >= 0 && (spec.overflow || n <= spec.total()),
        "Time outside timer range"
    );
    Ok(std::time::Duration::from_secs(n as u64))
}
impl Planner {
    pub(crate) fn api_timers(&self) -> V {
        let tick = self.tick();
        let rows = self
            .timers()
            .take(128)
            .enumerate()
            .map(|(i, t)| {
                let local = i < self.library.timers.len();
                let active = self.running.get(&t.id);
                let run = active.copied().unwrap_or_default();
                let current = t.value(&run, tick, &self.library.events).map(|(s, _)| s);
                let label = t.display(&run, tick, &self.library.events).label;
                let (kind, clock, event) = match &t.target {
                    Target::Clock(v) => ("clock", time(v).ok().map(|v| v.to_string()), None),
                    Target::Event(v) => {
                        ("event", None, (local && safe_text(v)).then_some(v.as_str()))
                    }
                    Target::Counter => ("counter", None, None),
                };
                json!({
                    "id": t.id.chars().take(128).collect::<String>(),
                    "name": t.name.chars().take(128).collect::<String>(),
                    "type": kind,
                    "start": t.start,
                    "end": t.end,
                    "time": clock.as_deref().unwrap_or(&label),
                    "label": label,
                    "event": event,
                    "showHours": t.hours,
                    "overflow": t.overflow,
                    "warn": t.warn.is_some(),
                    "warnOffset": t.warning_offset(),
                    "warnFlash": t.flash,
                    "warnColor": format!("#{:06X}",t.warn_color.unwrap_or(0xffce56)),
                    "overflowColor": format!("#{:06X}",t.overflow_color.unwrap_or(0xff526f)),
                    "viewType": if t.bar { "line" } else { "time" },
                    "canEdit": local && safe_text(&t.id) && self.load_error.is_none(),
                    "isActive": active.is_some(),
                    "currentTime": active.and(current),
                    "paused": active.map(|r|!r.running() || t.finished(r,tick)),
                })
            })
            .collect();
        V::Array(rows)
    }
    pub(crate) fn api_seek_timer(
        &mut self,
        screen: &mut Screen,
        id: Option<&str>,
        seconds: i64,
        relative: bool,
    ) -> Result<()> {
        let tick = self.tick();
        let spec = match id {
            Some(id) => self.spec(id),
            None => self.timers().find(|t| self.running.contains_key(&t.id)),
        }
        .context("No matching active timer")?;
        let mut run = self
            .running
            .get(&spec.id)
            .copied()
            .unwrap_or_else(Run::default);
        let value = if relative && self.running.contains_key(&spec.id) {
            spec.value(&run, tick, &self.library.events)
                .context("Timer unavailable")?
                .0
                .checked_add(seconds)
                .context("Invalid time")?
        } else {
            seconds
        };
        run.seek_elapsed(elapsed(spec, value)?, tick.elapsed);
        let key = spec.id.clone();
        self.running.insert(key, run);
        self.refresh(screen, tick);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Run, TimerSpec, elapsed};
    use std::time::Duration as D;
    #[test]
    fn seeking_respects_count_direction_bounds_and_pause_state() {
        let mut spec = TimerSpec::default();
        assert_eq!(elapsed(&spec, 240).unwrap(), D::from_secs(60));
        assert!(elapsed(&spec, 301).is_err());
        assert!(elapsed(&spec, -1).is_err());
        spec.overflow = true;
        assert_eq!(elapsed(&spec, -5).unwrap(), D::from_secs(305));
        spec.start = 0;
        spec.end = 300;
        assert_eq!(elapsed(&spec, 120).unwrap(), D::from_secs(120));
        let mut run = Run::default();
        run.seek_elapsed(D::from_secs(10), D::from_secs(5));
        assert!(!run.running());
        run.play(D::from_secs(6));
        run.seek_elapsed(D::from_secs(8), D::from_secs(10));
        assert_eq!(run.elapsed_at(D::from_secs(13)), D::from_secs(11));
    }
}
