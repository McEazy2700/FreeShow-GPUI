use super::{
    Button, Confirmation,
    protocol::{Command, Engine, Output, OutputChange, State},
};
use crate::{Cmd::*, Desk, V, json};
use gpui::{Context, Window};
use std::time::{Duration, Instant};

fn observed() -> State {
    State {
        stream: Output {
            active: Some(false),
            updated: Some(Instant::now()),
            ..Default::default()
        },
        ..Default::default()
    }
}
#[test]
fn confirmation_is_specific_single_use_and_expires() {
    let s = observed();
    let now = Instant::now();
    let start = OutputChange::Stream(true);
    let mut c = Confirmation::default();
    assert!(c.consume(start, &s, now).is_err());
    c.0 = Some((start, now));
    assert!(c.consume(OutputChange::Record(true), &s, now).is_err());
    c.0 = Some((start, now));
    assert!(c.consume(start, &s, now + Duration::from_secs(7)).is_err());
    c.0 = Some((start, now));
    assert!(c.consume(start, &s, now).is_ok());
    assert!(c.consume(start, &s, now).is_err());
    let mut stale = observed();
    stale.stream.updated = Instant::now().checked_sub(Duration::from_secs(6));
    assert!(!start.allowed(&stale));
    stale.stream.updated = Some(now);
    stale.stream.changing = true;
    assert!(!start.allowed(&stale));
}
#[test]
fn commands_are_bound_to_active_items_and_replies_are_correlated() {
    let mut e = Engine::default();
    e.refresh();
    let mut scene = None;
    while let Some(v) = e.next(true).unwrap() {
        if v["d"]["requestType"] == "GetSceneList" {
            scene = Some(v);
        }
    }
    let scene = scene.unwrap();
    let payload = json!({"scenes":[{"sceneName":"House"},{"sceneName":"Front"}],"currentProgramSceneName":"House"});
    let reply = |id: &V, kind: &str| json!({"op":7,"d":{"requestId":id,"requestType":kind,"requestStatus":{"result":true},"responseData":payload}});
    let id = &scene["d"]["requestId"];
    e.receive(&reply(&json!("invalid"), "GetSceneList"));
    e.receive(&reply(id, "GetRecordStatus"));
    assert!(e.state.scenes.is_empty());
    e.receive(&reply(id, "GetSceneList"));
    assert_eq!(e.state.scenes, ["Front", "House"]);
    let source = e.next(true).unwrap().unwrap();
    assert_eq!(source["d"]["requestType"], "GetSceneItemList");
    assert_eq!(source["d"]["requestData"]["sceneName"], "House");
    e.receive(&json!({"op":5,"d":{"eventType":"CurrentProgramSceneChanged","eventData":{"sceneName":"Front"}}}));
    e.receive(&json!({"op":7,"d":{"requestId":source["d"]["requestId"],"requestType":"GetSceneItemList","requestStatus":{"result":true},
   "responseData":{"sceneItems":[{"sourceName":"Cam","sceneItemId":1,"sceneItemEnabled":true}]}}}));
    assert_eq!(e.state.scene, "Front");
    assert!(e.state.items.is_empty());
    assert!(
        e.command(Command::Item {
            scene: "House".into(),
            id: 1,
            enabled: false
        })
        .is_err()
    );
    assert!(e.command(Command::Program("unknown".into())).is_err());
    assert!(e.command(Command::Preview("House".into())).is_err());
    e.command(Command::Program("Front".into())).unwrap();
    assert_eq!(
        e.next(false).unwrap().unwrap()["d"]["requestType"],
        "GetSceneItemList"
    );
    assert!(e.next(true).unwrap().is_none());
}
#[test]
fn output_requests_are_explicit_and_never_toggle() {
    let mut e = Engine::default();
    e.state = observed();
    assert!(
        e.command(Command::Output(OutputChange::Stream(false)))
            .is_err()
    );
    e.command(Command::Output(OutputChange::Stream(true)))
        .unwrap();
    let out = e.next(true).unwrap().unwrap();
    assert_eq!(out["d"]["requestType"], "StartStream");
    assert!(
        e.command(Command::Output(OutputChange::Stream(true)))
            .is_err()
    );
    e.receive(&json!({"op":7,"d":{"requestId":out["d"]["requestId"],"requestType":"StartStream","requestStatus":{"result":true}}}));
    assert!(e.state.stream.changing);
    assert_eq!(
        e.next(true).unwrap().unwrap()["d"]["requestType"],
        "GetStreamStatus"
    );
}
impl Desk {
    pub(crate) fn obs_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.handle(Page("OBS"), w, cx);
        assert!(self.obs.client.is_none());
        self.obs.state = Some(observed());
        let change = OutputChange::Stream(true);
        self.obs.action(Button::Arm(change), true, w, cx).unwrap();
        self.handle(Lock, w, cx);
        assert!(self.obs.confirmation.0.is_none());
        assert!(
            self.obs
                .action(Button::Confirm(change), false, w, cx)
                .is_err()
        );
        self.handle(Lock, w, cx);
        self.obs
            .password
            .update(cx, |f, cx| f.set_value("mock password", w, cx));
        self.obs
            .address
            .update(cx, |f, cx| f.set_value("not-a-socket", w, cx));
        assert!(self.obs.action(Button::Connect, true, w, cx).is_err());
        assert!(crate::value(&self.obs.password, cx).is_empty());
        self.obs
            .address
            .update(cx, |f, cx| f.set_value("127.0.0.1:4455", w, cx));
        self.obs.reset();
        self.handle(Page("Show"), w, cx);
    }
}

#[test]
fn stale_observations_cannot_reenable_a_broadcast_control() {
    let mut engine = Engine::default();
    engine.metrics();
    let before = engine.next(true).unwrap().unwrap();
    assert_eq!(before["d"]["requestType"], "GetStreamStatus");
    engine.receive(
        &json!({"op":5,"d":{"eventType":"StreamStateChanged","eventData":{"outputActive":true}}}),
    );
    engine.receive(&json!({"op":7,"d":{"requestType":"GetStreamStatus","requestId":before["d"]["requestId"],"requestStatus":{"result":true},"responseData":{"outputActive":false}}}));
    assert!(engine.state.stream.changing);
    assert!(!OutputChange::Stream(true).allowed(&engine.state));
}
