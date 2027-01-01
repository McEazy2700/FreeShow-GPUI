use super::{
    Action, Sheet,
    model::{Plan, offline},
    reconcile::compare,
    sync::read_plan,
};
use crate::{Cmd, Desk, Project, Show, V, json};
use gpui::{Context, Window};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn example(updated: bool) -> V {
    let item = |id: &str, kind: &str, title: &str, length: usize| json!({"type":"Item","id":id,"attributes":{"item_type":kind,"title":title,"length":length,"description":"private note"}});
    let data = if updated {
        vec![
            item("50", "header", "Opening", 0),
            item("12", "item", "Readings", 70),
            item("11", "song", "Hymn", 105),
            item("13", "media", "Announcements", 90),
        ]
    } else {
        vec![
            item("50", "header", "Welcome", 0),
            item("11", "song", "Hymn", 100),
            item("12", "item", "Reading", 60),
        ]
    };
    json!({"service_type":{"id":"45","attributes":{"name":"Morning"}},
        "plan":{"type":"Plan","id":"123","attributes":{"title":if updated{"Sunday"}else{"Saturday"},"sort_date":if updated{"2027-02-28"}else{"2027-02-27"}}},
        "data":data})
}
fn decode(doc: V) -> Plan {
    let Sheet::Preview(p) = offline(&serde_json::to_vec(&doc).unwrap()).unwrap() else {
        panic!()
    };
    p
}
fn service() -> Project {
    let mut initial = Project::empty();
    initial.shows = vec![Arc::new(Show::new("Hymn", &[("Verse", "Local text")]))];
    decode(example(false)).build(&initial, true).unwrap()
}
fn data(p: &mut Project) -> &mut V {
    Arc::make_mut(p.interchange_data.as_mut().unwrap())
}

#[test]
fn linked_update_reorders_by_id_and_preserves_show_keys_sections_actions_and_media() {
    let mut p = service();
    p.agenda = "Rehearsal notes".into();
    p.audio.push("local.wav".into());
    let hymn = p.shows[0].clone();
    let entry = p.shows[1].key.clone();
    data(&mut p)["entries"][&entry]["entry"]["played"] = json!(true);
    data(&mut p)["manifest"]["actions"] = json!({"a":{"triggers":["wait"]}});
    let mut next = compare(p.clone(), &decode(example(true))).unwrap();
    assert!(next.report.conflicts.is_empty());
    let merged = next.project.take().unwrap();
    assert_eq!(merged.shows.len(), 3);
    assert_eq!(merged.name, "Morning • Sunday");
    assert_eq!(merged.date, "2027-02-28");
    assert_eq!(merged.agenda, p.agenda);
    assert_eq!(merged.audio, p.audio);
    assert_eq!(merged.section(0), Some("Opening"));
    assert_eq!(merged.shows[0].name(), "Readings");
    assert_eq!(merged.shows[0].key, entry);
    assert!(Arc::ptr_eq(&merged.shows[1], &hymn));
    assert_eq!(merged.shows[1].cues[0].text, "Local text");
    assert!(merged.shows[2].cues[0].text.is_empty());
    let json = merged.interchange_data.as_ref().unwrap();
    assert_eq!(json["entries"][&entry]["entry"]["played"], true);
    assert_eq!(json["entries"][&hymn.key]["entry"]["scheduleLength"], 105);
    assert_eq!(json["manifest"]["actions"]["a"]["triggers"][0], "wait");
    assert_eq!(p.shows[1].name(), "Reading");
    assert_eq!(p.section(0), Some("Welcome"));
    let bytes = merged.interchange().unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("private note"));
    let doc: V = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(doc["project"]["shows"][0]["providerItemId"], "50");
    let reopened = Project::from_data(doc).unwrap();
    assert!(
        compare(reopened, &decode(example(true)))
            .unwrap()
            .project
            .is_none()
    );
}

