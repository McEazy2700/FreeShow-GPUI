//! All recognition, event and device fixtures are synthetic. No device scan,
//! native recognizer, microphone, API listener or remote service.
use super::{Console, Desk, Grant, Instant, Mode, Permit, SpeechRequest, Worker};
use crate::captions::Display;
use gpui::Context;
use serde_json::json;
use std::time::Duration;

#[test]
fn upstream_toggles_and_strict_bounds() {
    let mut d = json!({"action":"smart_toggle_stt"});
    assert_eq!(SpeechRequest::parse(&d).unwrap().0, None);
    for v in [true, false] {
        for val in [json!(v), json!(v.to_string())] {
            d["value"] = val;
            assert_eq!(SpeechRequest::parse(&d).unwrap().0, Some(v));
        }
    }
    for val in [json!(null), json!(1), json!("yes"), json!({"value":true})] {
        d["value"] = val;
        assert!(SpeechRequest::parse(&d).is_err());
    }
    for key in [
        "engine", "device", "publish", "language", "roomId", "url", "path", "token",
    ] {
        let mut d = json!({"action":"smart_toggle_stt","value":true});
        d[key] = json!("ignored");
        assert!(SpeechRequest::parse(&d).is_err());
    }
}

fn reviewed() -> Console {
    Console {
        open: true,
        serial: 10,
        review: Some(Mode::Private),
        grant: Some(Grant::new(4, Permit::Private(10))),
        ..Default::default()
    }
}
fn take(s: &mut Console, v: Option<bool>) -> anyhow::Result<bool> {
    let now = Instant::now() + Duration::from_millis(500);
    s.redeem(SpeechRequest(v), 4, now, now)
}

#[test]
fn approval_is_single_use_stale_requests_and_changed_targets_fail_closed() {
    let mut s = reviewed();
    assert!(take(&mut s, None).unwrap());
    assert!(take(&mut s, None).is_err());
    let mut s = reviewed();
    s.serial += 1;
    assert!(take(&mut s, None).is_err());
    let mut s = reviewed();
    s.review = Some(Mode::Live);
    assert!(take(&mut s, Some(true)).is_err());
    let mut s = reviewed();
    s.stop(true);
    assert!(take(&mut s, Some(true)).is_err());
    assert!(take(&mut reviewed(), Some(false)).is_err());
    let now = Instant::now() + Duration::from_millis(100);
    for (generation, queued, clock) in [
        (4, now - Duration::from_secs(1), now),
        (5, now, now),
        (4, now, now + Duration::from_secs(31)),
        (4, now + Duration::from_millis(1), now),
    ] {
        let mut s = reviewed();
        assert!(
            s.redeem(SpeechRequest(None), generation, queued, clock)
                .is_err()
        );
        assert!(s.grant.is_none());
    }
}

fn fake(message: &str) -> Worker {
    Worker::Fixture {
        message: Some(message.into()),
        stopped: false,
        finished: false,
    }
}

#[test]
fn stop_needs_an_independent_grant_for_this_session_only() {
    let mut s = reviewed();
    s.worker = Some(fake("demo"));
    assert!(take(&mut s, None).is_err());
    s.grant = Some(Grant::new(4, Permit::Stop(9)));
    assert!(take(&mut s, None).is_err());
    s.grant = Some(Grant::new(4, Permit::Stop(10)));
    assert!(!take(&mut s, Some(false)).unwrap());
    assert!(take(&mut s, None).is_err());
    s.grant = Some(Grant::new(4, Permit::Stop(10)));
    s.worker.as_mut().unwrap().stop();
    assert!(take(&mut s, None).is_err());
}

impl Desk {
    pub(in crate::captions) fn synthetic_speech_check(&mut self, cx: &mut Context<Self>) {
        assert_eq!(self.page, "Captions");
        let feed = |live, text: &str| Console {
            open: true,
            worker: Some(fake(text)),
            live,
            ..Default::default()
        };
        self.captions.speech = feed(false, "Private sample");
        self.sync(cx);
        assert_eq!(
            self.captions.speech.phrase.as_deref(),
            Some("Private sample")
        );
        assert!(self.captions.feed.is_none() && cx.global::<Display>().text.is_none());
        self.captions.stop_speech(false);
        assert!(self.captions.speech.phrase.is_none());
        self.captions.speech = feed(true, "x\u{0001}y");
        self.sync(cx);
        assert!(cx.global::<Display>().text.is_none());
        self.captions.speech = feed(true, "Live sample");
        self.sync(cx);
        assert_eq!(cx.global::<Display>().text.as_deref(), Some("Live sample"));
        assert!(self.captions.speech.phrase.is_none());
        self.captions.speech.worker = Some(fake("Late phrase"));
        self.locked = true;
        self.sync(cx);
        assert!(self.captions.speech.stopping());
        assert!(!self.captions.speech.open);
        assert!(cx.global::<Display>().text.is_none());
        self.locked = false;
        self.sync(cx);
        assert!(cx.global::<Display>().text.is_none());
        self.captions.close_speech();
        assert!(!self.captions.speech.active());
    }
}
