use super::*;
use crate::{Cmd, Show};
use model::*;
fn blank(kind: Kind, name: &str) -> V {
    let mut v = kind.blank();
    v["name"] = json!(name);
    v
}

#[test]
fn variable_edits_round_trip_and_reject_stale_or_protected_changes() {
    let p = Project::empty();
    let mut v = blank(Kind::Number, "Goals");
    v["unknown"] = json!({"saved":true});
    let copy = replace(&p, "g", None, Some(v.clone()), false).unwrap();
    assert!(store(&p).is_null());
    assert_eq!(store(&copy)["g"], v);
    let doc: V = serde_json::from_slice(&copy.interchange().unwrap()).unwrap();
    assert_eq!(doc["variables"]["g"], v);
    let reloaded = Project::from_data(doc).unwrap();
    assert_eq!(store(&reloaded)["g"]["unknown"]["saved"], true);
    assert!(replace(&copy, "g", None, Some(v.clone()), false).is_err());
    assert!(replace(&copy, "g2", None, Some(blank(Kind::Text, "GOALS")), false).is_err());
    let mut lock = v.clone();
    lock["gpuiProtected"] = json!(true);
    let locked = replace(&copy, "g", Some(&v), Some(lock.clone()), false).unwrap();
    assert!(replace(&locked, "g", Some(&lock), None, false).is_err());
    assert!(replace(&locked, "g", Some(&lock), None, true).is_err());
    let mut unlock = lock.clone();
    unlock["gpuiProtected"] = json!(false);
    assert!(replace(&locked, "g", Some(&lock), Some(unlock), true).is_ok());
    let mut readonly = copy;
    Arc::make_mut(readonly.interchange_data.as_mut().unwrap())["manifest"]["project"]["variablesLocked"] =
        json!(true);
    assert!(replace(&readonly, "g", Some(&v), None, false).is_err());
}

#[test]
fn counters_are_decimal_bounded_and_math_never_executes_code() {
    let mut v = blank(Kind::Number, "Score");
    v["step"] = json!(0.1);
    v["maxValue"] = json!(0.3);
    v["default"] = json!(0.1);
    for _ in 0..20 {
        v = trigger::change(&v, &json!({"key":"increment"}), str::to_owned).unwrap();
    }
    assert_eq!(v["number"], 0.3);
    v = trigger::change(
        &v,
        &json!({"variableAction":"decrement","value":0.2}),
        str::to_owned,
    )
    .unwrap();
    assert_eq!(v["number"], 0.1);
    assert_eq!(
        trigger::expression("-(2 + 3.5) * 4 / 2 + 5 % 2").unwrap(),
        -10.
    );
    for s in [
        "alert(1)", "1/0", "1+", "100+NaN", "(3", ")", "1;2", "2**20", "0x01",
    ] {
        assert!(trigger::expression(s).is_err(), "{s}");
    }
    let input = arguments("Score | expression | {$score} + 0.2").unwrap();
    let resolved = trigger::change(&v, &input, |s| s.replace("{$score}", "0.1")).unwrap();
    assert_eq!(resolved["number"], 0.3);
    assert!(arguments("Score | shell | x").is_err());
}

#[test]
fn random_draws_select_only_unused_numbers_and_reset_cleanly() {
    let mut v = blank(Kind::Random, "Prize");
    v["sets"] = json!([{"name":"Red","minValue":3,"maxValue":1},{"name":"Blue","minValue":2,"maxValue":3},{"name":"Black","disabled":true}]);
    let mut seen = std::collections::BTreeSet::new();
    for left in (1..=5).rev() {
        draw(&mut v, |cap| {
            assert_eq!(cap, left);
            cap - 1
        })
        .unwrap();
        assert!(seen.insert((
            string(&v["setName"]).to_owned(),
            v["number"].as_i64().unwrap()
        )));
    }
    assert!(draw(&mut v, |_| panic!("must not re-roll")).is_err());
    v = trigger::change(&v, &json!({"key":"reset"}), str::to_owned).unwrap();
    assert_eq!(v["setLog"], json!([]));
    v["sets"] = json!([{"name":"Wide","minValue":0,"maxValue":1000000000}]);
    draw(&mut v, |n| n - 1).unwrap();
    assert_eq!(v["number"], 1000000000);
    v["sets"] = json!([{"name":"Wide","minValue":-1,"maxValue":1}]);
    v["setLog"] = json!([{"name":"Wide","number":0},{"name":"Wide","number":"-01"}]);
    draw(&mut v, |count| {
        assert_eq!(count, 1);
        0
    })
    .unwrap();
    assert_eq!(v["number"], 1);
}

#[test]
fn active_rows_can_change_individual_values_and_honor_indices() {
    let mut v = blank(Kind::Rows, "Team");
    v["textSets"] = json!([{"Name":"A"},{"Name":"B"}]);
    let next = json!({"key":"next"});
    for _ in 0..2 {
        v = trigger::change(&v, &next, str::to_owned).unwrap();
    }
    assert_eq!(v["activeTextSet"], 1);
    let data = json!({"key":"text_set","text_set":"Name","text_set_number":0,"value":"Zoë"});
    v = trigger::change(&v, &data, str::to_owned).unwrap();
    assert_eq!(v["textSets"][0]["Name"], "A");
    assert_eq!(v["textSets"][1]["Name"], "Zoë");
    assert!(trigger::change(&v, &json!({"key":"value","value":999}), str::to_owned).is_err());
}

