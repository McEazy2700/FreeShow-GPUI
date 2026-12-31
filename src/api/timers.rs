//! Private planning adapter. Only the live counter is adjusted, never the
//! saved definition, event time or system clock.
use super::{Planner, Run, Screen, Target, TimerSpec};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value as V, json};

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
        let rows=self.timers().take(128).map(|t|{
            let active=self.running.get(&t.id);
            let run=active.copied().unwrap_or_default();
            let current=t.value(&run,tick,&self.library.events).map(|(s,_)|s);
            let label=t.display(&run,tick,&self.library.events).label;
            json!({"id":t.id.chars().take(128).collect::<String>(),"name":t.name.chars().take(128).collect::<String>(),
                "start":t.start,"end":t.end,"time":label,"isActive":active.is_some(),
                "currentTime":active.and(current),"paused":active.map(|r|!r.running()||t.finished(r,tick)),
                "type":match t.target{Target::Counter=>"counter",Target::Clock(_)=>"clock",Target::Event(_)=>"event"}})
        }).collect();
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
