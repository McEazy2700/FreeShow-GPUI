//! A draw commits exactly once. Hold a short-lived display value in the
//! operator process so no intermediate frame reaches storage or undo.
use super::*;
use std::time::{Duration, Instant};

pub(super) fn seconds(v: &V) -> f64 {
    let duration = model::number(&v["animationDuration"], 3.).unwrap_or(3.);
    // Older files sometimes store milliseconds.
    let s = if duration > 100. {
        duration / 1000.
    } else {
        duration
    };
    s.clamp(0.1, 10.)
}

pub(super) struct Reveal {
    pub key: String,
    name: String,
    from: i64,
    target: i64,
    set: String,
    count: usize,
    width: usize,
    linear: bool,
    start: Instant,
    duration: Duration,
    frame: u64,
    value: String,
}

impl Reveal {
    pub fn new(key: &str, before: &V, after: &V, start: Instant) -> Self {
        let width = string(&after["setLog"][0]["number"]).len().clamp(1, 11);
        let mut reveal = Self {
            key: key.into(),
            name: string(&after["name"]).into(),
            from: model::integer(&before["number"], 0).unwrap_or(0),
            target: after["number"].as_i64().unwrap_or_default(),
            set: string(&after["setName"]).into(),
            count: model::array(&after["setLog"]).len(),
            width,
            linear: after["animateTowardsResult"] == true,
            start,
            duration: Duration::from_secs_f64(seconds(after)),
            frame: 0,
            value: String::new(),
        };
        reveal.value = reveal.display(0.);
        reveal
    }
    fn matches(&self, v: &V) -> bool {
        string(&v["name"]) == self.name
            && v["number"].as_i64() == Some(self.target)
            && string(&v["setName"]) == self.set
            && model::array(&v["setLog"]).len() == self.count
    }
    fn display(&self, progress: f64) -> String {
        let width = self.width;
        if self.linear {
            let n = (self.from as f64 + (self.target - self.from) as f64 * progress).round() as i64;
            return format!("{n:0width$}");
        }
        // Lock digits left to right. An independent spinning digit is
        // cosmetic only and never used to choose the underlying draw.
        let text = format!("{:0width$}", self.target);
        let n = text.len() - usize::from(self.target < 0);
        let hidden = n - (n as f64 * progress) as usize;
        let split = text.len() - hidden;
        let mut s = text[..split].to_owned();
        for digit in split..text.len() {
            let speed = [1, 7, 3, 9][digit % 4];
            let number = (self.frame * speed + digit as u64 * 3 + 4) % 10;
            s.push((b'0' + number as u8) as char);
        }
        s
    }
    fn step(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.duration {
            return false;
        }
        let frame = elapsed.as_millis() as u64 / if self.linear { 20 } else { 60 };
        if self.frame != frame {
            self.frame = frame;
            self.value = self.display(elapsed.as_secs_f64() / self.duration.as_secs_f64());
        }
        true
    }
}
impl Panel {
    pub(crate) fn drawing(&self) -> bool {
        !self.draws.is_empty()
    }
    pub(crate) fn reveal(&self, v: &V) -> Option<&str> {
        self.draws
            .iter()
            .find(|d| d.matches(v))
            .map(|d| d.value.as_str())
    }
    pub(super) fn tick_at(&mut self, p: &Project, now: Instant) -> bool {
        let mut dirty = false;
        self.draws.retain_mut(|d| {
            let prev = d.frame;
            let keep = d.matches(&store(p)[&d.key]) && d.step(now);
            dirty |= !keep || d.frame != prev;
            keep
        });
        dirty
    }
}
impl Desk {
    pub(crate) fn tick_draws(&mut self) -> bool {
        if self.variables.drawing()
            && self
                .variables
                .tick_at(&self.selection.project, Instant::now())
        {
            self.refresh_values(false);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reveal_preserves_saved_result_and_supports_linear_and_rolling_modes() {
        let before = json!({"number":20});
        let mut v = json!({"name":"Prize","number":86,"setName":"Draw","setLog":[{"number":"0086"}],"animationDuration":2000});
        let start = Instant::now();
        let mut reveal = Reveal::new("p", &before, &v, start);
        assert!(reveal.matches(&v));
        assert_eq!(reveal.value.len(), 4);
        assert!(reveal.step(start + Duration::from_millis(1500)));
        assert!(reveal.value.starts_with("008"));
        assert!(!reveal.step(start + Duration::from_secs(2)));
        assert_eq!(v["number"], 86);
        v["animateTowardsResult"] = json!(true);
        v["animationDuration"] = json!(1.5);
        let mut reveal = Reveal::new("p", &before, &v, start);
        assert_eq!(reveal.value, "0020");
        assert!(reveal.step(start + Duration::from_millis(750)));
        assert_eq!(reveal.value, "0053");
        assert!(!reveal.step(start + Duration::from_millis(1500)));
        v["setLog"] = json!([]);
        assert!(!reveal.matches(&v));
    }
}