#[test]
fn imported_links_render_as_native_text_and_keep_original_json() {
    let mut p = Project::empty();
    let mut s = Show::new("Live", &[("Intro", "")]);
    let id = s.cues[0].id.clone();
    let variable =
        json!({"type":"variable","variable":{"id":"counter-3"},"style":"font-size:61px;"});
    s.data["slides"][&id]["items"] = json!([variable]);
    s.compile().unwrap();
    let mut v = blank(Kind::Number, "Score");
    v["number"] = json!(15);
    p.shows[0] = Arc::new(s);
    p = replace(&p, "counter-3", None, Some(v), false).unwrap();
    let source = crate::dynamic::Source::new(&p, 0, 0, true).unwrap();
    let cue = source.resolve(0, chrono::Local::now(), None);
    assert_eq!(cue.text, "15");
    assert_eq!(cue.layers[0].size, 61.);
    assert_eq!(p.shows[0].data["slides"][&id]["items"][0], variable);
}

impl Desk {
    pub(crate) fn variables_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let saved = (
            self.selection.clone(),
            self.screen.clone(),
            self.drawer,
            self.undo.clone(),
            self.redo.clone(),
        );
        self.drawer = "";
        self.handle(Cmd::Drawer("Variables"), w, cx);
        self.variable_action(Action::New(Kind::Number), w, cx)
            .unwrap();
        let f = self.variables.form.as_ref().unwrap();
        let key = f.key.clone();
        f.name.update(cx, |f, cx| f.set_value("Test Points", w, cx));
        self.variable_action(Action::Save, w, cx).unwrap();
        let show = Arc::new(Show::new("Scores", &[("Live", "Score {$test_points}")]));
        self.selection.project.shows[0] = show.clone();
        self.selection.show = 0;
        self.selection.cue = 0;
        self.screen.take(&show, 0);
        self.refresh_values(true);
        assert_eq!(self.screen.current.as_ref().unwrap().text, "Score 0");
        self.handle(
            Cmd::Variable(Action::Trigger(key.clone(), "increment")),
            w,
            cx,
        );
        assert_eq!(self.screen.current.as_ref().unwrap().text, "Score 1");
        self.trigger_variable(&arguments("Test Points | expression | {$test_points} + 4").unwrap())
            .unwrap();
        assert_eq!(self.screen.current.as_ref().unwrap().text, "Score 5");
        self.variable_action(Action::Protect(key.clone()), w, cx)
            .unwrap();
        assert!(
            self.variable_action(Action::Trigger(key.clone(), "increment"), w, cx)
                .is_err()
        );
        self.variable_action(Action::Protect(key.clone()), w, cx)
            .unwrap();
        assert!(self.variables.confirm.is_some());
        self.variable_action(Action::Protect(key.clone()), w, cx)
            .unwrap();
        self.variable_action(Action::Delete(key.clone()), w, cx)
            .unwrap();
        assert!(store(self.project()).get(&key).is_some());
        self.variable_action(Action::Delete(key.clone()), w, cx)
            .unwrap();
        assert!(store(self.project()).get(&key).is_none());

        // The animation is a transient display value. A second draw is
        // blocked, the winning set stays hidden, and the undo stack only
        // records the committed draw.
        self.variable_action(Action::New(Kind::Random), w, cx)
            .unwrap();
        let f = self.variables.form.as_ref().unwrap();
        let ticket = f.key.clone();
        f.name.update(cx, |f, cx| f.set_value("Test Ticket", w, cx));
        for cell in &f.cells[1..3] {
            cell.update(cx, |f, cx| f.set_value("8", w, cx));
        }
        self.variable_action(Action::Change(Edit::Animate), w, cx)
            .unwrap();
        self.variable_action(Action::Change(Edit::Linear), w, cx)
            .unwrap();
        self.variable_action(Action::Save, w, cx).unwrap();
        let draw = Action::Trigger(ticket.clone(), "randomize");
        self.variable_action(draw.clone(), w, cx).unwrap();
        let history = self.undo.len();
        assert_eq!(store(self.project())[&ticket]["number"], 8);
        assert!(self.variables.drawing());
        let fields = "{$test_ticket}|{variable_set_test_ticket}|{$test_ticket_history}";
        assert_eq!(self.dynamic_text(fields), "0||");
        assert!(self.variable_action(draw, w, cx).is_err());
        assert!(self.variables.tick_at(
            &self.selection.project,
            std::time::Instant::now() + std::time::Duration::from_secs(4)
        ));
        assert_eq!(self.dynamic_text(fields), "8|Set 1|8");
        assert_eq!(self.undo.len(), history);
        (
            self.selection,
            self.screen,
            self.drawer,
            self.undo,
            self.redo,
        ) = saved;
        self.writer.enqueue(self.project());
        self.sync(cx);
    }
}
