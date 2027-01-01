use super::*;
use crate::{Cmd, Project, Screen, Selection, Show, json};
use std::{fs, time::Instant};

fn song(name: &str) -> Show {
    let mut s = Show::new(name, &[("Verse", "First line"), ("Chorus", "Second line")]);
    s.data["meta"] = json!({"author":"Smith, Ann","title":"Test","CCLI":1234,
        "publisher":"=2+7","year":"2024","artist":"Jo \"JJ\"","copyright":"https://secret.example/x",
        "script":"ignore","notes":"secret stage note","key":"C"});
    s
}
fn entry(i: i64) -> Arc<Entry> {
    Arc::new(Entry::from_fields("Sample", &json!({"author":"Ada"}), i).unwrap())
}

#[test]
fn only_painted_visible_text_counts_and_late_or_duplicate_tickets_do_nothing() {
    let a = song("One");
    let b = song("Two");
    let mut p = Panel::default();
    let mut scene = Screen::default();
    assert!(p.ticket(&a, 0).is_none());
    p.switch(true);
    let t = p.ticket(&a, 0).unwrap();
    scene.take(&a, 0);
    scene.change = None;
    assert!(t.visible(&scene, 640.));
    assert!(!t.visible(&scene, 0.));
    scene.hide_text = true;
    assert!(!t.visible(&scene, 640.));
    scene.hide_text = false;
    let mut masked = scene.clone();
    let cue = Arc::make_mut(masked.current.as_mut().unwrap());
    Arc::make_mut(&mut cue.layers)[0].bounds[0] = 2300.;
    assert!(!t.visible(&masked, 640.));
    assert!(p.presented(&t, 1));
    assert!(!p.presented(&t, 2));
    let next = p.ticket(&a, 1).unwrap();
    assert!(!next.visible(&scene, 640.));
    assert!(!p.presented(&next, 3));
    let stale = p.ticket(&a, 0).unwrap();
    let other = p.ticket(&b, 0).unwrap();
    assert!(p.presented(&other, 4));
    assert!(!p.presented(&stale, 5));
    let repeat = p.ticket(&a, 1).unwrap();
    assert!(p.presented(&repeat, 6));
    let before_pause = p.ticket(&b, 1).unwrap();
    p.switch(false);
    p.switch(true);
    assert!(!p.presented(&before_pause, 7));
    assert_eq!(
        p.log.all.iter().map(|e| e.time).collect::<Vec<_>>(),
        [1, 4, 6]
    );
    let same = p.ticket(&a, 0).unwrap();
    assert!(p.presented(&same, 8));
    let mut private = a.clone();
    private.data["private"] = json!(true);
    assert!(p.ticket(&private, 0).is_none());
    let mut verse = song("Passage");
    verse.data["origin"] = json!("scripture");
    assert!(p.ticket(&verse, 0).is_none());
    let mut hidden = song("Notes");
    hidden.data["slides"][&hidden.cues[0].id]["items"][0]["private"] = json!(true);
    assert!(p.ticket(&hidden, 0).is_none());
}

#[test]
fn metadata_allowlist_and_csv_guard_exclude_paths_notes_and_formula_execution() {
    let mut row = Entry::from_show(&song("A, \"B\"")).unwrap();
    row.time = 1_710_000_000_000;
    let row = Arc::new(row);
    let set = [row.clone(), row];
    let json = String::from_utf8(Format::Json.bytes(&set).unwrap()).unwrap();
    for x in ["First line", "secret", "https://", "notes", "script"] {
        assert!(!json.contains(x));
    }
    let v: V = serde_json::from_str(&json).unwrap();
    assert_eq!(v["all"][0]["metadata"]["CCLI"], "1234");
    let csv = String::from_utf8(Format::Csv.bytes(&set).unwrap()).unwrap();
    assert!(csv.contains("\"A, \"\"B\"\"\""));
    assert!(csv.contains("\"'=2+7\""));
    assert!(csv.contains("\"Smith, Ann\""));
    let totals = String::from_utf8(Format::Totals.bytes(&set).unwrap()).unwrap();
    assert_eq!(totals.lines().count(), 2);
    assert!(totals.lines().nth(1).unwrap().starts_with("2,"));
    assert!(Entry::from_show(&song("C:\\private\\Song.show")).is_none());
}

