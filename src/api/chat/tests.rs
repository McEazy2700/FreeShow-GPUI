use super::{Delivery, Event, LIMIT, Log, Waiter, incoming};
use serde_json::json;
use std::{
    sync::mpsc::sync_channel,
    time::{Duration, Instant},
};

fn sent(_: Event) -> Delivery {
    Delivery {
        clients: 1,
        accepted: 1,
    }
}
#[test]
fn options_are_inert_unique_trimmed_and_answered_only_once() {
    let mut log = Log::default();
    let q = json!({"action":"send_chat_message","id":"talk.1","sender":"  Desk  ","text":" Ready? ","options":[" No ","Yes"]});
    let now = Instant::now();
    assert_eq!(
        log.receive(&q, None, false, now).unwrap(),
        json!({"id":"talk.1","status":"received"})
    );
    assert_eq!(log.unread, 1);
    assert_eq!(log.entries[0].text, "Ready?");
    let key = log.entries[0].key;
    assert!(log.respond(key, 9, now, sent).is_err());
    assert!(log.respond(key, 1, now, |_| Delivery::default()).is_err());
    log.respond(key, 0, now, |event| {
        let Event::Response(body) = event else {
            panic!("wrong event")
        };
        assert_eq!(body["sender"], "Desk");
        assert_eq!(body["value"], "No");
        assert_eq!(body["messageId"], "talk.1");
        assert!(body["timestamp"].is_i64());
        assert!(body.get("text").is_none());
        Delivery {
            clients: 1,
            accepted: 1,
        }
    })
    .unwrap();
    assert!(log.respond(key, 1, now, sent).is_err());
    assert!(
        log.receive(&q, None, false, now + Duration::from_secs(1))
            .is_err()
    );
    assert!(log.send("   ", sent).is_err());
    log.clear();
    assert!(log.entries.is_empty() && log.unread == 0);
    log.receive(&q, None, true, now + Duration::from_secs(2))
        .unwrap();
    assert_eq!(log.unread, 0);
    assert!(log.respond(key, 1, now, sent).is_err());
}
#[test]
fn refuses_callbacks_routing_metadata_and_deceptive_or_oversized_fields() {
    let sample = json!({"action":"send_chat_message","text":"Hello"});
    assert!(incoming(&sample, None).is_ok());
    for (key, value) in [
        ("callbackUrl", json!("http://localhost/")),
        ("socketId", json!("pretend")),
        ("metadata", json!({"password":"private"})),
        ("actions", json!(["next_slide"])),
        ("sender", json!("name\nFake")),
        ("sender", json!("\u{202e}test")),
        ("id", json!("bad/path")),
        ("text", json!("x".repeat(2049))),
        ("text", json!(" \n ")),
        ("text", json!(5)),
        ("options", json!(["A", " A "])),
        ("options", json!([true])),
        ("options", json!([""])),
        ("options", json!(vec!["ok"; 9])),
    ] {
        let mut q = sample.clone();
        q[key] = value;
        assert!(incoming(&q, None).is_err(), "{key}");
    }
}
#[test]
fn history_rate_limit_timeout_and_cancel_are_bounded() {
    let mut log = Log::default();
    let now = Instant::now();
    let q = json!({"action":"send_chat_message","id":"a","text":"Hello","options":["Check"]});
    let (answer, rx) = sync_channel(1);
    let until = now + Duration::from_secs(60);
    log.receive(&q, Some(Waiter { until, answer }), false, now)
        .unwrap();
    let key = log.entries[0].key;
    assert!(log.respond(key, 0, until, sent).is_err());
    for n in 0..LIMIT {
        let mut next = q.clone();
        next["id"] = json!(format!("q{n}"));
        if n == 0 {
            assert!(log.receive(&next, None, false, now).is_err());
        }
        log.receive(&next, None, false, now + Duration::from_secs(n as u64 + 1))
            .unwrap();
    }
    assert_eq!(log.entries.len(), LIMIT);
    assert_eq!(log.unread, LIMIT);
    assert!(log.respond(key, 0, now, sent).is_err());
    assert!(matches!(
        rx.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Disconnected)
    ));
}

#[test]
fn history_is_chronological_with_reply_timestamps_and_no_waiter_data() {
    let mut log = Log::default();
    let now = Instant::now();
    log.receive(
        &json!({"action":"send_chat_message","id":"q","text":"Confirm","options":["OK"]}),
        None,
        false,
        now,
    )
    .unwrap();
    log.send("Checking", sent).unwrap();
    let items = log.history();
    assert_eq!(items[0]["id"], "q");
    assert_eq!(items[0]["read"], false);
    assert_eq!(items[1]["text"], "Checking");
    assert_eq!(items[1]["read"], true);
    assert_eq!(items[1]["direction"], "outgoing");
    assert_eq!(log.unread, 1);
    log.respond(log.entries[1].key, 0, now, sent).unwrap();
    let item = &log.history()[0];
    assert_eq!(item["response"]["value"], "OK");
    assert!(item["response"]["timestamp"].is_i64());
    assert_eq!(item["read"], true);
    assert!(item.get("waiter").is_none() && item.get("key").is_none());
    log.clear();
    assert_eq!(log.history(), json!([]));
}
