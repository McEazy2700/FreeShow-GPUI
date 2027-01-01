//! An in-process OBS 5 peer. Never looks for, or talks to, a real OBS server.
use super::*;
use serde_json::json;
use std::{net::TcpListener, thread};
use tungstenite::protocol::{CloseFrame, frame::coding::CloseCode};

fn hello() -> V {
    json!({"op":0,"d":{"obsWebSocketVersion":"5.3.0","rpcVersion":1,
   "authentication":{"salt":"synth-salt","challenge":"local-test"}}})
}
#[test]
fn authentication_interoperability_and_anonymous_sessions() {
    let packet = identify(&hello(), "mock password").unwrap();
    assert_eq!(packet["op"], 1);
    assert_eq!(
        packet["d"]["authentication"],
        "jkj4fOM2rt3WMuUIHUzTUi+6cFYlb6jaiygE7RoBqak="
    );
    assert!(!packet.to_string().contains("mock password"));
    assert!(identify(&hello(), "").is_err());
    let open = json!({"op":0,"d":{"rpcVersion":1}});
    assert!(
        identify(&open, "").unwrap()["d"]
            .get("authentication")
            .is_none()
    );
    assert!(identify(&json!({"op":0,"d":{"rpcVersion":0}}), "").is_err());
    assert!(!identified(&json!({"op":2,"d":{"negotiatedRpcVersion":2}})));
}
#[test]
fn server_addresses_are_pinned_and_require_lan_tls() {
    for bad in [
        "127.0.0.1:0",
        "ws://10.1.1.3:4455",
        "wss://192.0.2.1:4455",
        "ws://host:1",
        "ws://user:pass@127.0.0.1:4455",
        "https://127.0.0.1:80",
        "127.0.0.1:4455/?key=a",
        "0.0.0.0:4455",
    ] {
        assert!(endpoint(bad).is_err(), "{bad}");
    }
    assert_eq!(
        endpoint("localhost:4455").unwrap().1,
        "ws://127.0.0.1:4455/"
    );
    assert!(endpoint("ws://[::1]:4455").is_ok());
    assert!(endpoint("wss://192.168.1.10:443/").is_ok());
}
fn packet(data: V) -> Message {
    Message::Text(data.to_string().into())
}
fn authenticate(listener: TcpListener) -> WebSocket<TcpStream> {
    let (stream, peer) = listener.accept().unwrap();
    assert!(peer.ip().is_loopback());
    stream.set_nodelay(true).unwrap();
    stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    stream.set_write_timeout(Some(TIMEOUT)).unwrap();
    let mut ws = tungstenite::accept(stream).unwrap();
    ws.send(packet(hello())).unwrap();
    let frame = ws.read().unwrap();
    let login: V = serde_json::from_str(frame.to_text().unwrap()).unwrap();
    assert_eq!(login, identify(&hello(), "mock password").unwrap());
    ws
}
fn mock(listener: TcpListener) {
    let mut ws = authenticate(listener);
    ws.send(packet(json!({"op":2,"d":{"negotiatedRpcVersion":1}})))
        .unwrap();
    let mut front = false;
    while let Ok(Message::Text(line)) = ws.read() {
        let query: V = serde_json::from_str(line.as_str()).unwrap();
        assert_eq!(query["op"], 6);
        let d = &query["d"];
        let kind = d["requestType"].as_str().unwrap();
        let data = match kind {
            "GetSceneList" => {
                json!({"currentProgramSceneName":if front{"Front"}else{"House"},"scenes":[{"sceneName":"Front"},{"sceneName":"House"}]})
            }
            "GetSceneItemList" => {
                json!({"sceneItems":[{"sceneItemId":4,"sourceName":"Synthetic Source","sceneItemEnabled":true}]})
            }
            "GetInputList" => json!({"inputs":[{"inputName":"Meter"}]}),
            "GetInputVolume" => json!({"inputVolumeDb":-4.0}),
            "GetInputMute" => json!({"inputMuted":false}),
            "GetStreamStatus" => json!({"outputActive":false}),
            "GetRecordStatus" => {
                json!({"outputActive":true,"outputPaused":true,"outputDuration":5000})
            }
            "GetStats" => json!({"cpuUsage":4.1,"activeFps":30}),
            "GetStudioModeEnabled" => json!({"studioModeEnabled":false}),
            "GetSceneTransitionList" => {
                json!({"currentSceneTransitionName":"Fade","transitions":[{"transitionName":"Fade"}]})
            }
            "SetCurrentProgramScene" => {
                assert_eq!(d["requestData"]["sceneName"], "Front");
                front = true;
                ws.send(packet(json!({"op":5,"d":{"eventType":"CurrentProgramSceneChanged","eventData":{"sceneName":"Front"}}}))).unwrap();
                json!({})
            }
            other => panic!("Unexpected command {other}"),
        };
        if ws.send(packet(json!({"op":7,"d":{"requestType":kind,"requestId":d["requestId"],"requestStatus":{"result":true,"code":100},"responseData":data}}))).is_err(){break;}
    }
    assert!(front);
}
fn wait(client: &Client, condition: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let start = Instant::now();
    while start.elapsed() < TIMEOUT + Duration::from_secs(3) {
        if let Some(snapshot) = client.poll()
            && (condition(&snapshot) || snapshot.is_err())
        {
            return snapshot;
        }
        thread::sleep(Duration::from_millis(8));
    }
    panic!("Timed out waiting for mock OBS");
}
#[test]
fn local_websocket_lists_and_events_require_live_permission() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || mock(listener));
    let c = Client::connect(&address.to_string(), Zeroizing::new("mock password".into())).unwrap();
    let state = wait(&c, |s| {
        s.as_ref().is_ok_and(|s| {
            !s.items.is_empty()
                && s.inputs
                    .first()
                    .is_some_and(|v| v.db.is_some() && v.mute.is_some())
        })
    })
    .unwrap();
    assert_eq!(state.scene, "House");
    assert_eq!(state.items[0].title, "Synthetic Source");
    assert_eq!(state.transition, "Fade");
    assert!(state.recording.paused);
    assert_eq!(state.stream.active, Some(false));
    assert_eq!(state.inputs[0].db, Some(-4.));
    assert!(c.send(Command::Program("Front".into())).is_err());
    c.permit(true);
    let token = c.shared.permission.load(Ordering::Acquire);
    c.permit(false);
    c.permit(true);
    assert!(!c.shared.allows(token));
    c.send(Command::Program("Front".into())).unwrap();
    let state = wait(&c, |s| {
        s.as_ref()
            .is_ok_and(|s| s.scene == "Front" && !s.items.is_empty())
    })
    .unwrap();
    assert_eq!(state.items[0].id, 4);
    drop(c);
    server.join().unwrap();
}
#[test]
fn authentication_failure_never_displays_peer_text() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let mut ws = authenticate(listener);
        ws.close(Some(CloseFrame {
            code: CloseCode::Library(4009),
            reason: "private peer message".into(),
        }))
        .unwrap();
    });
    let c = Client::connect(&address.to_string(), Zeroizing::new("mock password".into())).unwrap();
    let err = wait(&c, |s| s.is_err()).unwrap_err();
    assert!(err.contains("authentication failed"));
    assert!(!err.contains("private peer"));
    server.join().unwrap();
}