#[test]
fn reports_filter_local_days_and_import_freeshow_history_without_overwrites() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("history.json");
    fs::write(
        &path,
        serde_json::to_vec(&json!({"all":[
        {"name":"Morning","time":1_710_000_000_000_i64,"metadata":{"CCLI":77,"private":"never"}},
        {"name":"Night","time":1_710_800_000_000_i64,"metadata":{"author":"Jo"}}]}))
        .unwrap(),
    )
    .unwrap();
    let records = report::import(&path).unwrap();
    let day = records[1].local_time().format("%F").to_string();
    let f = Filter::parse("jo", &day, &day).unwrap();
    assert_eq!(f.select(&records), [records[1].clone()]);
    assert_eq!(
        Filter::parse("77", "", "").unwrap().select(&records).len(),
        1
    );
    assert!(Filter::parse("", "2024-02-30", "").is_err());
    assert!(Filter::parse("", "2025-01-01", "2024-12-31").is_err());
    let mut h = History::default();
    assert_eq!(h.merge(&records).unwrap(), 2);
    assert_eq!(h.merge(&records).unwrap(), 0);
    let items = f.select(&records);
    let original = fs::read(&path).unwrap();
    assert!(Format::Json.export(&items, path.clone()).is_err());
    assert_eq!(fs::read(path).unwrap(), original);
    let export = d.path().join("report.json");
    Format::Json.export(&items, export.clone()).unwrap();
    assert_eq!(report::import(&export).unwrap(), [records[1].clone()]);
}

#[test]
fn rolling_limit_archival_recovery_and_newest_snapshot_survive_shutdown() {
    let mut h = History::default();
    h.add(entry(1));
    h.archive_all().unwrap();
    h.add(entry(2));
    h.restore().unwrap();
    assert_eq!(h.all, [entry(1), entry(2)]);
    for i in 3..=3002 {
        h.add(entry(i));
    }
    assert_eq!(h.archive.len(), LIMIT);
    assert_eq!(h.archive.front().unwrap().time, 3);
    assert_eq!(h.all.front().unwrap().time, 1503);
    assert_eq!(h.all.back().unwrap().time, 3002);
    assert!(h.archive_all().is_err() && h.restore().is_err());
    let d = tempfile::tempdir().unwrap();
    let (initial, w) = Writer::open(d.path()).unwrap();
    assert!(initial.all.is_empty());
    assert!(Writer::open(d.path()).is_err());
    w.send(Arc::new(h.clone()));
    h.add(entry(3003));
    w.send(Arc::new(h.clone()));
    drop(w);
    let (newest, w) = Writer::open(d.path()).unwrap();
    assert_eq!(*newest, h);
    drop(w);
    let path = d.path().join("usage/history.json");
    fs::write(&path, b"{not json").unwrap();
    assert!(Writer::open(d.path()).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"{not json");
}

#[test]
fn permission_is_specific_to_one_api_session_and_rehearsal_revokes_it() {
    for value in [V::Null, json!(0), json!("off"), json!({"value":"true"})] {
        assert!(parse_toggle(&json!({"action":"toggle_log_song_usage","value":value})).is_err());
    }
    assert!(parse_toggle(&json!({"action":"toggle_log_song_usage","path":"file"})).is_err());
    assert_eq!(
        parse_toggle(&json!({"action":"toggle_log_song_usage"})).unwrap(),
        None
    );
    assert_eq!(
        parse_toggle(&json!({"action":"toggle_log_song_usage","value":"false"})).unwrap(),
        Some(false)
    );
    let dir = tempfile::tempdir().unwrap();
    let mut p = Panel::default();
    let (_, w) = Writer::open(dir.path()).unwrap();
    p.writer = Some(w);
    assert!(p.accept_api(3, Some(true)).is_err());
    p.permission = Some(3);
    p.accept_api(3, None).unwrap();
    assert!(p.enabled);
    assert!(p.accept_api(4, None).is_err());
    p.accept_api(3, Some(false)).unwrap();
    assert!(!p.enabled);
    p.permission = None;
    assert!(p.accept_api(3, Some(true)).is_err());
}

pub(super) struct Probe {
    selection: Selection,
    screen: Screen,
    page: &'static str,
    drawer: &'static str,
    start: Instant,
}

