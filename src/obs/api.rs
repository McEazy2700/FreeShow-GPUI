//! Local API grants are created only in the native OBS panel. Output
//! commands have a separate exact, one-use grant bound to the on-air
//! scene. No API request can create or refresh either permission.
use super::protocol::{Command, OutputChange, State};
use crate::{Desk, V, json};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

const CONFIRM: Duration = Duration::from_secs(6);
const VALID: Duration = Duration::from_secs(60);
const QUEUE: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq)]
pub(crate) struct ApiRequest(Request);
#[derive(Debug, PartialEq)]
enum Request {
    Scene(String),
    Output(OutputChange),
}
fn scene_id(id: &str) -> bool {
    !id.trim().is_empty()
        && id.len() <= 512
        && !id
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
fn unique(state: &State, id: &str) -> bool {
    scene_id(id) && state.scenes.iter().filter(|s| s.as_str() == id).count() == 1
}
fn action(change: OutputChange) -> Option<&'static str> {
    Some(match change {
        OutputChange::Stream(true) => "obs_start_livestream",
        OutputChange::Stream(false) => "obs_stop_livestream",
        OutputChange::Record(true) => "obs_start_recording",
        OutputChange::Record(false) => "obs_stop_recording",
        OutputChange::Pause(_) => return None,
    })
}
impl ApiRequest {
    pub(crate) fn parse(data: &V) -> Result<Self> {
        let keys = data.as_object().context("Missing OBS request")?.len();
        let name = data["action"].as_str().context("Missing OBS action")?;
        if name == "obs_set_scene" {
            let id = data["id"]
                .as_str()
                .context("Use the exact OBS scene name")?;
            ensure!(keys == 2 && scene_id(id), "Invalid OBS scene command");
            return Ok(Self(Request::Scene(id.to_owned())));
        }
        ensure!(keys == 1, "Unexpected OBS arguments");
        let change = [
            OutputChange::Stream(true),
            OutputChange::Stream(false),
            OutputChange::Record(true),
            OutputChange::Record(false),
        ]
        .into_iter()
        .find(|c| action(*c) == Some(name))
        .context("Unknown OBS request")?;
        Ok(Self(Request::Output(change)))
    }
}

#[derive(Clone, Debug)]
pub(super) enum Decision {
    Scene(String, bool),
    Arm(OutputChange),
    Confirm(OutputChange),
    Cancel,
    Revoke,
}
#[derive(Clone)]
pub(super) struct Approval {
    pub change: OutputChange,
    pub scene: String,
    air_revision: u64,
    pub expires: Instant,
}
impl Approval {
    fn valid(&self, state: &State, now: Instant) -> bool {
        now < self.expires
            && self.scene == state.scene
            && self.air_revision == state.air_revision
            && self.change.allowed(state)
    }
}
#[derive(Default)]
pub(super) struct Access {
    session: Weak<()>,
    kill: Arc<()>,
    catalog: u64,
    pub scenes: BTreeSet<String>,
    pub pending: Option<Approval>,
    pub permit: Option<Approval>,
    last: Option<Instant>,
}

/// A command can wait briefly in the worker queue. Dropping either session
/// key invalidates every waiting command, even across an immediate unlock.
pub(super) struct Ticket {
    session: Weak<()>,
    grant: Weak<()>,
    catalog: u64,
    expires: Instant,
    request: Request,
    program: String,
    air_revision: u64,
}
impl Ticket {
    pub(super) fn valid(&self, s: &State, now: Instant) -> bool {
        self.session.strong_count() > 0
            && self.grant.strong_count() > 0
            && self.catalog == s.catalog
            && now < self.expires
            && match &self.request {
                Request::Scene(name) => unique(s, name),
                Request::Output(change) => {
                    s.scene == self.program
                        && s.air_revision == self.air_revision
                        && change.allowed(s)
                }
            }
    }
    pub(super) fn command(&self) -> Command {
        match &self.request {
            Request::Scene(name) => Command::Program(name.clone()),
            Request::Output(change) => Command::Output(*change),
        }
    }
}

