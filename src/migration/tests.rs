use super::*;
use crate::{Show, show::save_json};
use async_zip::{Compression, ZipEntryBuilder, base::write::ZipFileWriter};
fn sample() -> Show {
    let mut s = Show::new("First day", &[("Start", "Welcome"), ("End", "Questions?")]);
    s.key = "first".into();
    s.data["category"] = json!("briefing");
    s.data["gpuiFavorite"] = json!(true);
    s
}
fn projects() -> V {
    json!({
        "folders":{"event":{"parent":"/","name":"Events"},"year":{"parent":"event","name":"2027"},"old":{"parent":"/","deleted":true}},
        "projects":{"one":{"name":"Morning team","parent":"year","notes":"Meet before doors open","shows":[
            {"type":"section","id":"opening","name":"Start"},{"id":"first","type":"show"},{"id":"first","type":"show"}]},
            "broken":{"name":"Missing item","parent":"missing","shows":[{"id":"missing"}]},
            "old":{"name":"Archived","parent":"event","archived":true,"shows":[]},
            "removed":{"deleted":true,"shows":[]}},
        "projectTemplates":{"intro":{"name":"Intro","shows":[]}}
    })
}
fn synced() -> V {
    json!({"categories":{"briefing":{"name":"Training"}},"groups":{"custom":{"name":"Registration"}},"timers":{"lunch":{"start":90}},"cloudSyncData":{"token":"not-for-catalog"}})
}
fn prefs() -> V {
    json!({"fullColors":true,"labelsDisabled":false,
        "special":{"autoLetterShortcut":true,"numberKeys":false,"nextItemOnLastSlide":"invalid","unrelated":"not-for-catalog"},
        "slidesOptions":{"columns":3,"mode":"grouped"},"resized":{"leftPanel":220,"rightPanel":9999},"language":"es","obsData":{"password":"not-for-catalog"}})
}
fn folder(p: &Path) {
    let cfg = p.join("Config");
    save_json(&cfg.join("projects.json"), &projects()).unwrap();
    save_json(&cfg.join("settings_synced.json"), &synced()).unwrap();
    save_json(&cfg.join("settings.json"), &prefs()).unwrap();
    save_json(
        &cfg.join("templates.json"),
        &json!({"one":{"name":"Template","items":[]}}),
    )
    .unwrap();
    save_json(
        &cfg.join("overlays.json"),
        &json!({"one":{"name":"Label","items":[]}}),
    )
    .unwrap();
    save_json(
        &cfg.join("stage.json"),
        &json!({"one":{"name":"Projector","items":{"clock":{"type":"clock"}}}}),
    )
    .unwrap();
    save_json(&cfg.join("themes.json"),&json!({"one":{"name":"Theme","colors":{"primary":"123456","secondary":"123456","text":"ffffff"}}})).unwrap();
    fs::create_dir_all(p.join("Shows/Events")).unwrap();
    fs::write(
        p.join("Shows/Events/Meeting.show"),
        sample().export().unwrap(),
    )
    .unwrap();
    fs::write(p.join("Shows/incomplete.show"), b"broken").unwrap();
}
fn backup(path: &Path, members: Vec<(&str, Vec<u8>)>) {
    futures::executor::block_on(async {
        let mut zip = ZipFileWriter::new(Vec::new());
        for (key, data) in members {
            zip.write_entry_whole(
                ZipEntryBuilder::new(key.to_owned().into(), Compression::Deflate),
                &data,
            )
            .await
            .unwrap();
        }
        fs::write(path, zip.close().await.unwrap()).unwrap();
    });
}
fn zip(path: &Path) {
    backup(
        path,
        vec![
            ("SHOWS/First day.show", sample().export().unwrap()),
            ("PROJECTS.json", serde_json::to_vec(&projects()).unwrap()),
            (
                "SYNCED_SETTINGS.json",
                serde_json::to_vec(&synced()).unwrap(),
            ),
            ("SETTINGS.json", serde_json::to_vec(&prefs()).unwrap()),
            ("ACCESS.json", b"not-for-catalog".to_vec()),
            ("DRIVE_API_KEY.json", b"not-for-catalog".to_vec()),
        ],
    );
}
#[test]
fn cancelling_preview_leaves_original_and_existing_catalog_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("FreeShow");
    folder(&source);
    let dest = tmp.path().join("catalog");
    let other = Book::create(&dest, "Previous").unwrap();
    let bytes = fs::read(source.join("Shows/Events/Meeting.show")).unwrap();
    let existing = fs::read(other.dir.join("index.json")).unwrap();
    let preview = Prepared::inspect(&dest, &source.join("Config")).unwrap();
    assert_eq!(preview.book.entries.len(), 1);
    assert_eq!(preview.book.skipped, 1);
    assert_eq!(Book::list(&dest).unwrap().len(), 1);
    drop(preview);
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 1);
    assert_eq!(
        fs::read(source.join("Shows/Events/Meeting.show")).unwrap(),
        bytes
    );
    assert_eq!(fs::read(other.dir.join("index.json")).unwrap(), existing);
}
#[test]
fn commit_uses_reviewed_snapshot_and_reopens_nested_services_with_dependencies() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("FreeShow");
    folder(&source);
    let dest = tmp.path().join("catalog");
    let preview = Prepared::inspect(&dest, &source).unwrap();
    fs::write(
        source.join("Shows/Events/Meeting.show"),
        b"changed by another operator",
    )
    .unwrap();
    let book = preview.publish(&dest, "Conference").unwrap();
    let b = Book::read(&book.dir).unwrap();
    let r = b.migration.as_ref().unwrap();
    assert_eq!(r.path(r.folder_of("one")), "Home  /  Events  /  2027");
    assert_eq!(r.folder_of("broken"), 0);
    assert_eq!(r.unavailable, 2);
    assert_eq!(r.assets.len(), 4);
    assert!(r.preserved.iter().any(|s| s.starts_with("groups")));
    assert_eq!(r.columns, Some(3));
    assert_eq!(r.language.as_deref(), Some("es"));
    assert_eq!(r.panes, json!({"left":220}));
    assert!(b.entries[0].favorite);
    let filter = super::super::Filter {
        service: true,
        folder: Some(r.folder_of("one")),
        ..Default::default()
    };
    let ids = filter.results(&b);
    assert_eq!(ids.len(), 1);
    let p = b.prepare(true, ids[0]).unwrap().project;
    assert_eq!(p.shows.len(), 2);
    assert_eq!(p.shows[0].name(), "First day");
    assert_eq!(p.section(0), Some("Start"));
    assert_eq!(p.agenda, "Meet before doors open");
}
#[test]
fn zip_backup_maps_portable_store_names_and_omits_credentials() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("full.zip");
    zip(&path);
    let dest = tmp.path().join("catalog");
    let p = Prepared::inspect(&dest, &path)
        .unwrap()
        .publish(&dest, "Full")
        .unwrap();
    assert_eq!(p.plans.len(), 3);
    assert_eq!(p.category("briefing"), "Training");
    assert_eq!(
        p.migration.as_ref().unwrap().mode,
        Some(crate::views::Mode::Grouped)
    );
    let mut view = crate::views::Preferences {
        next_item: true,
        number_keys: true,
        labels_disabled: true,
        ..Default::default()
    };
    let changes = &p.migration.as_ref().unwrap().general;
    assert!(!changes.summary().contains("Next project item"));
    changes.apply(&mut view);
    assert!(view.full_colors && view.auto_letter_shortcut && view.next_item);
    assert!(!view.number_keys && !view.labels_disabled);
    for item in fs::read_dir(&p.dir).unwrap() {
        assert!(
            !fs::read_to_string(item.unwrap().path())
                .unwrap()
                .contains("not-for-catalog")
        );
    }
}
#[test]
fn legacy_backups_use_generated_paths_and_detect_folder_cycles() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("backup");
    save_json(
        &source.join("SHOWS_CONTENT.json"),
        &json!({"../x":sample().data}),
    )
    .unwrap();
    save_json(&source.join("PROJECTS.json"),&json!({"folders":{"a":{"parent":"b","name":"A"},"b":{"parent":"a","name":"B"}},"projects":{}})).unwrap();
    let preview = Prepared::inspect(&tmp.path().join("dest"), &source).unwrap();
    assert_eq!(preview.book.entries[0].key, "../x");
    assert!(!tmp.path().join("x.show").exists());
    let report = preview.book.migration.as_ref().unwrap();
    assert!(report.notes.iter().any(|msg| msg.contains("Cycle")));
    assert!(report.path(1).starts_with("Home"));
}
#[test]
fn unsafe_duplicate_malformed_and_empty_archives_are_not_published() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("dest");
    let path = tmp.path().join("test.zip");
    for files in [
        vec![("SHOWS/../bad.show", sample().export().unwrap())],
        vec![
            ("SHOWS/a.show", sample().export().unwrap()),
            ("shows/A.show", b"dup".to_vec()),
        ],
        vec![
            ("SHOWS/a.show", sample().export().unwrap()),
            ("PROJECTS.json", b"damaged".to_vec()),
        ],
        vec![("SETTINGS.json", b"{}".to_vec())],
    ] {
        backup(&path, files);
        assert!(Prepared::inspect(&root, &path).is_err());
        assert!(Book::list(&root).unwrap().is_empty());
    }
}
impl Desk {
    pub(crate) fn exercise_migration(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::super::Action as C;
        use crate::Cmd::{Catalog, Page};
        let path = crate::home().join("demo-backup.zip");
        match step {
            0 => self.handle(Page("Library"), w, cx),
            1 => {
                zip(&path);
                self.review_library(path, w, cx);
            }
            2 => {
                assert!(self.catalog.migration.pending.is_some(), "{}", self.status);
                self.handle(Catalog(C::Migration(Action::Cancel)), w, cx);
                assert!(self.catalog.migration.pending.is_none());
            }
            3 => self.review_library(path, w, cx),
            4 => self.handle(Catalog(C::Migration(Action::Confirm)), w, cx),
            5 => {
                let b = self.catalog.book.as_ref().unwrap();
                assert_eq!(b.source, path, "{}", self.status);
                self.handle(Catalog(C::Migration(Action::Report)), w, cx);
            }
            6 => {
                self.handle(Catalog(C::Migration(Action::Library)), w, cx);
                self.handle(Catalog(C::Services(true)), w, cx);
                let folder = self
                    .catalog
                    .book
                    .as_ref()
                    .unwrap()
                    .migration
                    .as_ref()
                    .unwrap()
                    .folder_of("one");
                self.handle(Catalog(C::Migration(Action::Folder(Some(folder)))), w, cx);
            }
            7 => {
                let b = self.catalog.book.as_ref().unwrap();
                let ids = self.catalog.filter.results(b);
                assert_eq!(ids.len(), 1);
                self.handle(Catalog(C::Preview(ids[0])), w, cx);
            }
            8 => {
                let p = &self.catalog.preview.as_ref().unwrap().1.project;
                assert_eq!(p.name, "Morning team");
                assert_eq!(p.shows.len(), 2);
                self.handle(Page("Show"), w, cx);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn portable_library_zip_restores_saved_shows_projects_and_assets_and_never_overwrites() {
    use crate::catalog::backup::export;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("Original");
    let root = temp.path().join("Snapshots");
    folder(&source);
    let mut settings = synced();
    settings["interactions"] =
        json!({"poll":{"name":"Test","lastConnection":{"secret":"do-not-copy"},"inputs":[]}});
    save_json(&source.join("Config/settings_synced.json"), &settings).unwrap();
    let mut show = sample();
    show.key = "second".into();
    show.data["name"] = json!("../../CON:Meeting");
    show.data["private"] = json!(true);
    fs::write(source.join("Shows/Second.show"), show.export().unwrap()).unwrap();
    let original = Prepared::inspect(&root, &source)
        .unwrap()
        .publish(&root, "Friday")
        .unwrap();
    assert_eq!(original.entries.len(), 2);
    let zip = export(&original, temp.path().join("Backup")).unwrap();
    assert_eq!(ext(&zip), "zip");
    let first = fs::read(&zip).unwrap();
    assert!(export(&original, zip.clone()).is_err());
    assert_eq!(first, fs::read(&zip).unwrap());
    let restored = Prepared::inspect(&root, &zip).unwrap();
    let b = &restored.book;
    assert_eq!(b.entries.len(), 2);
    assert!(
        b.entries
            .iter()
            .any(|e| e.private && e.title == "../../CON:Meeting")
    );
    for i in 0..2 {
        let src = original.load(i).unwrap();
        let j = b
            .entries
            .iter()
            .position(|entry| entry.key == src.key)
            .unwrap();
        assert_eq!(b.load(j).unwrap().data, src.data);
    }
    let refs = b.references().unwrap();
    assert_eq!(refs["folders"], projects()["folders"]);
    assert_eq!(refs["projects"], projects()["projects"]);
    assert_eq!(refs["interactions"]["poll"]["name"], "Test");
    assert!(refs["interactions"]["poll"]["lastConnection"].is_null());
    assert_eq!(b.categories["briefing"]["name"], "Training");
    assert_eq!(refs["templates"]["one"]["name"], "Template");
    assert_eq!(refs["overlays"]["one"]["name"], "Label");
    let report = b.migration.as_ref().unwrap();
    assert!(
        report
            .assets
            .iter()
            .any(|a| a.kind == Kind::Stage && a.key.as_deref() == Some("one"))
    );
    let extra: V = serde_json::from_slice(&fs::read(b.dir.join("portable.json")).unwrap()).unwrap();
    assert_eq!(extra["timers"]["lunch"]["start"], 90);
    assert_eq!(extra["projectTemplates"], projects()["projectTemplates"]);
    assert!(extra.get("cloudSyncData").is_none());
}
#[test]
fn corrupted_snapshot_cannot_publish_an_incomplete_library_backup() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("Original");
    folder(&source);
    let mut b = Book::scan(&temp.path().join("Snapshots"), &source).unwrap();
    b.entries[0].key = "stale".into();
    let target = temp.path().join("new.zip");
    assert!(crate::catalog::backup::export(&b, target.clone()).is_err());
    assert!(!target.exists());
}

#[test]
fn general_settings_only_keep_supported_boolean_preferences() {
    let mut raw = json!({"special":{"numberKeys":true,"autoLetterShortcut":"false",
        "nextItemOnLastSlide":false,"serverPassword":"do not retain"},
        "labelsDisabled":["bad"],"fullColors":false,"language":"sv"});
    super::general::sanitize(&mut raw);
    assert_eq!(
        raw,
        json!({"special":{"numberKeys":true,"nextItemOnLastSlide":false},
                     "fullColors":false,"language":"sv"})
    );
    let mut view = crate::views::Preferences {
        next_item: true,
        full_colors: true,
        auto_letter_shortcut: true,
        ..Default::default()
    };
    super::general::General::read(&raw).apply(&mut view);
    assert!(view.number_keys && view.auto_letter_shortcut);
    assert!(!view.next_item && !view.full_colors);
    let mut old = serde_json::to_value(Report::default()).unwrap();
    old.as_object_mut().unwrap().remove("general");
    let restored: Report = serde_json::from_value(old).unwrap();
    assert!(restored.general.summary().is_empty());
}
