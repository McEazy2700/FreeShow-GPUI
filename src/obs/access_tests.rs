use super::*;
use crate::obs::protocol::{Engine, Output};

fn observed() -> State {
    let inactive = Output {
        active: Some(false),
        updated: Some(Instant::now()),
        ..Default::default()
    };
    State {
        scene: "Public".into(),
        scenes: vec!["Public".into(), "Private".into()],
        stream: inactive.clone(),
        recording: inactive,
        ..Default::default()
    }
}
fn scene(name: &str) -> ApiRequest {
    ApiRequest::parse(&json!({"action":"obs_set_scene","id":name})).unwrap()
}
fn request(change: OutputChange) -> ApiRequest {
    ApiRequest::parse(&json!({"action":action(change).unwrap()})).unwrap()
}

#[test]
fn output_permissions_are_exact_one_use_and_never_toggle() {
    let key = Arc::new(());
    let s = observed();
    let now = Instant::now();
    let start = OutputChange::Stream(true);
    let record = OutputChange::Record(true);
    let mut grant = Access::default();
    assert!(grant.authorize(request(start), &key, &s, now).is_err());
    assert!(
        grant
            .decide(Decision::Confirm(start), &key, &s, now)
            .is_err()
    );
    assert!(
        grant
            .decide(Decision::Arm(OutputChange::Stream(false)), &key, &s, now)
            .is_err()
    );
    grant.decide(Decision::Arm(start), &key, &s, now).unwrap();
    assert!(grant.authorize(request(start), &key, &s, now).is_err());
    assert!(
        grant
            .decide(Decision::Confirm(record), &key, &s, now)
            .is_err()
    );
    grant.decide(Decision::Arm(start), &key, &s, now).unwrap();
    grant
        .decide(Decision::Confirm(start), &key, &s, now)
        .unwrap();
    let summary = grant.summary(&key, &s, now);
    assert_eq!(
        summary,
        json!({"scenes":[],"output":"obs_start_livestream"})
    );
    assert!(grant.authorize(request(record), &key, &s, now).is_err());
    let ticket = grant.authorize(request(start), &key, &s, now).unwrap();
    assert!(grant.authorize(request(start), &key, &s, now).is_err());
    assert!(ticket.valid(&s, now));
    assert!(!ticket.valid(&s, now + QUEUE));
    let mut other = s.clone();
    other.air_revision += 2;
    assert!(!ticket.valid(&other, now));
    other = s.clone();
    other.stream.changing = true;
    assert!(!ticket.valid(&other, now));
    assert!(grant.summary(&key, &s, now)["output"].is_null());
}

#[test]
fn confirming_requires_the_same_program_connection_and_recent_status() {
    let key = Arc::new(());
    let now = Instant::now();
    let op = OutputChange::Record(true);
    for case in 0..6 {
        let mut s = observed();
        let mut grant = Access::default();
        grant.decide(Decision::Arm(op), &key, &s, now).unwrap();
        let mut at = now;
        match case {
            0 => at += CONFIRM,
            1 => s.scene = "Private".into(),
            2 => s.recording.updated = now.checked_sub(Duration::from_secs(10)),
            3 => s.catalog += 1,
            4 => {
                grant.maintain(Some(&key), Some(&s), false, at);
            }
            _ => {
                grant.maintain(None, Some(&s), true, at);
            }
        }
        assert!(
            grant.decide(Decision::Confirm(op), &key, &s, at).is_err(),
            "case {case}"
        );
    }
    let s = observed();
    let mut access = Access::default();
    access.decide(Decision::Arm(op), &key, &s, now).unwrap();
    access.decide(Decision::Confirm(op), &key, &s, now).unwrap();
    assert!(
        access
            .authorize(request(op), &key, &s, now + VALID)
            .is_err()
    );
}

#[test]
fn private_scene_names_are_never_disclosed_and_revocation_cancels_queue_tickets() {
    for case in 0..5 {
        let mut engine = Engine::default();
        engine.state = observed();
        let key = Arc::new(());
        let now = Instant::now();
        let mut access = Access::default();
        access
            .decide(
                Decision::Scene("Public".into(), true),
                &key,
                &engine.state,
                now,
            )
            .unwrap();
        assert_eq!(
            access.summary(&key, &engine.state, now),
            json!({"scenes":["Public"],"output":null})
        );
        assert!(
            access
                .authorize(scene("Private"), &key, &engine.state, now)
                .is_err()
        );
        assert!(
            access
                .authorize(scene("Public"), &Arc::new(()), &engine.state, now)
                .is_err()
        );
        let queued = access
            .authorize(scene("Public"), &key, &engine.state, now)
            .unwrap();
        assert!(queued.valid(&engine.state, now));
        match case {
            0 => drop(key),
            1 => access
                .decide(Decision::Revoke, &key, &engine.state, now)
                .unwrap(),
            2 => {
                access.maintain(None, Some(&engine.state), true, now);
            }
            3 => engine.receive(
                &json!({"op":5,"d":{"eventType":"CurrentSceneCollectionChanged","eventData":{}}}),
            ),
            _ => {
                engine.receive(&json!({"op":5,"d":{"eventType":"SceneNameChanged","eventData":{}}}))
            }
        }
        assert!(!queued.valid(&engine.state, now), "case {case}");
    }
}

#[test]
fn malformed_or_extra_control_fields_fail_closed() {
    for msg in [
        json!({"action":"obs_set_scene","id":""}),
        json!({"action":"obs_set_scene","id":"Hidden\u{202e}name"}),
        json!({"action":"obs_set_scene","id":"x".repeat(513)}),
        json!({"action":"obs_set_scene","id":"House","index":1}),
        json!({"action":"obs_start_recording","value":true}),
        json!({"action":"obs_start_livestream","url":"ignored"}),
        json!({"action":"obs_stop_livestream","password":"ignored"}),
        json!({"action":"obs_stop_recording","id":"target"}),
        json!({"action":"obs_pause_recording"}),
        json!({"action":"obs_connect"}),
    ] {
        assert!(ApiRequest::parse(&msg).is_err());
    }
}
