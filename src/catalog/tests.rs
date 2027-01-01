use super::{Book, Filter, export};
use crate::{Project, Show, show::save_json};
use serde_json::{Value as V, json};
use std::{fs, path::Path, sync::Arc};

fn sample(path: &Path) {
    fs::create_dir_all(path.join("Shows")).unwrap();
    let mut s = Show::new(
        "Sunday welcome",
        &[("First", "Start here {$host_name}"), ("Next", "Second")],
    );
    s.key = "title".into();
    s.data["category"] = json!("news");
    s.data["meta"]["author"] = json!("François");
    s.data["quickAccess"] = json!({"tags":["team"]});
    s.data["settings"]["template"] = json!("heading");
    s.order()[0]["overlays"] = json!(["logo"]);
    s.order()[0]["actions"] =
        json!({"slideActions":[{"actionValues":{"run_action":{"id":"switch"}}}]});
    fs::write(path.join("Shows/A.show"), s.export().unwrap()).unwrap();
    s.key = "private".into();
    s.data["name"] = json!("Unpublished");
    s.data["private"] = json!(true);
    s.data["locked"] = json!(true);
    fs::write(path.join("Shows/B.show"), s.export().unwrap()).unwrap();
    let cfg = path.join("Config");
    save_json(&cfg.join("settings_synced.json"),&json!({
        "categories":{"news":{"name":"Announcements","icon":"notice"},"song":{"name":"category.song"}},
        "variables":{"host":{"name":"Host name","text":"Kai"},"unused":{"name":"Private","text":"not selected"}},
        "actions":{"switch":{"name":"Light cue","tags":["bright"]}},
        "globalTags":{"team":{"name":"Hosts"}},
        "actionTags":{"bright":{"name":"Bright"}},
        "privateSettings":{"never":"included"}
    })).unwrap();
    save_json(&cfg.join("projects.json"),&json!({
        "folders":{"year":{"parent":"/","name":"2027"},"month":{"parent":"year","name":"March"}},
        "projects":{
            "event":{"name":"Sunday service","parent":"month","created":1,"notes":"At 10",
                "sourcePath":"C:/old.project","timeline":{"custom":42},
                "shows":[{"id":"open","name":"Opening","type":"section"},{"type":"show","id":"title"},{"type":"show","id":"title"}]},
            "deleted":{"deleted":true,"shows":[]},
            "broken":{"name":"Unresolved","shows":[{"type":"show","id":"unknown"}]}
        }
    })).unwrap();
    save_json(&cfg.join("overlays.json"),&json!({
        "logo":{"name":"Logo","items":[{"type":"clock","style":"width:100px;height:70px;","clock":{"type":"analog"}}]},
        "secret":{"name":"Private","items":[]}
    })).unwrap();
    save_json(
        &cfg.join("templates.json"),
        &json!({"heading":{"name":"Panel","items":[]}}),
    )
    .unwrap();
}
#[test]
fn migration_indexes_real_freeshow_metadata_and_keeps_originals_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("FreeShow");
    let root = tmp.path().join("catalog");
    sample(&source);
    let original = fs::read(source.join("Shows/A.show")).unwrap();
    let mut b = Book::scan(&root, &source).unwrap();
    assert_eq!(b.entries.len(), 2);
    assert_eq!(b.plans.len(), 2);
    assert_eq!(b.category("song"), "Song");
    assert_eq!(b.category("news"), "Announcements");
    let mut filter = Filter {
        query: "FRANÇOIS start".into(),
        ..Default::default()
    };
    assert_eq!(filter.results(&b), [0]);
    filter.query = "FRANÇOIS #HOSTS start".into();
    assert_eq!(filter.results(&b), [0]);
    filter.history = true;
    assert_eq!(filter.results(&b), [0, 1]);
    filter.category = Some("song".into());
    assert!(filter.results(&b).is_empty());
    let mut s = b.load(0).unwrap();
    s.data["name"] = json!("New title");
    b.store(Some(0), s).unwrap();
    let locked = b.load(1).unwrap();
    assert!(b.store(Some(1), locked).is_err());
    assert_eq!(fs::read(source.join("Shows/A.show")).unwrap(), original);
    let reopened = Book::read(&Book::list(&root).unwrap()[0].0).unwrap();
    assert_eq!(reopened.load(0).unwrap().name(), "New title");
    assert!(reopened.entries[0].search.contains("#hosts"));
    assert!(reopened.references().unwrap()["privateSettings"].is_null());
    let filter = Filter {
        service: true,
        query: "Sunday 2027 March".into(),
        ..Default::default()
    };
    assert_eq!(filter.results(&reopened).len(), 1);
}