impl Desk {
    pub(crate) fn usage_ready(&self, step: usize) -> bool {
        if self
            .usage
            .probe
            .as_ref()
            .is_some_and(|p| p.start.elapsed().as_secs() > 20)
        {
            return true;
        }
        if self.usage.loading {
            return false;
        }
        let expected = match step {
            3 => 1,
            5 => 2,
            6 => 3,
            _ => 0,
        };
        self.usage.log.all.len() >= expected
    }
    pub(crate) fn exercise_usage(&mut self, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        match step {
            0 => {
                assert!(!self.locked && !self.usage.enabled);
                self.usage.probe = Some(Box::new(Probe {
                    selection: self.selection.clone(),
                    screen: std::mem::take(&mut self.screen),
                    page: self.page,
                    drawer: self.drawer,
                    start: Instant::now(),
                }));
                self.selection = Selection {
                    project: Project {
                        shows: vec![Arc::new(song("Morning")), Arc::new(song("Evening"))],
                        ..Project::empty()
                    },
                    show: 0,
                    cue: 0,
                };
                self.changed(w, cx);
                self.handle(Cmd::Page("Usage"), w, cx);
            }
            1 => {
                assert!(self.usage.writer.is_some(), "{}", self.usage.error);
                assert!(
                    self.api_request(
                        &json!({"action":"toggle_log_song_usage","value":true}),
                        w,
                        cx
                    )
                    .is_err()
                );
                self.handle(Cmd::Usage(Action::Toggle), w, cx);
                assert!(self.usage.enabled, "{}", self.status);
                self.handle(Cmd::Page("Show"), w, cx);
                self.handle(Cmd::Take(0), w, cx);
                assert!(self.screen.usage.is_none());
                self.handle(Cmd::ToggleOutput(true), w, cx);
                self.handle(Cmd::Take(0), w, cx);
                assert!(self.screen.usage.is_none());
            }
            2 => {
                self.handle(Cmd::ToggleOutput(true), w, cx);
                self.handle(Cmd::ToggleOutput(false), w, cx);
                assert!(self.outputs[0].is_some(), "{}", self.status);
                self.handle(Cmd::Take(0), w, cx);
                assert!(self.screen.usage.is_some());
            }
            3 => {
                assert_eq!(self.usage.log.all.len(), 1);
                self.handle(Cmd::Take(1), w, cx);
                self.handle(Cmd::Select(1), w, cx);
            }
            4 => {
                assert_eq!(self.usage.log.all.len(), 1);
                self.handle(Cmd::Take(0), w, cx);
            }
            5 => {
                assert_eq!(self.usage.log.all.len(), 2);
                self.handle(Cmd::Select(0), w, cx);
                self.handle(Cmd::Take(0), w, cx);
            }
            6 => {
                assert_eq!(self.usage.log.all.len(), 3);
                self.handle(Cmd::Usage(Action::Rehearsal), w, cx);
                self.handle(Cmd::Select(1), w, cx);
                self.handle(Cmd::Take(1), w, cx);
            }
            7 => {
                assert_eq!(self.usage.log.all.len(), 3);
                self.handle(Cmd::Page("Usage"), w, cx);
                for a in [
                    Action::Archive,
                    Action::Archive,
                    Action::ArchiveView,
                    Action::Restore,
                    Action::Restore,
                ] {
                    self.handle(Cmd::Usage(a), w, cx);
                }
                assert_eq!(self.usage.log.all.len(), 3, "{}", self.status);
                assert!(self.usage.log.archive.is_empty());
                self.usage.flush().unwrap();
            }
            8 => {
                self.handle(Cmd::ToggleOutput(false), w, cx);
                let prior = *self.usage.probe.take().unwrap();
                self.selection = prior.selection;
                self.screen = prior.screen;
                self.page = prior.page;
                self.drawer = prior.drawer;
                self.changed(w, cx);
                self.sync(cx);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn excessive_small_json_nodes_and_linked_storage_are_rejected_before_loading() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("many.json");
    fs::write(&file, format!("[{}0]", "0,".repeat(100_000))).unwrap();
    assert!(storage::read(&file).is_err());
    let quoted = serde_json::to_vec(&json!({"text":"[,\"".repeat(100_000)})).unwrap();
    fs::write(&file, &quoted).unwrap();
    assert_eq!(storage::read(&file).unwrap(), quoted);
    #[cfg(unix)]
    {
        let folder = dir.path().join("usage");
        fs::create_dir(&folder).unwrap();
        let link = folder.join("history.json");
        std::os::unix::fs::symlink(dir.path().join("absent"), &link).unwrap();
        assert!(Writer::open(dir.path()).is_err());
        assert!(link.symlink_metadata().unwrap().is_symlink());
    }
}