#[test]
fn silent_connection_accepts_commands_after_multiple_idle_periods() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || mock(listener));
    let client =
        Client::connect(&address.to_string(), Zeroizing::new("mock password".into())).unwrap();
    wait(&client, |s| {
        s.as_ref()
            .is_ok_and(|s| s.scene == "House" && !s.items.is_empty())
    })
    .unwrap();
    // Let all initial responses drain. The client must be able to wake up
    // independently of the next status heartbeat or any remote traffic.
    thread::sleep(Duration::from_millis(180));
    client.permit(true);
    let stale = client.shared.permission.load(Ordering::Acquire);
    client.permit(false);
    client.permit(true);
    client
        .tx
        .try_send(Queued::Local(stale, Command::Program("House".into())))
        .unwrap();
    client.send(Command::Program("Front".into())).unwrap();
    let result = wait(&client, |s| {
        s.as_ref()
            .is_ok_and(|s| s.scene == "Front" && !s.items.is_empty())
    })
    .unwrap();
    assert_eq!(result.items[0].title, "Synthetic Source");
    drop(client);
    server.join().unwrap();
}

fn mock_permitted(listener: TcpListener) {
    let mut ws = authenticate(listener);
    ws.send(packet(json!({"op":2,"d":{"negotiatedRpcVersion":1}})))
        .unwrap();
    let mut current = "House";
    let mut live = false;
    let mut record = false;
    let mut received = Vec::new();
    while let Ok(Message::Text(line)) = ws.read() {
        let request: V = serde_json::from_str(&line).unwrap();
        let d = &request["d"];
        let kind = d["requestType"].as_str().unwrap();
        let reply = match kind {
            "GetSceneList" => {
                json!({"currentProgramSceneName":current,"scenes":[{"sceneName":"House"},{"sceneName":"Front"}]})
            }
            "GetSceneItemList" => json!({"sceneItems":[]}),
            "GetInputList" => json!({"inputs":[]}),
            "GetStreamStatus" => json!({"outputActive":live}),
            "GetRecordStatus" => json!({"outputActive":record}),
            "GetStats" | "GetStudioModeEnabled" | "GetSceneTransitionList" => json!({}),
            "SetCurrentProgramScene" => {
                assert_eq!(d["requestData"], json!({"sceneName":"Front"}));
                current = "Front";
                received.push(kind.to_owned());
                json!({})
            }
            "StartRecord" | "StopRecord" | "StartStream" | "StopStream" => {
                assert_eq!(current, "Front");
                assert_eq!(d["requestData"], json!({}));
                let on = kind.starts_with("Start");
                if kind.ends_with("Record") {
                    record = on
                } else {
                    live = on
                }
                received.push(kind.to_owned());
                json!({})
            }
            _ => panic!("Unexpected OBS message"),
        };
        if ws.send(packet(json!({"op":7,"d":{"requestType":kind,"requestId":d["requestId"],"requestStatus":{"result":true,"code":100},"responseData":reply}}))).is_err(){break;}
    }
    assert_eq!(
        received,
        [
            "SetCurrentProgramScene",
            "StartRecord",
            "StopRecord",
            "StartStream",
            "StopStream"
        ]
    );
}