#[test]
fn saved_service_rebuilds_order_and_copies_only_referenced_dependencies() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("FreeShow");
    sample(&source);
    let b = Book::scan(&tmp.path().join("catalog"), &source.join("Shows")).unwrap();
    let i = b.plans.iter().position(|p| p.key == "event").unwrap();
    let selection = b.prepare(true, i).unwrap();
    let p = &selection.project;
    assert_eq!(p.name, "Sunday service");
    assert_eq!(p.agenda, "At 10");
    assert_eq!(p.section(0), Some("Opening"));
    assert_eq!(p.shows.len(), 2);
    assert_eq!(p.overlays.len(), 1);
    assert_eq!(p.overlays[0].name(), "Logo");
    let doc: V = serde_json::from_slice(&p.interchange().unwrap()).unwrap();
    assert_eq!(doc["project"]["id"], "event");
    assert!(doc["project"]["sourcePath"].is_null());
    assert_eq!(doc["parentFolder"], "March");
    assert_eq!(doc["project"]["timeline"]["custom"], 42);
    assert_eq!(doc["project"]["shows"][2]["id"], "title");
    assert_eq!(doc["variables"]["host"]["text"], "Kai");
    assert_eq!(doc["tags"]["show"]["team"]["name"], "Hosts");
    assert_eq!(doc["tags"]["action"]["bright"]["name"], "Bright");
    assert_eq!(doc["actions"]["switch"]["name"], "Light cue");
    assert_eq!(doc["templates"]["heading"]["name"], "Panel");
    assert!(doc["variables"]["unused"].is_null() && doc["overlays"]["secret"].is_null());
    let missing = b.plans.iter().position(|p| p.key == "broken").unwrap();
    assert!(b.prepare(true, missing).is_err());
}

#[test]
fn adding_shows_is_explicit_independent_and_conflicts_do_not_overwrite() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("FreeShow");
    sample(&source);
    let mut b = Book::scan(&tmp.path().join("catalog"), &source).unwrap();
    let current = Project::empty();
    let selection = b.prepare(false, 0).unwrap();
    let one = selection.append(&current).unwrap();
    let two = selection.append(&one).unwrap();
    assert_eq!(current.shows.len(), 1);
    assert_eq!(two.shows.len(), 3);
    assert_ne!(two.shows[1].key, two.shows[2].key);
    assert_eq!(two.overlays.len(), 1);
    let mut conflicting = two.clone();
    Arc::make_mut(conflicting.interchange_data.as_mut().unwrap())["manifest"]["variables"]["host"]
        ["text"] = json!("Another");
    assert!(selection.append(&conflicting).is_err());
    b.copy_show(&two, 1).unwrap();
    let saved = b.prepare(false, b.entries.len() - 1).unwrap();
    assert_eq!(saved.project.overlays.len(), 1);
    assert_ne!(saved.show().key, one.shows[1].key);
    let original = source.join("Shows/A.show");
    let bytes = fs::read(&original).unwrap();
    assert!(export(&selection, &original, false).is_err());
    assert_eq!(fs::read(&original).unwrap(), bytes);
    let out = tmp.path().join("copy.project");
    export(&selection, &out, true).unwrap();
    assert_eq!(Project::from_export(&out).unwrap().overlays.len(), 1);
}
#[test]
fn malformed_duplicates_symlinks_and_paths_never_publish_partial_indexes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("dest");
    let source = tmp.path().join("FreeShow");
    sample(&source);
    let shows = source.join("Shows");
    fs::copy(shows.join("A.show"), shows.join("C.show")).unwrap();
    fs::write(shows.join("D.show"), "broken").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(shows.join("A.show"), shows.join("Z.show")).unwrap();
    let b = Book::scan(&root, &source).unwrap();
    assert_eq!(b.entries.len(), 2);
    assert_eq!(b.skipped, 2);
    let mut bad = serde_json::to_value(&b).unwrap();
    bad["entries"][0]["file"] = json!("../../alien");
    save_json(&b.dir.join("index.json"), &bad).unwrap();
    assert!(Book::read(&b.dir).is_err());
    fs::write(source.join("Config/projects.json"), "[]").unwrap();
    assert!(Book::scan(&root, &source).is_err());
    assert_eq!(Book::list(&root).unwrap().len(), 1);
}

