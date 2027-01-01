//! Explicitly reviewed commands for one local API session. A Functions pin,
//! an audience button and a controller permission are independent grants.
use super::{Deck, Desk, Op, Plan, Project, Target, entries, model};
use crate::{V, json, string};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::Context;
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

const MAX_ALLOWED: usize = 32;
const SPACING: Duration = Duration::from_millis(40);

#[derive(Debug, PartialEq)]
pub(crate) enum Request {
    Run(String),
    Name(String),
    Toggle(String, Option<bool>),
}

fn plain(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 160
        && value.trim() == value
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
fn valid_id(id: &str) -> bool {
    plain(id) && id.len() <= 128 && !id.contains(['/', '\\'])
}
impl Request {
    pub(crate) fn parse(data: &V) -> Result<Self> {
        let fields = data.as_object().context("Expected a named action")?;
        let id = || {
            data["id"]
                .as_str()
                .filter(|s| valid_id(s))
                .map(str::to_owned)
                .context("Invalid action ID")
        };
        match string(&data["action"]) {
            "run_action" if fields.len() == 2 => Ok(Self::Run(id()?)),
            "name_run_action" if fields.len() == 2 => {
                let name = data["value"]
                    .as_str()
                    .filter(|v| plain(v))
                    .context("Expected a literal action name")?;
                Ok(Self::Name(name.into()))
            }
            "toggle_action"
                if fields
                    .keys()
                    .all(|key| matches!(key.as_str(), "action" | "id" | "value")) =>
            {
                let enabled = data
                    .get("value")
                    .map(|v| v.as_bool().context("Expected a boolean value"))
                    .transpose()?;
                Ok(Self::Toggle(id()?, enabled))
            }
            _ => bail!("Use an action ID or one exact action name"),
        }
    }
    pub(crate) fn resolve(self, p: &Project) -> Result<Self> {
        let Self::Name(name) = self else {
            return Ok(self);
        };
        let table = entries(p).as_object().context("No project actions")?;
        // Include unapproved and disabled rows when checking ambiguity.
        ensure!(table.len() <= model::MAX_ACTIONS, "Choose an action by ID");
        let mut hits = table.iter().filter(|(_, row)| {
            let title = string(&row["name"]);
            title.len() <= 256 && title.trim().eq_ignore_ascii_case(&name)
        });
        let (id, _) = hits.next().context("Action name unavailable")?;
        ensure!(
            valid_id(id) && hits.next().is_none(),
            "Choose an action by ID"
        );
        Ok(Self::Run(id.clone()))
    }
}

/// Controller runs use the API's existing constrained variable writer. Avoid
/// executing part of a sequence with a known unsupported variable operation.
fn variable_request(data: &V) -> Result<V> {
    let fields = data.as_object().context("Invalid variable")?;
    ensure!(
        fields.keys().all(|k| matches!(
            k.as_str(),
            "id" | "name" | "index" | "variableAction" | "key" | "value"
        )) && ["id", "name", "index"]
            .iter()
            .filter(|k| fields.contains_key(**k))
            .count()
            == 1
            && data.get("key").is_none_or(|v| matches!(
                v.as_str(),
                Some("increment" | "decrement" | "value" | "number" | "text" | "reset" | "enabled")
            ))
            && data
                .get("variableAction")
                .is_none_or(|v| matches!(v.as_str(), Some("increment" | "decrement")))
            && !string(&data["value"]).contains(['{', '}']),
        "Only simple local number and text variable actions can be approved"
    );
    let mut request = data.clone();
    request["action"] = json!("change_variable");
    Ok(request)
}

struct Grant {
    plan: Arc<Plan>,
    since: Instant,
    enabled: bool,
}
#[derive(Default)]
pub(super) struct Access {
    session: u64,
    allowed: BTreeMap<String, Grant>,
    pub(super) running: Option<String>,
    last: Option<Instant>,
}

impl Access {
    pub(super) fn count(&self) -> usize {
        self.allowed.len()
    }
    pub(super) fn enabled(&self, id: &str) -> Option<bool> {
        self.allowed.get(id).map(|grant| grant.enabled)
    }
    fn allow(&mut self, plan: Arc<Plan>, session: u64, now: Instant) -> Result<()> {
        let Target::Button(key) = &plan.target else {
            bail!("Choose a named project action")
        };
        ensure!(
            valid_id(key) && plain(&plan.name),
            "Use a short, plain action ID and name"
        );
        ensure!(
            self.allowed.is_empty() || self.session == session,
            "API session changed"
        );
        ensure!(
            self.allowed.len() < MAX_ALLOWED || self.allowed.contains_key(key),
            "Revoke an API action first"
        );
        for step in &plan.steps {
            if let Op::Variable(data) = &step.op {
                variable_request(data)?;
            }
        }
        self.session = session;
        self.allowed.insert(
            key.clone(),
            Grant {
                plan,
                since: now,
                enabled: true,
            },
        );
        Ok(())
    }
    fn grant(
        &mut self,
        id: &str,
        session: u64,
        queued: Option<Instant>,
        now: Instant,
    ) -> Result<&mut Grant> {
        ensure!(self.session == session, "Controller session changed");
        let grant = self
            .allowed
            .get_mut(id)
            .context("Review and allow this action in Actions")?;
        ensure!(
            queued.is_some_and(|t| t >= grant.since && t <= now),
            "Request predates the latest permission"
        );
        Ok(grant)
    }
    fn ready(&self, now: Instant) -> bool {
        self.last
            .is_none_or(|last| now.saturating_duration_since(last) >= SPACING)
    }
}

impl Deck {
    pub(super) fn grant_controller(&mut self, session: u64) -> Result<()> {
        let plan = self.review.as_ref().context("Review the steps first")?;
        ensure!(
            self.running.is_none(),
            "Wait for the current action to finish"
        );
        self.controller
            .allow(plan.clone(), session, Instant::now())?;
        self.notice = format!("API allowed • {}", plan.name);
        self.review = None;
        Ok(())
    }
    pub(super) fn revoke_controller(&mut self, key: &str) {
        if self.controller.running.as_deref() == Some(key) {
            self.interrupt();
        }
        self.controller.allowed.remove(key);
        self.notice = "Controller access revoked for this action".into();
    }
    pub(super) fn stop_controller(&mut self) {
        if self.controller.running.is_some() {
            self.interrupt();
        }
        self.controller = Access::default();
    }
}

impl Desk {
    fn action_session(&self) -> bool {
        self.api_running() && self.macros.controller.session == self.api_generation()
    }
    fn action_view(&self) -> bool {
        matches!(self.page, "Show" | "Actions" | "Action history" | "API")
            && !self.locked
            && self.timeline.project_api_idle()
            && !self.welcome.active()
    }
    pub(super) fn guard_controller(&mut self) {
        if self.macros.controller.count() == 0 {
            return;
        }
        if !self.action_session() {
            self.macros.stop_controller();
        } else if self.macros.controller.running.is_some() && !self.action_view() {
            self.macros.interrupt();
        }
    }
    pub(super) fn run_macro_variable(&mut self, data: &V) -> Result<()> {
        if self.macros.controller.running.is_some() {
            self.change_local_variable(&variable_request(data)?)
        } else {
            self.trigger_variable(data)
        }
    }
    pub(crate) fn api_action_flags(&self, mut rows: V) -> V {
        let grants = &self.macros.controller;
        let valid = grants.count() != 0
            && self.action_session()
            && self.macros.current(self.project())
            && !self.locked;
        let ready = valid
            && self.action_view()
            && self.macros.running.is_none()
            && self.macros.review.is_none()
            && grants.ready(Instant::now());
        for row in rows.as_array_mut().into_iter().flatten() {
            let id = string(&row["id"]);
            let enabled = grants.enabled(id).filter(|_| valid);
            let running = valid && grants.running.as_deref() == Some(id);
            row["apiApproved"] = json!(enabled.is_some());
            row["apiEnabled"] = json!(enabled == Some(true));
            row["apiRunning"] = json!(running);
            row["canRun"] = json!(ready && enabled == Some(true));
        }
        rows
    }
    pub(crate) fn api_macro(
        &mut self,
        request: Request,
        queued: Option<Instant>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.macro_guard();
        ensure!(
            self.action_session() && self.macros.current(self.project()) && self.action_view(),
            "Allow project actions from the operator desk"
        );
        let session = self.api_generation();
        let now = Instant::now();
        match request.resolve(self.project())? {
            Request::Run(key) => {
                ensure!(
                    self.macros.running.is_none()
                        && self.macros.review.is_none()
                        && self.macros.controller.ready(now),
                    "Finish the current action or review first"
                );
                let grant = self.macros.controller.grant(&key, session, queued, now)?;
                ensure!(grant.enabled, "Action disabled for controllers");
                let plan = grant.plan.clone();
                self.begin_macro(plan, crate::action_history::Source::ApiSequence, cx)?;
                self.macros.controller.running = Some(key);
                self.macros.controller.last = Some(now);
                self.macros.notice = "Started by API controller".into();
            }
            Request::Toggle(key, value) => {
                let grant = self.macros.controller.grant(&key, session, queued, now)?;
                let enable = value.unwrap_or(!grant.enabled);
                if grant.enabled != enable {
                    grant.enabled = enable;
                    grant.since = now;
                }
                if !enable && self.macros.controller.running.as_ref() == Some(&key) {
                    self.macros.interrupt();
                }
                self.macros.notice = if enable {
                    "Controller action enabled"
                } else {
                    "Controller action disabled"
                }
                .into();
            }
            Request::Name(_) => unreachable!("name resolved"),
        }
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(actions: V) -> Project {
        let mut p = Project::empty();
        p.interchange_data = Some(Arc::new(
            json!({"manifest":{"project":{"id":"p"},"actions":actions}}),
        ));
        p
    }
    fn plan(p: &Project, id: &str) -> Arc<Plan> {
        Arc::new(Plan::compile(p, Target::Button(id.to_owned())).unwrap())
    }
    #[test]
    fn literal_origin_and_one_selector_only() {
        for bad in [
            json!({"action":"run_action","id":""}),
            json!({"action":"run_action","id":"../a"}),
            json!({"action":"run_action","id":"a","actionValues":{"clear_all":{}}}),
            json!({"action":"run_action","id":"a","value":"alternate"}),
            json!({"action":"run_action","id":"a".repeat(129)}),
            json!({"action":"run_action","id":"a","name":"name"}),
            json!({"action":"run_action","id":"\u{202e}bad"}),
            json!({"action":"name_run_action","value":" White "}),
            json!({"action":"name_run_action","value":"one\ntwo"}),
            json!({"action":"name_run_action","id":"a"}),
            json!({"action":"toggle_action","id":"a","value":"false"}),
            json!({"action":"toggle_action","id":"a","enabled":false}),
            json!({"action":"toggle_action","id":"a","value":null}),
            json!({"action":"toggle_action","id":0}),
            json!({"action":"emit_action","id":"a"}),
        ] {
            assert!(Request::parse(&bad).is_err(), "{bad}");
        }
        for desired in [Some(false), Some(true), None] {
            let mut obj = json!({"action":"toggle_action","id":"a"});
            if let Some(v) = desired {
                obj["value"] = json!(v);
            }
            assert_eq!(
                Request::parse(&obj).unwrap(),
                Request::Toggle("a".into(), desired)
            );
        }
    }
    #[test]
    fn literal_names_never_fuzzy_match_or_skip_unapproved_duplicates() {
        let p = fixture(json!({
            "a":{"name":"Clear"},
            "b":{"name":"CLEAR","enabled":false},
            "c":{"name":"Show lyrics"}
        }));
        for name in ["clear", "Sho", "lyrics", "show lyri", "{show_name}"] {
            assert!(Request::Name(name.into()).resolve(&p).is_err());
        }
        assert_eq!(
            Request::Name("show LYRICS".into()).resolve(&p).unwrap(),
            Request::Run("c".into())
        );
    }
    #[test]
    fn review_authorizes_the_exact_root_only_for_fresh_requests() {
        let p = fixture(json!({
            "root":{"name":"Run next","triggers":["run_action"],"actionValues":{"run_action":{"id":"inner"}}},
            "inner":{"name":"Next","triggers":["next_slide"]}
        }));
        let mut state = Access::default();
        let t = Instant::now();
        let approved = t + Duration::from_secs(1);
        let now = approved + Duration::from_secs(1);
        state.allow(plan(&p, "root"), 42, approved).unwrap();
        assert!(state.grant("inner", 42, Some(now), now).is_err());
        assert!(state.grant("root", 41, Some(now), now).is_err());
        assert!(state.grant("root", 42, None, now).is_err());
        assert!(state.grant("root", 42, Some(t), now).is_err());
        assert!(
            state
                .grant("root", 42, Some(now + Duration::from_millis(1)), now)
                .is_err()
        );
        assert!(state.grant("root", 42, Some(now), now).unwrap().enabled);
        state.last = Some(now);
        assert!(!state.ready(now));
        assert!(state.ready(now + SPACING));
    }
    #[test]
    fn controller_variable_actions_reject_dynamic_and_external_extensions() {
        let request = json!({"name":"Score","key":"increment","value":"2"});
        let mut approved = request.clone();
        approved["action"] = json!("change_variable");
        assert_eq!(variable_request(&request).unwrap(), approved);
        for data in [
            json!({"id":"x","key":"text","value":"{show_name}"}),
            json!({"id":"x","key":"expression","value":"1+2"}),
            json!({"id":"x","key":"randomize"}),
            json!({"id":"x","key":"increment","name":"Other"}),
            json!({"id":"x","key":"increment","url":"https://example.invalid"}),
        ] {
            assert!(variable_request(&data).is_err());
        }
    }
    #[test]
    fn grants_are_bounded_and_overlay_replacement_invalidates_review() {
        let mut rows = json!({});
        for i in 0..=MAX_ALLOWED {
            rows[i.to_string()] = json!({"name":format!("Action {i}"),"triggers":["next_slide"]});
        }
        let mut p = fixture(rows);
        let mut access = Access::default();
        for i in 0..=MAX_ALLOWED {
            let result = access.allow(plan(&p, &i.to_string()), 3, Instant::now());
            assert_eq!(result.is_ok(), i < MAX_ALLOWED);
        }
        let card = crate::overlays::Card::message("Ready").unwrap();
        p.overlays.push(card);
        let snapshot = super::super::Revision::new(&p);
        assert!(snapshot.matches(&p));
        p.overlays[0] = crate::overlays::Card::message("Changed").unwrap();
        assert!(!snapshot.matches(&p));
    }
}
