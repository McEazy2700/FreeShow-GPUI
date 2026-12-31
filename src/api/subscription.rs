//! Bounded, connection-local feedback. Only a fixed set of read-only
//! projections can be polled. No client-supplied command or callback is
//! retained. Slow sockets get backpressure instead of a backlog.
use super::{Duration, Instant, Result, V, ensure, json};

const MAX_TOPICS: usize = 6;
const MAX_EVENT: usize = 64 * 1024;

struct Topic {
    name: &'static str,
    query: &'static str,
    due: Instant,
    previous: Option<V>,
}
fn topic(name: &str) -> Result<(&'static str, &'static str)> {
    Ok(match name {
        "state" => ("state", "get_state"),
        "output" => ("output", "get_output"),
        "slide" => ("slide", "get_live_cue"),
        "next" => ("next", "get_next_cue"),
        "selected" => ("selected", "get_selected_cue"),
        "cleared" => ("cleared", "get_cleared"),
        "overlays" => ("overlays", "get_overlays"),
        "timers" => ("timers", "get_timers"),
        "video" => ("video", "get_playing_video_state"),
        "audio" => ("audio", "get_playing_audio_state"),
        "playlist" => ("playlist", "get_playlist"),
        _ => anyhow::bail!("Unsupported event"),
    })
}
#[derive(Default)]
pub(super) struct Watch {
    topics: Vec<Topic>,
    interval: Duration,
}
impl Watch {
    pub fn configure(&mut self, data: &V, now: Instant) -> Result<V> {
        ensure!(
            data.get("url").is_none()
                && data.get("callbackUrl").is_none()
                && data.get("path").is_none(),
            "Invalid subscription"
        );
        if data["action"] == "unsubscribe" {
            self.topics.clear();
            return Ok(json!({"action":"unsubscribe","data":{"events":[]}}));
        }
        ensure!(data["action"] == "subscribe", "Unsupported action");
        let events = data["events"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("Expected event list"))?;
        ensure!(
            (1..=MAX_TOPICS).contains(&events.len()),
            "Choose one to six events"
        );
        let ms = match data.get("intervalMs") {
            None => 500,
            Some(n) => n
                .as_u64()
                .filter(|n| (500..=10_000).contains(n))
                .ok_or_else(|| anyhow::anyhow!("Illegal interval"))?,
        };
        let mut topics: Vec<Topic> = Vec::with_capacity(events.len());
        for event in events {
            let (name, query) = topic(event.as_str().unwrap_or_default())?;
            ensure!(!topics.iter().any(|s| s.name == name), "Duplicate event");
            topics.push(Topic {
                name,
                query,
                due: now,
                previous: None,
            });
        }
        self.interval = Duration::from_millis(ms);
        self.topics = topics;
        Ok(json!({"action":"subscribe","data":{"events":events,"intervalMs":ms}}))
    }
    pub fn poll(
        &mut self,
        now: Instant,
        read: impl FnOnce(&str) -> Result<Option<V>>,
    ) -> Result<Option<V>> {
        // At most one outstanding query per authenticated connection. Advance
        // a topic's clock before making the request so missed intervals coalesce.
        let Some(i) = self
            .topics
            .iter()
            .enumerate()
            .filter(|(_, e)| e.due <= now)
            .min_by_key(|(_, e)| e.due)
            .map(|(i, _)| i)
        else {
            return Ok(None);
        };
        let topic = &mut self.topics[i];
        topic.due = now + self.interval;
        let Some(mut reply) = read(topic.query)? else {
            return Ok(None);
        };
        ensure!(reply.is_object(), "Bad event payload");
        if topic.previous.as_ref() == Some(&reply) {
            return Ok(None);
        }
        if reply.to_string().len() > MAX_EVENT || reply["action"] != topic.query {
            let name = topic.name;
            self.topics.remove(i);
            return Ok(Some(
                json!({"event":name,"status":413,"error":"Feedback unavailable or too large"}),
            ));
        }
        topic.previous = Some(reply.clone());
        reply["event"] = json!(topic.name);
        Ok(Some(reply))
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, Watch, json};
    #[test]
    fn hostile_input_never_becomes_a_query() {
        let mut watch = Watch::default();
        let now = Instant::now();
        for input in [
            json!({"action":"subscribe","events":["clear_all"]}),
            json!({"action":"subscribe","events":["timers","timers"]}),
            json!({"action":"subscribe","events":["video"],"intervalMs":1}),
            json!({"action":"subscribe","events":["audio"],"callbackUrl":"blocked"}),
            json!({"action":"subscribe","events":["video","slide","next","state","audio","timers","overlays"]}),
            json!({"action":"subscribe","events":[{"action":"play_audio"}]}),
        ] {
            assert!(watch.configure(&input, now).is_err());
        }
        assert!(watch.poll(now, |_| panic!()).unwrap().is_none());
    }
    #[test]
    fn events_are_change_only_bounded_and_session_local() {
        let now = Instant::now();
        let mut a = Watch::default();
        let mut b = Watch::default();
        let data = json!({"action":"subscribe","events":["output"]});
        a.configure(&data, now).unwrap();
        assert!(b.poll(now, |_| panic!()).unwrap().is_none());
        let value = |n| json!({"action":"get_output","data":{"index":n}});
        assert_eq!(
            a.poll(now, |query| {
                assert_eq!(query, "get_output");
                Ok(Some(value(1)))
            })
            .unwrap()
            .unwrap()["event"],
            "output"
        );
        assert!(
            a.poll(now + Duration::from_millis(499), |_| panic!())
                .unwrap()
                .is_none()
        );
        assert!(
            a.poll(now + Duration::from_millis(500), |_| Ok(Some(value(1))))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            a.poll(now + Duration::from_secs(99), |_| Ok(Some(value(2))))
                .unwrap()
                .unwrap()["data"]["index"],
            2
        );
        assert!(
            a.poll(now + Duration::from_secs(99), |_| panic!())
                .unwrap()
                .is_none()
        );
        assert_eq!(
            a.poll(now + Duration::from_secs(100), |_| Ok(Some(
                json!({"action":"get_output","data":"x".repeat(65536)})
            )))
            .unwrap()
            .unwrap()["status"],
            413
        );
        assert!(a.topics.is_empty());
        b.configure(&data, now).unwrap();
        b.configure(&json!({"action":"unsubscribe"}), now).unwrap();
        assert!(b.poll(now, |_| panic!()).unwrap().is_none());
    }
}