#[test]
fn moved_media_relinks_by_exact_subpath_and_never_follows_links() {
    use super::store::relocated;
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("FreeShow");
    let path = dir.join("Media/Art/title.jpg");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"fixture").unwrap();
    assert_eq!(
        relocated(&dir, r"D:\Archive\FreeShow\Media\Art\title.jpg").unwrap(),
        path
    );
    assert_eq!(relocated(&dir, "Media/Art/title.jpg").unwrap(), path);
    for invalid in [
        r"\\server\FreeShow\Media\Art\title.jpg",
        "Media/Art/../../title.jpg",
        "Media/title.jpg",
        "https://host/FreeShow/Media/Art/title.jpg",
    ] {
        assert!(relocated(&dir, invalid).is_none());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&path, dir.join("Media/shortcut.jpg")).unwrap();
        assert!(relocated(&dir, "Media/shortcut.jpg").is_none());
    }
}

#[test]
fn new_managed_library_can_capture_current_show_and_preserve_user_category() {
    let temp = tempfile::tempdir().unwrap();
    let mut b = Book::create(temp.path(), "Sunday").unwrap();
    b.copy_show(&Project::empty(), 0).unwrap();
    let key = b.new_category("Announcements").unwrap();
    assert_eq!(b.new_category("announcements").unwrap(), key);
    let mut copy = b.load(0).unwrap();
    copy.data["category"] = json!(key);
    b.store(Some(0), copy).unwrap();
    let reopened = Book::read(&b.dir).unwrap();
    assert_eq!(
        reopened.category(&reopened.entries[0].category),
        "Announcements"
    );
    assert!(reopened.prepare(false, 0).is_ok());
}