#[test]
fn approved_api_actions_reach_only_the_disposable_authenticated_obs_peer() {
    use crate::obs::{
        ApiRequest,
        access::{Access, Decision},
        protocol::OutputChange,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || mock_permitted(listener));
    let c = Client::connect(&address.to_string(), Zeroizing::new("mock password".into())).unwrap();
    let key = Arc::new(());
    let mut state = wait(&c, |v| {
        v.as_ref().is_ok_and(|s| {
            s.scene == "House"
                && s.stream.active == Some(false)
                && s.recording.active == Some(false)
        })
    })
    .unwrap();
    // The operator page is hidden, so local commands cannot get through.
    c.permit(false);
    assert!(c.send(Command::Program("House".into())).is_err());
    let command = |id: &str| ApiRequest::parse(&json!({"action":"obs_set_scene","id":id})).unwrap();
    let mut access = Access::default();
    let at = Instant::now();
    access
        .decide(Decision::Scene("House".into(), true), &key, &state, at)
        .unwrap();
    let stale = access
        .authorize(command("House"), &key, &state, at)
        .unwrap();
    access.decide(Decision::Revoke, &key, &state, at).unwrap();
    c.send_api(stale).unwrap();
    access
        .decide(Decision::Scene("Front".into(), true), &key, &state, at)
        .unwrap();
    c.send_api(
        access
            .authorize(command("Front"), &key, &state, at)
            .unwrap(),
    )
    .unwrap();
    state = wait(&c, |v| v.as_ref().is_ok_and(|s| s.scene == "Front")).unwrap();
    for (action, change) in [
        ("obs_start_recording", OutputChange::Record(true)),
        ("obs_stop_recording", OutputChange::Record(false)),
        ("obs_start_livestream", OutputChange::Stream(true)),
        ("obs_stop_livestream", OutputChange::Stream(false)),
    ] {
        let at = Instant::now();
        let mut once = Access::default();
        let request = || ApiRequest::parse(&json!({"action":action})).unwrap();
        once.decide(Decision::Arm(change), &key, &state, at)
            .unwrap();
        assert!(once.authorize(request(), &key, &state, at).is_err());
        once.decide(Decision::Confirm(change), &key, &state, at)
            .unwrap();
        c.send_api(once.authorize(request(), &key, &state, at).unwrap())
            .unwrap();
        assert!(once.authorize(request(), &key, &state, at).is_err());
        state = wait(&c, |v| {
            v.as_ref().is_ok_and(|s| match change {
                OutputChange::Record(on) => !s.recording.changing && s.recording.active == Some(on),
                OutputChange::Stream(on) => !s.stream.changing && s.stream.active == Some(on),
                _ => false,
            })
        })
        .unwrap();
    }
    drop(c);
    server.join().unwrap();
}
