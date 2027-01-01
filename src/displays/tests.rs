use super::model::*;
use crate::Screen;

fn monitor(name: &str, x: i32) -> Device {
    Device {
        key: name.to_owned(),
        bounds: [x, 0, 1920, 1080],
    }
}
#[test]
fn defaults_are_windowed_locally_and_use_an_external_audience() {
    let config = Config::default();
    let operator = monitor("operator", 0);
    let only = vec![operator.clone()];
    for i in 0..2 {
        let b = config.resolve(i, &only, Some("operator"), &[]).unwrap();
        assert_eq!(b.key, "operator");
        assert!(!b.fullscreen);
    }
    let connected = vec![operator, monitor("projector", -1920)];
    let audience = config
        .resolve(0, &connected, Some("operator"), &[])
        .unwrap();
    assert_eq!(audience.key, "projector");
    assert!(audience.fullscreen);
    let stage = config
        .resolve(
            STAGE,
            &connected,
            Some("operator"),
            &[State::Open(audience)],
        )
        .unwrap();
    assert_eq!(stage.key, "operator");
    assert!(!stage.fullscreen);
}
#[test]
fn explicit_stage_assignment_is_reserved_and_extra_audience_uses_free_display() {
    let devices = [
        monitor("operator", 0),
        monitor("stage", 1920),
        monitor("screen", -1920),
        monitor("lobby", -3840),
    ];
    let mut config = Config::default();
    config.0.push(Profile::default());
    config.0[STAGE].placement.monitor = Some("stage".into());
    let mut states = vec![State::Closed; 3];
    let audience = config
        .resolve(0, &devices, Some("operator"), &states)
        .unwrap();
    assert_eq!(audience.key, "screen");
    states[0] = State::Open(audience);
    let stage = config
        .resolve(STAGE, &devices, Some("operator"), &states)
        .unwrap();
    assert_eq!(stage.key, "stage");
    assert!(stage.fullscreen);
    states[STAGE] = State::Open(stage);
    let extra = config
        .resolve(2, &devices, Some("operator"), &states)
        .unwrap();
    assert_eq!(extra.key, "lobby");
    config.0[2].placement.monitor = Some("stage".into());
    assert!(
        config
            .resolve(2, &devices, Some("operator"), &states)
            .is_err()
    );
    config.0[STAGE].placement.monitor = Some("absent".into());
    assert!(
        config
            .resolve(STAGE, &devices, Some("operator"), &states)
            .is_err()
    );
}
#[test]
fn reconnect_follows_identity_and_a_user_close_is_final() {
    let config = Config::default();
    let devices = [monitor("operator", 0), monitor("projector", -1920)];
    let target = config.resolve(0, &devices, Some("operator"), &[]).unwrap();
    let active = State::Open(target.clone());
    let waiting = active.reconcile(&devices[..1], false);
    assert_eq!(waiting, State::Suspended(target));
    let unrelated = [monitor("other", -1920), monitor("operator", 0)];
    assert_eq!(waiting.reconcile(&unrelated, false), waiting);
    let reordered = [monitor("projector", 1920), monitor("operator", 0)];
    assert_eq!(waiting.reconcile(&reordered, false), active);
    assert_eq!(active.reconcile(&devices, false), State::Closed);
    assert_eq!(State::Closed.reconcile(&reordered, false), State::Closed);
}
#[test]
fn window_sizes_use_display_coordinates_and_fit_negative_origins() {
    assert_eq!(
        window_rect([-1920, -1080, 1920, 1080], [800, 450], 0),
        [-1360, -765, 800, 450]
    );
    assert_eq!(
        window_rect([1920, 0, 1280, 720], [1920, 1080], 2),
        [1920, 0, 1280, 720]
    );
    assert_eq!(
        window_rect([0, 0, 1920, 1080], [800, 450], 2),
        [584, 339, 800, 450]
    );
}
#[test]
fn per_output_masks_cannot_change_or_reveal_other_outputs() {
    let mut master = Screen::default();
    master.timer = Some(std::time::Instant::now());
    master.overlay = "Announcement".into();
    master.strokes = std::sync::Arc::new(vec![crate::drawing::Stroke::default()]);
    let mut hidden = Hidden::default();
    for layer in Layer::ALL {
        hidden.toggle(layer);
    }
    let filtered = hidden.apply(&master);
    assert!(filtered.hide_bg && filtered.hide_text);
    assert!(filtered.timer.is_none() && filtered.overlay.is_empty() && filtered.strokes.is_empty());
    assert!(
        master.timer.is_some() && master.overlay == "Announcement" && master.strokes.len() == 1
    );
    assert!(!master.hide_text && !master.hide_bg);
    master.hide_text = true;
    let unchanged = Hidden::default().apply(&master);
    assert!(unchanged.hide_text && !unchanged.hide_bg);
}
#[test]
fn persists_profiles_by_identity_and_rejects_invalid_replacements() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("displays.json");
    let devices = [monitor("operator", 0), monitor("projector", 1920)];
    let mut c = Config::load(&p, Some(1), &devices).unwrap();
    assert_eq!(c.0[0].placement.monitor.as_deref(), Some("projector"));
    c.0.push(Profile::default());
    c.0[2].placement.mode = Mode::Windowed;
    c.0[2].placement.size = [917, 422];
    c.0[2].hidden.media = true;
    c.save(&p).unwrap();
    let original = c.clone();
    c.0[2].placement.size = [0, 0];
    assert!(c.save(&p).is_err());
    assert_eq!(Config::load(&p, None, &[]).unwrap(), original);
    std::fs::write(&p, "[]").unwrap();
    assert!(Config::load(&p, None, &[]).is_err());
}
impl crate::Desk {
    pub fn exercise_displays(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use super::Action::*;
        use crate::Cmd::{Outputs, Page};
        assert!(crate::operator::DATA.get().is_some());
        match step {
            0 => {
                self.handle(Page("Settings"), w, cx);
                self.handle(Outputs(Add), w, cx);
                assert_eq!(self.outputs.len(), 3, "{}", self.status);
                self.handle(Outputs(Preset(0, [640, 360])), w, cx);
                self.handle(Outputs(Preset(2, [800, 450])), w, cx);
                self.handle(Outputs(Layer(2, super::model::Layer::Text)), w, cx);
                self.handle(Outputs(Layer(2, super::model::Layer::Media)), w, cx);
                self.handle(Outputs(AddStage), w, cx);
                self.handle(Outputs(All(true)), w, cx);
                assert!(self.outputs[3].is_none());
            }
            1 => {
                assert!(
                    self.outputs[0].is_some()
                        && self.outputs[1].is_none()
                        && self.outputs[2].is_some(),
                    "{}",
                    self.status
                );
                let primary = self.outputs[0].unwrap().read(cx).unwrap();
                let extra = self.outputs[2].unwrap().read(cx).unwrap();
                assert!(!extra.stage && extra.scene.hide_bg && extra.scene.hide_text);
                assert_eq!(primary.scene.hide_text, self.screen.hide_text);
                let [width, height] = &self.displays.inputs[2];
                width.update(cx, |f, cx| f.set_value("720", w, cx));
                height.update(cx, |f, cx| f.set_value("405", w, cx));
                self.handle(Outputs(Custom(2)), w, cx);
                let old = self.outputs[2].unwrap().window_id();
                self.handle(Outputs(Apply(2)), w, cx);
                assert_ne!(self.outputs[2].unwrap().window_id(), old, "{}", self.status);
                self.handle(Outputs(ResetLayers(2)), w, cx);
            }
            2 => {
                let loaded = Config::load(&super::path(), None, &[]).unwrap();
                assert_eq!(loaded.0[2].placement.size, [720, 405]);
                assert_eq!(loaded.0[2].hidden, Hidden::default());
                let extra = self.outputs[2].unwrap().read(cx).unwrap();
                assert_eq!(extra.scene.hide_text, self.screen.hide_text);
                use serde_json::json;
                let rows = self.api_outputs();
                assert_eq!(rows[0]["id"], "audience");
                assert_eq!(rows[1]["id"], "stage");
                let extra = &rows[2]["id"];
                self.api_request(
                    &json!({"action":"change_output_style","styleId":"classic","outputId":extra}),
                    w,
                    cx,
                )
                .unwrap();
                assert_eq!(
                    self.displays.style(2).unwrap().resolution,
                    Some([1024, 768])
                );
                assert_eq!(self.displays.style(0).unwrap(), loaded.0[0].style);
                self.handle(
                    crate::Cmd::AudienceStyle(crate::styles::Action::Edit(2)),
                    w,
                    cx,
                );
                let original = std::fs::read(super::path()).unwrap();
                for command in [
                    json!({"action":"change_output_style","styleId":"key"}),
                    json!({"action":"change_output_style","styleId":"key","outputId":"stage"}),
                    json!({"action":"change_stage_output_layout","stageLayoutId":"default","outputId":extra}),
                    json!({"action":"change_stage_output_layout","stageLayoutId":crate::show::id()}),
                ] {
                    assert!(self.api_request(&command, w, cx).is_err());
                    assert_eq!(std::fs::read(super::path()).unwrap(), original);
                    assert_eq!(self.displays.style(0).unwrap(), loaded.0[0].style);
                }
                self.handle(
                    crate::Cmd::AudienceStyle(crate::styles::Action::Close),
                    w,
                    cx,
                );
                self.api_request(
                    &json!({"action":"change_output_style","styleId":"key"}),
                    w,
                    cx,
                )
                .unwrap();
                for i in [0, 2] {
                    assert_eq!(
                        self.outputs[i].unwrap().read(cx).unwrap().styles.style().bg,
                        Some(0x00ff00)
                    );
                }
                self.api_request(&json!({"action":"change_output_style"}), w, cx)
                    .unwrap();
                self.api_request(
                    &json!({"action":"change_stage_output_layout","stageLayoutId":"default"}),
                    w,
                    cx,
                )
                .unwrap();
                for i in [1, 3] {
                    assert_eq!(self.api_outputs()[i]["stageLayoutId"], "default");
                }
                self.api_request(&json!({"action":"change_stage_output_layout","stageLayoutId":"follow","outputId":"stage"}),w,cx).unwrap();
                assert_eq!(self.api_outputs()[3]["stageLayoutId"], "default");
                assert_eq!(self.api_outputs()[1]["stageLayoutId"], "follow");
                self.api_request(
                    &json!({"action":"toggle_output","id":rows[3]["id"],"value":true}),
                    w,
                    cx,
                )
                .unwrap();
                self.handle(Outputs(All(false)), w, cx);
                assert!(self.outputs[3].is_some());
                self.handle(Outputs(Remove(2)), w, cx);
            }
            3 => {
                self.handle(Outputs(Confirm(2)), w, cx);
                assert_eq!(self.outputs.len(), 3);
                assert!(self.displays.is_stage(2));
                assert!(self.outputs[2].unwrap().read(cx).unwrap().stage);
                self.handle(Outputs(Stages(false)), w, cx);
                self.handle(Outputs(Remove(2)), w, cx);
                self.handle(Outputs(Confirm(2)), w, cx);
                assert!(self.outputs.iter().all(Option::is_none));
                assert_eq!(self.outputs.len(), 2);
                self.handle(Page("Show"), w, cx);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn independent_stages_reserve_all_explicit_monitors_and_reconnect_by_identity() {
    use crate::stage::Target;
    let mut config = Config::default();
    let devices = [
        monitor("operator", 0),
        monitor("band", 1920),
        monitor("speaker", 3840),
        monitor("audience", -1920),
    ];
    config.0[STAGE].placement.monitor = Some("band".into());
    config.0.push(Profile {
        stage: Some(Target::Builtin),
        ..Default::default()
    });
    config.0.push(Profile::default());
    assert_eq!(config.title(2), "Stage 2");
    assert_eq!(config.title(3), "Audience 2");
    assert_eq!(
        config
            .resolve(2, &devices, Some("operator"), &[])
            .unwrap()
            .key,
        "operator"
    );
    config.0[2].placement.monitor = Some("speaker".into());
    let audience = config.resolve(0, &devices, Some("operator"), &[]).unwrap();
    assert_eq!(audience.key, "audience");
    let speaker = config.resolve(2, &devices, Some("operator"), &[]).unwrap();
    assert_eq!(speaker.key, "speaker");
    let disconnected = State::Open(speaker.clone()).reconcile(&devices[..2], false);
    assert!(matches!(disconnected, State::Suspended(_)));
    assert_eq!(
        disconnected.reconcile(&devices, false),
        State::Open(speaker)
    );
}

#[test]
fn stage_assignments_are_persistent_and_cannot_steal_audience_bindings() {
    use crate::stage::Target;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("displays.json");
    let mut c = Config::default();
    let target = Target::Saved(crate::show::id());
    c.0.push(Profile {
        stage: Some(target.clone()),
        ..Default::default()
    });
    c.save(&path).unwrap();
    assert_eq!(
        Config::load(&path, None, &[]).unwrap().target(2),
        Some(&target)
    );
    c.0[2].scene_id = Some("gpui:scene".into());
    assert!(c.save(&path).is_err());
    c.0[2].scene_id = None;
    c.0[2].stage = Some(Target::Saved("not a key".into()));
    assert!(c.save(&path).is_err());
    c.0[2].stage = None;
    c.0[0].stage = Some(Target::Follow);
    assert!(c.save(&path).is_err());
    assert_eq!(
        Config::load(&path, None, &[]).unwrap().target(2),
        Some(&target)
    );
}
