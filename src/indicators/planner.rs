//! Included inside planning. These accessors are read-only and never
//! activate a timer, execute a calendar trigger or mark an event as seen.
use super::{
    Planner,
    model::{Target, Wall},
};
use crate::indicators::{EventRow, Reading, Window};
use std::{cmp::Reverse, collections::BinaryHeap};

impl Planner {
    pub(crate) fn indicator_timer(&self, id: &str, saved_value: bool) -> Option<Reading> {
        let fallback;
        let id = if id.is_empty() {
            fallback = self.stage_clock(None)?;
            &fallback.id
        } else {
            id
        };
        if saved_value && !self.running.contains_key(id) && self.imported.iter().any(|v| v.id == id)
        {
            return None;
        }
        let spec = self.spec(id)?;
        let run = self.running.get(id).copied().unwrap_or_default();
        let (shown, left) = spec.value(&run, self.tick(), &self.library.events)?;
        Some(Reading {
            shown,
            left,
            start: spec.start,
            end: spec.end,
            warn: spec.warn,
            flash: spec.flash,
            overflow: spec.overflow,
            running: run.running() || spec.target != Target::Counter,
            counter: spec.target == Target::Counter,
        })
    }
    pub(crate) fn indicator_event_seconds(&self, id: &str, now: Wall) -> Option<i64> {
        let event = self.library.events.iter().find(|e| e.id == id)?;
        let cutoff = now.checked_sub_signed(chrono::Duration::hours(1))?;
        let start = event.next(cutoff).or_else(|| event.last_before(now))?;
        Some((start - now).num_seconds())
    }
    pub(crate) fn indicator_events(&self, window: Window) -> Vec<EventRow> {
        collect(&self.library.events, window)
    }
}
fn collect(events: &[super::model::Event], window: Window) -> Vec<EventRow> {
    // Merge sorted series by their next occurrence. Do not enumerate an
    // unbounded recurrence or the years before the requested date.
    let mut queue = BinaryHeap::new();
    for (index, event) in events.iter().enumerate() {
        let duration = event.to - event.from;
        let earliest = window
            .from
            .checked_sub_signed(duration)
            .unwrap_or(Wall::MIN);
        if let Some(start) = event.next(earliest)
            && let Some(end) = start.checked_add_signed(duration)
            && window.accepts(start, end)
        {
            queue.push(Reverse((start, index)));
        }
    }
    let mut rows = Vec::new();
    while rows.len() < window.limit {
        let Some(Reverse((start, index))) = queue.pop() else {
            break;
        };
        let event = &events[index];
        rows.push(EventRow::new(
            start,
            !event.all_day,
            &event.name,
            &event.location,
            &event.notes,
        ));
        if let Some(from) = start.checked_add_signed(chrono::Duration::seconds(1))
            && let Some(next) = event.next(from)
            && next > start
            && window.until.is_none_or(|end| next <= end)
        {
            queue.push(Reverse((next, index)));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planning::model::{Event, Frequency, Trigger};
    #[test]
    fn recurring_events_merge_in_time_order_without_executing_actions() {
        let at = |s: &str| s.parse::<Wall>().unwrap();
        let event = |name: &str, start: Wall| Event {
            id: name.into(),
            name: name.into(),
            from: start,
            to: start + chrono::Duration::hours(1),
            all_day: false,
            location: "Room".into(),
            notes: String::new(),
            color: 0,
            frequency: Frequency::Daily,
            interval: 1,
            count: None,
            until: None,
            action: Trigger::Notice,
            source: None,
        };
        let events = [
            event("Evening", at("2010-01-01T20:00:00")),
            event("Morning", at("2010-01-01T09:00:00")),
        ];
        let mut window = Window {
            from: at("2030-01-01T09:30:00"),
            until: None,
            limit: 3,
        };
        let rows = collect(&events, window);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].name, "Morning");
        assert_eq!(rows[1].name, "Evening");
        assert_eq!(rows[2].at, at("2030-01-02T09:00:00"));
        window.until = Some(at("2030-01-01T17:00:00"));
        assert_eq!(collect(&events, window).len(), 1);
    }
}