#[test]
fn local_title_timing_section_and_order_override_simultaneous_changes() {
    let mut p = service();
    let hymn = p.shows[0].key.clone();
    let reading = p.shows[1].key.clone();
    data(&mut p)["entries"][&hymn]["entry"]["scheduleLength"] = json!(89);
    data(&mut p)["entries"][&hymn]["before"][0]["name"] = json!("Local section");
    Arc::make_mut(&mut p.shows[1]).data["name"] = json!("From the desk");
    p.name = "Our project".into();
    p.shows.insert(
        0,
        Arc::new(Show::new("Local opener", &[("Intro", "Original")])),
    );
    let merged = compare(p, &decode(example(true))).unwrap();
    assert!(merged.report.conflicts.len() >= 5);
    let p = merged.project.unwrap();
    assert_eq!(p.shows[0].name(), "Local opener");
    assert_eq!(p.shows[1].key, hymn);
    assert_eq!(p.shows[2].key, reading);
    assert_eq!(p.shows[2].name(), "From the desk");
    assert_eq!(p.section(1), Some("Local section"));
    assert_eq!(p.name, "Our project");
    assert_eq!(
        p.interchange_data.as_ref().unwrap()["entries"][&hymn]["entry"]["scheduleLength"],
        89
    );
}

#[test]
fn removals_on_either_side_never_destroy_or_recreate_local_content() {
    let mut p = service();
    let reading = p.shows.pop().unwrap();
    data(&mut p)["entries"]
        .as_object_mut()
        .unwrap()
        .remove(&reading.key);
    let mut remote = example(true);
    remote["data"].as_array_mut().unwrap().remove(2);
    let result = compare(p, &decode(remote.clone())).unwrap();
    assert!(
        result
            .report
            .conflicts
            .iter()
            .any(|s| s.contains("local removal"))
    );
    assert!(
        result
            .report
            .conflicts
            .iter()
            .any(|s| s.contains("Removed from plan"))
    );
    let installed = result.project.unwrap();
    assert_eq!(installed.shows.len(), 2);
    assert_eq!(installed.shows[0].cues[0].text, "Local text");
    assert_eq!(installed.shows[1].name(), "Announcements");
    assert!(
        compare(installed, &decode(remote))
            .unwrap()
            .project
            .is_none()
    );
}

#[test]
fn locked_ambiguous_malformed_or_mismatched_links_cannot_be_installed() {
    let original = service();
    let next = decode(example(true));
    for flag in ["locked", "readOnly", "gpuiProtected", "sectionsLocked"] {
        let mut p = original.clone();
        data(&mut p)["manifest"]["project"][flag] = json!(true);
        assert!(compare(p, &next).is_err());
    }
    let key = original.shows[1].key.clone();
    for (field, value) in [
        ("gpuiPlanItem", json!("11")),
        ("locked", json!(true)),
        ("providerItemId", json!("bad")),
    ] {
        let mut p = original.clone();
        data(&mut p)["entries"][&key]["entry"][field] = value;
        assert!(compare(p, &next).is_err());
    }
    let mut p = original.clone();
    data(&mut p)["manifest"]["project"]["gpuiServices"]["snapshot"] = V::Null;
    assert!(compare(p, &next).is_err());
    for path in ["/plan/id", "/service_type/id"] {
        let mut doc = example(true);
        *doc.pointer_mut(path).unwrap() = json!("876");
        assert!(compare(original.clone(), &decode(doc)).is_err());
    }
    let mut doc = example(true);
    doc["data"][1]["attributes"]["item_type"] = json!("song");
    assert!(compare(original, &decode(doc)).is_err());
}

#[test]
fn local_refresh_rejects_changed_plan_identity_and_unapproved_paths() {
    use super::sync::Source;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("service.json");
    std::fs::write(&file, serde_json::to_vec(&example(false)).unwrap()).unwrap();
    let Sheet::Preview(p) = read_plan(&file).unwrap() else {
        panic!()
    };
    let mut doc = example(true);
    doc["plan"]["id"] = json!("777");
    std::fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(
        Source::Offline(file.clone())
            .refresh(p, &false.into())
            .is_err()
    );
    assert!(read_plan(std::path::Path::new("//example.invalid/plan.json")).is_err());
    #[cfg(unix)]
    {
        let link = dir.path().join("plan-link.json");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(read_plan(&link).is_err());
    }
}