#[allow(dead_code)]
impl crate::Desk {
    pub(crate) fn catalog_ready(&self) -> bool {
        !self.catalog.busy
    }
    pub(crate) fn exercise_catalog(
        &mut self,
        step: usize,
        w: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use super::Action;
        use crate::Cmd::{Catalog, Page};
        match step {
            0 => self.handle(Page("Library"), w, cx),
            1 => {
                let source = crate::home().join("fixtures/FreeShow");
                sample(&source);
                self.catalog_migrate(source, w, cx);
            }
            2 => {
                let b = self.catalog.book.as_ref().unwrap();
                assert_eq!(b.entries.len(), 2);
                assert_eq!(b.plans.len(), 2);
                self.handle(Catalog(Action::Preview(0)), w, cx);
            }
            3 => {
                let page = self.catalog.preview.as_ref().unwrap();
                assert_eq!(page.1.show().name(), "Sunday welcome");
                self.catalog
                    .name
                    .as_ref()
                    .unwrap()
                    .update(cx, |f, cx| f.set_value("Welcome team", w, cx));
                self.handle(Catalog(Action::Rename), w, cx);
            }
            4 => {
                assert_eq!(
                    self.catalog.book.as_ref().unwrap().entries[0].title,
                    "Welcome team"
                );
                self.handle(Catalog(Action::Preview(0)), w, cx);
            }
            5 => {
                let count = self.project().shows.len();
                self.handle(Catalog(Action::Add(true)), w, cx);
                assert_eq!(self.project().shows.len(), count + 1, "{}", self.status);
                assert_eq!(self.show().name(), "Welcome team");
                assert_eq!(self.page, "Edit");
                let original =
                    Show::load(&crate::home().join("fixtures/FreeShow/Shows/A.show")).unwrap();
                assert_eq!(original.name(), "Sunday welcome");
                self.handle(Page("Show"), w, cx);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn archive_is_an_atomic_index_change_and_keeps_service_occurrences_and_original_files() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("FreeShow");
    sample(&source);
    let mut b = Book::scan(&tmp.path().join("catalog"), &source).unwrap();
    b.store(None, Show::new("Later", &[("One", "Evening")]))
        .unwrap();
    let plan = b.plans.iter().position(|p| p.key == "event").unwrap();
    let original = fs::read(source.join("Shows/A.show")).unwrap();
    let refs = fs::read(b.dir.join("references.json")).unwrap();
    let copy = b.load(0).unwrap().export().unwrap();
    let index = || fs::read(b.dir.join("index.json")).unwrap();
    let before = index();
    b.check_remote_archive(0, true).unwrap();
    assert!(b.check_remote_archive(1, true).is_err());
    for set in [
        vec![],
        vec![0, 1],
        vec![2, 0, 2],
        vec![0, 999],
        vec![0; 1001],
    ] {
        assert!(b.stage_archive(&set, true).is_err());
        assert_eq!(index(), before);
    }
    let (_, cancelled) = b.stage_archive(&[2, 0], true).unwrap();
    assert_eq!(index(), before);
    assert!(b.stage_archive(&[2], true).is_err());
    drop(cancelled);
    assert_eq!(index(), before);
    let (archived, write) = b.stage_archive(&[2, 0], true).unwrap();
    write.publish().unwrap();
    assert!(Filter::default().results(&archived).is_empty());
    assert!(!archived.entries[1].archived);
    assert_eq!(archived.prepare(true, plan).unwrap().project.shows.len(), 2);
    assert_eq!(fs::read(b.dir.join("references.json")).unwrap(), refs);
    assert_eq!(fs::read(source.join("Shows/A.show")).unwrap(), original);
    assert_eq!(archived.load(0).unwrap().export().unwrap(), copy);
    let newer = index();
    assert_ne!(newer, before);
    assert!(b.stage_archive(&[0], true).is_err());
    assert!(b.check_remote_archive(0, true).is_err());
    let mut stale = b.clone();
    stale.entries[0].favorite = true;
    assert!(stale.persist().is_err());
    assert!(stale.store(None, Show::new("Lost update", &[])).is_err());
    assert_eq!(index(), newer);
    let fresh = Book::read(&b.dir).unwrap();
    fresh.check_remote_archive(0, false).unwrap();
    let (restored, write) = fresh.stage_archive(&[0, 2], false).unwrap();
    write.publish().unwrap();
    assert_eq!(Filter::default().results(&restored), [0, 2]);
    assert_eq!(restored.load(0).unwrap().export().unwrap(), copy);
}

#[test]
fn archive_review_checks_visible_identity_protection_and_actual_show_file() {
    let root = tempfile::tempdir().unwrap();
    let mut b = Book::create(root.path(), "Local").unwrap();
    b.store(None, Show::new("Named", &[])).unwrap();
    let path = fs::read_dir(&b.dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|ext| ext == "show"))
        .unwrap();
    let mut s = b.load(0).unwrap();
    b.check_remote_archive(0, true).unwrap();
    for key in ["private", "locked"] {
        s.data[key] = json!(true);
        fs::write(&path, s.export().unwrap()).unwrap();
        assert!(b.check_remote_archive(0, true).is_err());
        s.data[key] = json!(false);
    }
    s.data["name"] = json!("Different");
    fs::write(&path, s.export().unwrap()).unwrap();
    assert!(b.check_remote_archive(0, true).is_err());
    s.data["name"] = json!("Named");
    s.key = "replaced".into();
    fs::write(&path, s.export().unwrap()).unwrap();
    assert!(b.check_remote_archive(0, true).is_err());
    assert!(!Book::read(&b.dir).unwrap().entries[0].archived);
}
