//! OBS WebSocket 5 JSON RPC. The UI can only request the commands below.
//! A reply is accepted only for its matching request id, type and context.
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;
const MAX_SCENES: usize = 512;
const MAX_INPUTS: usize = 128;
const MAX_WAITING: usize = 384;
const IN_FLIGHT: usize = 24;

pub(super) fn identify(hello: &V, password: &str) -> Result<V> {
    ensure!(
        hello["op"] == 0 && hello["d"]["rpcVersion"].as_u64().is_some_and(|n| n >= 1),
        "Expected an OBS WebSocket 5 greeting"
    );
    // General, config, scenes, inputs, transitions, outputs, scene items, UI, audio meters.
    let subscriptions = 1 | 2 | 4 | 8 | 16 | 64 | 128 | 1024 | 65536;
    let mut data = json!({"rpcVersion":1,"eventSubscriptions":subscriptions});
    let auth = &hello["d"]["authentication"];
    if !auth.is_null() {
        ensure!(
            !password.is_empty(),
            "Enter the WebSocket password shown in OBS"
        );
        let salt = name(&auth["salt"]).context("Invalid OBS authentication salt")?;
        let challenge = name(&auth["challenge"]).context("Invalid OBS authentication challenge")?;
        let hash = |a: &str, b: &str| {
            STANDARD.encode(
                Sha256::new()
                    .chain_update(a.as_bytes())
                    .chain_update(b.as_bytes())
                    .finalize(),
            )
        };
        let secret = Zeroizing::new(hash(password, salt));
        data["authentication"] = V::String(hash(&secret, challenge));
    }
    Ok(json!({"op":1,"d":data}))
}
pub(super) fn identified(reply: &V) -> bool {
    reply["op"] == 2 && reply["d"]["negotiatedRpcVersion"] == 1
}
fn name(v: &V) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
}
fn names(v: &V, key: &str) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .take(MAX_SCENES)
        .filter_map(|item| name(&item[key]).map(str::to_owned))
        .collect()
}
#[derive(Default, Clone, Debug)]
pub(super) struct Output {
    pub active: Option<bool>,
    pub paused: bool,
    pub changing: bool,
    pub ms: u64,
    pub bytes: u64,
    pub updated: Option<Instant>,
}
impl Output {
    fn status(&mut self, data: &V) {
        self.active = data["outputActive"].as_bool();
        self.ms = data["outputDuration"].as_u64().unwrap_or(0);
        self.bytes = data["outputBytes"].as_u64().unwrap_or(0);
        self.paused = data["outputPaused"] == true;
        self.updated = Some(Instant::now());
        self.changing = false;
    }
    fn ready(&self) -> bool {
        !self.changing
            && self.active.is_some()
            && self
                .updated
                .is_some_and(|t| t.elapsed() < Duration::from_secs(4))
    }
}
#[derive(Default, Clone, Debug)]
pub(super) struct Item {
    pub id: i64,
    pub title: String,
    pub enabled: bool,
}
#[derive(Default, Clone, Debug)]
pub(super) struct Input {
    pub title: String,
    pub mute: Option<bool>,
    pub db: Option<f64>,
    pub peak: f32,
}
#[derive(Default, Clone, Debug)]
pub(super) struct State {
    pub catalog: u64,
    // A one-use permission must not survive a temporary change and return
    // to the same scene before the desk has polled the latest snapshot.
    pub air_revision: u64,
    pub scene: String,
    pub preview: String,
    pub studio: Option<bool>,
    pub transition: String,
    pub scenes: Vec<String>,
    pub transitions: Vec<String>,
    pub items: Vec<Item>,
    pub inputs: Vec<Input>,
    pub stream: Output,
    pub recording: Output,
    pub fps: f64,
    pub cpu: f64,
    pub note: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OutputChange {
    Stream(bool),
    Record(bool),
    Pause(bool),
}
impl OutputChange {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stream(true) => "Start streaming",
            Self::Stream(false) => "Stop streaming",
            Self::Record(true) => "Start recording",
            Self::Record(false) => "Stop recording",
            Self::Pause(true) => "Pause recording",
            Self::Pause(false) => "Resume recording",
        }
    }
    pub fn allowed(self, s: &State) -> bool {
        match self {
            Self::Stream(v) => s.stream.ready() && s.stream.active == Some(!v),
            Self::Record(v) => s.recording.ready() && s.recording.active == Some(!v),
            Self::Pause(v) => {
                s.recording.ready() && s.recording.active == Some(true) && s.recording.paused != v
            }
        }
    }
    fn request(self) -> &'static str {
        match self {
            Self::Stream(true) => "StartStream",
            Self::Stream(false) => "StopStream",
            Self::Record(true) => "StartRecord",
            Self::Record(false) => "StopRecord",
            Self::Pause(true) => "PauseRecord",
            Self::Pause(false) => "ResumeRecord",
        }
    }
}
#[derive(Clone, Debug)]
pub(super) enum Command {
    Refresh,
    Program(String),
    Preview(String),
    Studio(bool),
    Transition(String),
    Cut(String),
    Item {
        scene: String,
        id: i64,
        enabled: bool,
    },
    Mute(String, bool),
    Volume(String, f64),
    Output(OutputChange),
}
#[derive(Clone, Debug, PartialEq)]
struct Query {
    kind: &'static str,
    data: V,
}
impl Query {
    fn new(kind: &'static str, data: V) -> Self {
        Self { kind, data }
    }
    fn is_read(&self) -> bool {
        self.kind.starts_with("Get")
    }
}
#[derive(Default)]
pub(super) struct Engine {
    pub state: State,
    counter: u64,
    queue: VecDeque<Query>,
    pending: BTreeMap<String, (Query, Instant)>,
}
impl Engine {
    fn enqueue(&mut self, kind: &'static str, data: V) {
        let q = Query::new(kind, data);
        if self.queue.len() < MAX_WAITING
            && !self.queue.contains(&q)
            && !self.pending.values().any(|(p, _)| p == &q)
        {
            self.queue.push_back(q);
        }
    }
    fn get(&mut self, kind: &'static str) {
        self.enqueue(kind, json!({}));
    }
    fn fresh_status(&mut self, kind: &'static str) {
        // An earlier status reply must not re-enable controls during a change.
        self.pending.retain(|_, (q, _)| q.kind != kind);
        self.get(kind);
    }
    pub fn metrics(&mut self) {
        for kind in ["GetStreamStatus", "GetRecordStatus", "GetStats"] {
            self.get(kind);
        }
    }
    pub fn refresh(&mut self) {
        self.metrics();
        for kind in [
            "GetSceneList",
            "GetStudioModeEnabled",
            "GetSceneTransitionList",
            "GetInputList",
        ] {
            self.get(kind);
        }
    }
    pub fn command(&mut self, c: Command) -> Result<()> {
        let s = &self.state;
        let q = match c {
            Command::Refresh => {
                self.refresh();
                return Ok(());
            }
            Command::Program(scene) | Command::Preview(scene) if !s.scenes.contains(&scene) => {
                anyhow::bail!("Scene is no longer available")
            }
            Command::Program(scene) => {
                Query::new("SetCurrentProgramScene", json!({"sceneName":scene}))
            }
            Command::Preview(scene) => {
                ensure!(s.studio == Some(true), "Enable studio mode first");
                Query::new("SetCurrentPreviewScene", json!({"sceneName":scene}))
            }
            Command::Studio(on) => {
                ensure!(s.studio == Some(!on), "Studio mode changed");
                Query::new("SetStudioModeEnabled", json!({"studioModeEnabled":on}))
            }
            Command::Transition(t) => {
                ensure!(
                    s.transitions.contains(&t),
                    "Transition is no longer available"
                );
                Query::new("SetCurrentSceneTransition", json!({"transitionName":t}))
            }
            Command::Cut(preview) => {
                ensure!(
                    s.studio == Some(true) && !preview.is_empty() && s.preview == preview,
                    "Preview scene changed"
                );
                Query::new("TriggerStudioModeTransition", json!({}))
            }
            Command::Item { scene, id, enabled } => {
                ensure!(
                    scene == s.scene && s.items.iter().any(|a| a.id == id && a.enabled != enabled),
                    "Scene or source changed"
                );
                Query::new(
                    "SetSceneItemEnabled",
                    json!({"sceneName":scene,"sceneItemId":id,"sceneItemEnabled":enabled}),
                )
            }
            Command::Mute(input, on) => {
                ensure!(
                    s.inputs
                        .iter()
                        .any(|i| i.title == input && i.mute == Some(!on)),
                    "Input mute state changed"
                );
                Query::new("SetInputMute", json!({"inputName":input,"inputMuted":on}))
            }
            Command::Volume(input, db) => {
                ensure!(
                    s.inputs.iter().any(|i| i.title == input && i.db.is_some())
                        && (-100.0..=26.0).contains(&db),
                    "Invalid volume"
                );
                Query::new(
                    "SetInputVolume",
                    json!({"inputName":input,"inputVolumeDb":db}),
                )
            }
            Command::Output(change) => {
                ensure!(
                    change.allowed(s),
                    "Output status changed. Refresh before trying again."
                );
                ensure!(
                    !self.pending.values().any(|(q, _)| !q.is_read()
                        && (q.kind.ends_with("Stream") || q.kind.ends_with("Record"))),
                    "Waiting for the previous OBS output command"
                );
                Query::new(change.request(), json!({}))
            }
        };
        ensure!(self.queue.len() < MAX_WAITING, "OBS request queue is full");
        // Never retain a state-changing operation behind a full queue of reads.
        ensure!(
            self.pending.len() < IN_FLIGHT && self.queue.iter().all(Query::is_read),
            "OBS is busy. Try again."
        );
        self.queue.push_front(q);
        Ok(())
    }
    pub fn next(&mut self, enabled: bool) -> Result<Option<V>> {
        ensure!(
            !self
                .pending
                .values()
                .any(|(_, start)| start.elapsed() > Duration::from_secs(8)),
            "OBS stopped responding"
        );
        if self.pending.len() >= IN_FLIGHT {
            return Ok(None);
        }
        while let Some(q) = self.queue.pop_front() {
            if !enabled && !q.is_read() {
                continue;
            }
            self.counter += 1;
            let id = self.counter.to_string();
            let packet =
                json!({"op":6,"d":{"requestId":id,"requestType":q.kind,"requestData":q.data}});
            self.pending.insert(id, (q, Instant::now()));
            return Ok(Some(packet));
        }
        Ok(None)
    }
    pub fn receive(&mut self, v: &V) {
        let d = &v["d"];
        match v["op"].as_u64() {
            Some(5) => self.event(d["eventType"].as_str().unwrap_or_default(), &d["eventData"]),
            Some(7) => {
                let Some(id) = name(&d["requestId"]) else {
                    return;
                };
                let Some((q, _)) = self.pending.get(id) else {
                    return;
                };
                if d["requestType"] != q.kind {
                    return;
                }
                let Some((q, _)) = self.pending.remove(id) else {
                    return;
                };
                if d["requestStatus"]["result"] != true {
                    if !matches!(q.kind, "GetInputMute" | "GetInputVolume") {
                        self.state.note = format!(
                            "OBS declined {} (code {})",
                            q.kind,
                            d["requestStatus"]["code"].as_u64().unwrap_or_default()
                        );
                    }
                    return;
                }
                self.response(q, &d["responseData"]);
            }
            _ => {}
        }
    }
    fn items(&mut self) {
        if !self.state.scene.is_empty() {
            self.enqueue("GetSceneItemList", json!({"sceneName":self.state.scene}));
        }
    }
    fn current(&mut self, scene: &str) {
        if self.state.scene != scene {
            self.state.air_revision = self.state.air_revision.wrapping_add(1);
            self.state.items.clear();
        }
        self.state.scene = scene.into();
        self.items();
    }
    fn input(&mut self, key: &V) -> Option<&mut Input> {
        let key = name(key)?;
        self.state.inputs.iter_mut().find(|v| v.title == key)
    }
    fn response(&mut self, q: Query, d: &V) {
        match q.kind {
            "GetSceneList" => {
                self.state.scenes = names(&d["scenes"], "sceneName");
                self.state.scenes.reverse();
                self.state.preview = name(&d["currentPreviewSceneName"])
                    .unwrap_or_default()
                    .into();
                self.current(name(&d["currentProgramSceneName"]).unwrap_or_default());
            }
            "GetSceneItemList" if q.data["sceneName"] == self.state.scene => {
                self.state.items = d["sceneItems"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(MAX_SCENES)
                    .filter_map(|item| {
                        Some(Item {
                            id: item["sceneItemId"].as_i64()?,
                            title: name(&item["sourceName"])?.into(),
                            enabled: item["sceneItemEnabled"].as_bool()?,
                        })
                    })
                    .collect();
                self.state.items.reverse();
            }
            "GetSceneTransitionList" => {
                self.state.transitions = names(&d["transitions"], "transitionName");
                self.state.transition = name(&d["currentSceneTransitionName"])
                    .unwrap_or_default()
                    .into();
            }
            "GetStudioModeEnabled" => self.state.studio = d["studioModeEnabled"].as_bool(),
            "GetStreamStatus" => self.state.stream.status(d),
            "GetRecordStatus" => self.state.recording.status(d),
            "GetStats" => {
                self.state.cpu = d["cpuUsage"].as_f64().unwrap_or_default();
                self.state.fps = d["activeFps"].as_f64().unwrap_or_default();
            }
            "GetInputList" => {
                self.state.inputs.clear();
                for input in names(&d["inputs"], "inputName")
                    .into_iter()
                    .take(MAX_INPUTS)
                {
                    for request in ["GetInputMute", "GetInputVolume"] {
                        self.enqueue(request, json!({"inputName":input}));
                    }
                    self.state.inputs.push(Input {
                        title: input,
                        ..Default::default()
                    });
                }
            }
            "GetInputMute" => {
                if let Some(input) = self.input(&q.data["inputName"]) {
                    input.mute = d["inputMuted"].as_bool();
                }
            }
            "GetInputVolume" => {
                if let Some(input) = self.input(&q.data["inputName"]) {
                    input.db = d["inputVolumeDb"].as_f64();
                }
            }
            "SetInputMute" => {
                self.enqueue("GetInputMute", json!({"inputName":q.data["inputName"]}))
            }
            "SetInputVolume" => {
                self.enqueue("GetInputVolume", json!({"inputName":q.data["inputName"]}))
            }
            "SetSceneItemEnabled" => self.items(),
            "SetStudioModeEnabled" => {
                self.get("GetStudioModeEnabled");
                self.get("GetSceneList");
            }
            "SetCurrentSceneTransition" => self.get("GetSceneTransitionList"),
            "SetCurrentProgramScene" | "SetCurrentPreviewScene" | "TriggerStudioModeTransition" => {
                self.get("GetSceneList")
            }
            "StartStream" | "StopStream" => {
                self.state.air_revision = self.state.air_revision.wrapping_add(1);
                self.state.stream.changing = true;
                self.fresh_status("GetStreamStatus");
            }
            "StartRecord" | "StopRecord" | "PauseRecord" | "ResumeRecord" => {
                self.state.air_revision = self.state.air_revision.wrapping_add(1);
                self.state.recording.changing = true;
                self.fresh_status("GetRecordStatus");
            }
            _ => {}
        }
    }
    fn event(&mut self, event: &str, d: &V) {
        match event {
            "CurrentProgramSceneChanged" => {
                if let Some(scene) = name(&d["sceneName"]) {
                    self.current(scene);
                }
            }
            "CurrentPreviewSceneChanged" => {
                if let Some(scene) = name(&d["sceneName"]) {
                    self.state.preview = scene.into();
                }
            }
            "SceneCreated" | "SceneRemoved" | "SceneNameChanged" | "SceneListChanged" => {
                self.state.catalog = self.state.catalog.wrapping_add(1);
                self.state.scenes.clear();
                self.fresh_status("GetSceneList")
            }
            "CurrentSceneCollectionChanging"
            | "CurrentSceneCollectionChanged"
            | "CurrentProfileChanging"
            | "CurrentProfileChanged" => {
                self.state = State {
                    catalog: self.state.catalog.wrapping_add(1),
                    ..Default::default()
                };
                self.queue.clear();
                self.pending.clear();
                if event.ends_with("Changed") {
                    self.refresh();
                }
            }
            "StudioModeStateChanged" => {
                self.state.studio = d["studioModeEnabled"].as_bool();
                self.get("GetSceneList");
            }
            "SceneItemCreated" | "SceneItemRemoved" | "SceneItemListReindexed" => self.items(),
            "SceneItemEnableStateChanged" if d["sceneName"] == self.state.scene => {
                if let Some(item) = self
                    .state
                    .items
                    .iter_mut()
                    .find(|i| Some(i.id) == d["sceneItemId"].as_i64())
                    && let Some(enabled) = d["sceneItemEnabled"].as_bool()
                {
                    item.enabled = enabled;
                }
            }
            "CurrentSceneTransitionChanged" => {
                if let Some(t) = name(&d["transitionName"]) {
                    self.state.transition = t.into();
                }
            }
            "InputCreated" | "InputRemoved" | "InputNameChanged" => self.get("GetInputList"),
            "InputMuteStateChanged" => {
                if let Some(i) = self.input(&d["inputName"]) {
                    i.mute = d["inputMuted"].as_bool();
                }
            }
            "InputVolumeChanged" => {
                if let Some(i) = self.input(&d["inputName"]) {
                    i.db = d["inputVolumeDb"].as_f64();
                }
            }
            "InputVolumeMeters" => {
                for entry in d["inputs"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(MAX_INPUTS)
                {
                    if let Some(i) = self.input(&entry["inputName"]) {
                        let peak = entry["inputLevelsMul"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .take(16)
                            .filter_map(|v| v[1].as_f64().or_else(|| v[0].as_f64()))
                            .fold(0., f64::max);
                        i.peak = ((20. * peak.max(0.001).log10() + 60.) / 60.).clamp(0., 1.) as f32;
                    }
                }
            }
            "StreamStateChanged" => {
                self.state.air_revision = self.state.air_revision.wrapping_add(1);
                self.state.stream.changing = true;
                self.fresh_status("GetStreamStatus");
            }
            "RecordStateChanged" => {
                self.state.air_revision = self.state.air_revision.wrapping_add(1);
                self.state.recording.changing = true;
                self.fresh_status("GetRecordStatus");
            }
            _ => {}
        }
    }
}