impl Access {
    pub fn active(&self) -> bool {
        !self.scenes.is_empty()
            || self.pending.is_some()
            || self.permit.is_some()
            || self.last.is_some()
    }
    fn bound(&self, key: &Arc<()>, s: &State) -> bool {
        self.catalog == s.catalog && self.session.ptr_eq(&Arc::downgrade(key))
    }
    pub fn maintain(
        &mut self,
        key: Option<&Arc<()>>,
        s: Option<&State>,
        visible: bool,
        now: Instant,
    ) -> bool {
        if !self.active() {
            return false;
        }
        let Some(s) = s.filter(|s| key.is_some_and(|key| self.bound(key, s))) else {
            *self = Self::default();
            return true;
        };
        let mut dirty = false;
        if self
            .pending
            .as_ref()
            .is_some_and(|p| !visible || !p.valid(s, now))
        {
            self.pending = None;
            dirty = true;
        }
        if self.permit.as_ref().is_some_and(|p| !p.valid(s, now)) {
            self.permit = None;
            dirty = true;
        }
        if self
            .last
            .is_some_and(|at| now.saturating_duration_since(at) >= QUEUE)
        {
            self.last = None;
            dirty = true;
        }
        dirty
    }
    pub fn decide(
        &mut self,
        decision: Decision,
        key: &Arc<()>,
        s: &State,
        now: Instant,
    ) -> Result<()> {
        self.maintain(Some(key), Some(s), true, now);
        if !self.bound(key, s) {
            *self = Self {
                session: Arc::downgrade(key),
                catalog: s.catalog,
                ..Default::default()
            };
        }
        match decision {
            Decision::Revoke => *self = Self::default(),
            Decision::Cancel => {
                self.pending = None;
                self.permit = None;
                self.kill = Arc::new(());
            }
            Decision::Scene(name, allow) => {
                ensure!(unique(s, &name), "OBS scene changed");
                ensure!(
                    self.pending.is_none() && self.permit.is_none(),
                    "Cancel the output permission first"
                );
                if allow {
                    ensure!(self.scenes.len() < 64, "Allow at most 64 program scenes");
                    self.scenes.insert(name);
                } else {
                    self.scenes.remove(&name);
                    self.kill = Arc::new(());
                }
            }
            Decision::Arm(change) => {
                ensure!(
                    self.last.is_none() && self.pending.is_none() && self.permit.is_none(),
                    "Wait for OBS or cancel the existing request"
                );
                ensure!(
                    action(change).is_some() && change.allowed(s) && unique(s, &s.scene),
                    "Wait for the current OBS program and output status"
                );
                self.pending = Some(Approval {
                    change,
                    scene: s.scene.clone(),
                    air_revision: s.air_revision,
                    expires: now + CONFIRM,
                });
            }
            Decision::Confirm(change) => {
                let mut armed = self.pending.take().context("OBS approval expired")?;
                ensure!(
                    armed.change == change && armed.valid(s, now),
                    "OBS approval changed"
                );
                armed.expires = now + VALID;
                self.permit = Some(armed);
            }
        }
        Ok(())
    }
    pub fn authorize(
        &mut self,
        req: ApiRequest,
        key: &Arc<()>,
        s: &State,
        now: Instant,
    ) -> Result<Ticket> {
        ensure!(self.bound(key, s), "Local OBS permission required");
        let mut expires = now + QUEUE;
        match &req.0 {
            Request::Scene(id) => {
                ensure!(
                    self.pending.is_none() && self.permit.is_none(),
                    "An output operation is armed"
                );
                ensure!(
                    self.scenes.contains(id) && unique(s, id),
                    "Scene not allowed"
                );
            }
            Request::Output(change) => {
                let permit = self
                    .permit
                    .as_ref()
                    .context("Missing one-time OBS permission")?;
                ensure!(
                    permit.change == *change && permit.valid(s, now),
                    "Output permission expired or OBS status changed"
                );
                expires = expires.min(permit.expires);
                self.permit = None;
            }
        }
        self.last = Some(now);
        Ok(Ticket {
            session: self.session.clone(),
            grant: Arc::downgrade(&self.kill),
            catalog: s.catalog,
            expires,
            request: req.0,
            program: s.scene.clone(),
            air_revision: s.air_revision,
        })
    }
    fn summary(&self, key: &Arc<()>, s: &State, now: Instant) -> V {
        if !self.bound(key, s) {
            return json!({"scenes":[],"output":null});
        }
        let output = self
            .permit
            .as_ref()
            .filter(|p| p.valid(s, now))
            .and_then(|p| action(p.change));
        let scenes = if self.pending.is_some() || self.permit.is_some() {
            vec![]
        } else {
            self.scenes
                .iter()
                .filter(|id| unique(s, id))
                .collect::<Vec<_>>()
        };
        json!({"scenes":scenes,"output":output})
    }
}

impl Desk {
    pub(crate) fn guard_obs_permissions(&mut self) -> bool {
        let visible = self.page == "OBS";
        self.obs.permission(visible && !self.locked);
        let enabled = self.api_running() && !self.locked && self.page != "Edit";
        self.obs.remote.maintain(
            enabled.then_some(&self.api.obs_session),
            self.obs.state.as_ref(),
            visible && self.obs.tab == super::Tab::Access,
            Instant::now(),
        )
    }

    pub(crate) fn api_obs_permissions(&self) -> V {
        if self.api_running()
            && !self.locked
            && self.page != "Edit"
            && let Some(state) = self.obs.state.as_ref()
        {
            return self
                .obs
                .remote
                .summary(&self.api.obs_session, state, Instant::now());
        }
        json!({"scenes":[],"output":null})
    }

    pub(crate) fn api_obs_request(&mut self, req: ApiRequest) -> Result<()> {
        self.guard_obs_permissions();
        ensure!(
            self.api_running() && !self.locked && self.page != "Edit",
            "OBS controls unavailable"
        );
        let obs = &mut self.obs;
        let client = obs.client.as_ref().context("Connect to OBS locally")?;
        let state = obs.state.as_ref().context("Waiting for OBS")?;
        ensure!(
            obs.confirmation.0.is_none(),
            "Operator confirming a local action"
        );
        let ticket = obs
            .remote
            .authorize(req, &self.api.obs_session, state, Instant::now())?;
        client.send_api(ticket)
    }
}

#[cfg(test)]
#[path = "access_tests.rs"]
mod tests;