impl Desk {
    pub(crate) fn service_test_ready(&self) -> bool {
        self.services.as_ref().is_some_and(|p| !p.busy)
    }
    pub(crate) fn exercise_services(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        assert!(crate::operator::DATA.get().is_some());
        let request = json!({"action":"sync_content_provider"});
        let call = |d: &mut Self, v: &V, w: &mut Window, cx: &mut Context<Self>| {
            d.macro_test_request(v, Instant::now(), w, cx)
        };
        match step {
            0 => {
                assert!(!self.locked);
                let saved = self.selection.clone();
                self.selection.project = service();
                self.selection.show = 0;
                self.selection.cue = 0;
                // As with a real import, rebuild the editor, slide grid and
                // project rows before the next GPUI presentation.
                self.changed(w, cx);
                assert!(self.order.rows.iter().all(|row| match row {
                    crate::sections::Row::Show(i) => *i < self.project().shows.len(),
                    crate::sections::Row::Section { index, .. } =>
                        *index < self.project().shows.len(),
                }));
                self.macro_test_api(true, w, cx);
                self.handle(Cmd::Page("Services"), w, cx);
                let path = crate::home().join("local-service.json");
                std::fs::write(&path, serde_json::to_vec(&example(false)).unwrap()).unwrap();
                let p = self.services.as_mut().unwrap();
                p.sheet = Some(read_plan(&path).unwrap());
                p.sync.source(Some(path.clone()));
                p.sync.probe = Some(saved);
                assert!(call(self, &request, w, cx).is_err());
                self.services_action(Action::Allow(true), w, cx).unwrap();
                let old = Instant::now() - Duration::from_secs(1);
                assert!(self.macro_test_request(&request, old, w, cx).is_err());
                assert!(
                    call(
                        self,
                        &json!({"action":"sync_content_provider","plan":"123"}),
                        w,
                        cx
                    )
                    .is_err()
                );
                std::fs::write(path, serde_json::to_vec(&example(true)).unwrap()).unwrap();
                call(self, &request, w, cx).unwrap();
                assert!(call(self, &request, w, cx).is_err());
                assert_eq!(self.project().shows.len(), 2);
            }
            1 => {
                let state = call(self, &json!({"action":"get_content_provider_sync"}), w, cx)
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    state["data"]["review"],
                    true,
                    "{}",
                    self.services.as_ref().unwrap().error
                );
                assert_eq!(state["data"]["canSync"], false);
                assert!(!state.to_string().contains("Morning"));
                assert_eq!(self.project().shows.len(), 2);
                let ticket = self.services.as_ref().unwrap().sync.ticket;
                self.import_target.invalidate();
                assert!(self.services_action(Action::Apply(ticket), w, cx).is_err());
                self.services_action(Action::Dismiss, w, cx).unwrap();
                self.services_action(Action::Compare, w, cx).unwrap();
            }
            2 => {
                let p = self.services.as_mut().unwrap();
                let ticket = p.sync.ticket;
                let saved = p.sync.probe.take().unwrap();
                let shown = self.screen.current.clone();
                assert!(
                    self.services_action(Action::Apply(ticket - 1), w, cx)
                        .is_err()
                );
                self.services_action(Action::Apply(ticket), w, cx).unwrap();
                assert_eq!(self.project().shows.len(), 3);
                assert_eq!(self.selection.show, 1);
                assert_eq!(self.show().name(), "Hymn");
                assert_eq!(
                    self.screen.current.as_ref().map(Arc::as_ptr),
                    shown.as_ref().map(Arc::as_ptr)
                );
                assert!(self.services.is_none());
                assert!(call(self, &request, w, cx).is_err());
                self.handle(Cmd::Undo(false), w, cx);
                assert_eq!(self.project().shows.len(), 2);
                assert_eq!(self.project().section(0), Some("Welcome"));
                self.redo.clear();
                self.macro_test_api(false, w, cx);
                self.selection = saved;
                self.changed(w, cx);
                self.sync(cx);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn older_service_requires_a_complete_identity_match_to_establish_the_first_baseline() {
    let mut p = service();
    let key = p.shows[0].key.clone();
    data(&mut p)["manifest"]["project"]["gpuiServices"]
        .as_object_mut()
        .unwrap()
        .remove("snapshot");
    let section = &mut data(&mut p)["entries"][&key]["before"][0];
    section.as_object_mut().unwrap().remove("gpuiPlanItem");
    section.as_object_mut().unwrap().remove("providerItemId");
    section.as_object_mut().unwrap().remove("scheduleLength");
    assert!(compare(p.clone(), &decode(example(true))).is_err());
    let linked = compare(p.clone(), &decode(example(false)))
        .unwrap()
        .project
        .unwrap();
    assert!(Arc::ptr_eq(&linked.shows[0], &p.shows[0]));
    assert_eq!(linked.section(0), Some("Welcome"));
    let updated = compare(linked, &decode(example(true)))
        .unwrap()
        .project
        .unwrap();
    assert_eq!(updated.section(0), Some("Opening"));
    assert_eq!(updated.shows.len(), 3);
}
