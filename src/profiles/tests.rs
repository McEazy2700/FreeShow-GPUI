use super::{
    Action, Launch, Registry, current, home,
    store::{DEFAULT, Entry, MAX_PROFILES},
};
use crate::{
    Cmd, Desk,
    session::Writer,
    show::{Project, save},
};
use gpui::{Context, Window};
use serde_json::json;
use std::{fs, path::Path};
use tempfile::tempdir;

#[test]
fn first_run_keeps_original_path_and_writes_nothing() {
    let tmp = tempdir().unwrap();
    let base = tmp.path().join("FreeShow-GPUI");
    let launch = Launch::resolve(base.clone());
    assert_eq!(launch.home, base);
    assert_eq!(launch.name(), DEFAULT);
    assert!(launch.warning.is_none());
    assert!(!base.exists());
    fs::create_dir(&base).unwrap();
    fs::write(base.join("language.txt"), "es").unwrap();
    assert_eq!(Registry::read(&base).unwrap(), Registry::default());
    assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
}

fn added(base: &Path) -> (Registry, String) {
    let mut registry = Registry::read(base).unwrap();
    registry.create(base, "Choir").unwrap();
    let id = registry.profiles[0].id.clone();
    (registry, id)
}

#[test]
fn separate_autosaves_libraries_preferences_and_mappings_survive_restarts() {
    let tmp = tempdir().unwrap();
    let base = tmp.path();
    let (mut primary, original, status) = Writer::open(base);
    assert!(status.is_empty());
    primary.name = "First service".into();
    original.enqueue(&primary);
    original.flush().unwrap();
    let paths = [
        "catalog/index.json",
        "shortcuts.json",
        "controls.json",
        "view.json",
        "templates/example.fstemplate",
        "language.txt",
    ];
    for path in paths {
        save(&base.join(path), b"Default contents").unwrap();
    }
    let (mut registry, id) = added(base);
    assert_eq!(Launch::resolve(base.to_owned()).home, base);
    registry.select(base, &id).unwrap();
    let launch = Launch::resolve(base.to_owned());
    assert_eq!(launch.home, base.join("profiles").join(&id));
    assert_eq!(launch.name(), "Choir");
    assert!(launch.warning.is_none());
    assert_eq!(fs::read_dir(&launch.home).unwrap().count(), 0);
    let (mut other, writer, status) = Writer::open(&launch.home);
    assert!(status.is_empty());
    assert_ne!(other.name, primary.name);
    other.name = "Choir service".into();
    writer.enqueue(&other);
    writer.flush().unwrap();
    for path in paths {
        save(&launch.home.join(path), b"Choir contents").unwrap();
        assert_eq!(fs::read(base.join(path)).unwrap(), b"Default contents");
    }
    registry.select(base, "").unwrap();
    // No mid-show rerouting of the existing writer after a startup change.
    assert_eq!(writer.path(), launch.home.join("session.json"));
    assert_eq!(Launch::resolve(base.to_owned()).home, base);
    assert_eq!(
        Project::read(original.path()).unwrap().name,
        "First service"
    );
    assert_eq!(Project::read(writer.path()).unwrap().name, "Choir service");
    drop(writer);
    registry.select(base, &id).unwrap();
    let restarted = Launch::resolve(base.to_owned());
    let (restored, _, status) = Writer::open(&restarted.home);
    assert!(status.is_empty());
    assert_eq!(restored.name, "Choir service");
    for path in paths {
        assert_eq!(
            fs::read(restarted.home.join(path)).unwrap(),
            b"Choir contents"
        );
    }
}

#[test]
fn labels_are_never_paths_and_invalid_changes_do_not_write() {
    let tmp = tempdir().unwrap();
    let base = tmp.path();
    let mut registry = Registry::default();
    for name in [
        "",
        "  ",
        "..",
        "DEFAULT",
        "dEfAuLt",
        "../show",
        "a/b",
        r"a\b",
        "C:show",
        "a\nline",
        "bidi\u{202e}name",
        &"x".repeat(49),
    ] {
        assert!(registry.create(base, name).is_err(), "{name:?}");
    }
    assert_eq!(fs::read_dir(base).unwrap().count(), 0);
    registry.create(base, "  Équipe du soir  ").unwrap();
    let entry = &registry.profiles[0];
    assert_eq!(entry.name, "Équipe du soir");
    assert_eq!(entry.id.len(), 32);
    assert!(entry.directory(base).unwrap().is_dir());
    assert!(!base.join("Équipe du soir").exists());
    let before = fs::read(base.join("profiles.json")).unwrap();
    assert!(registry.create(base, "éQUIPE DU SOIR").is_err());
    assert!(registry.select(base, "../external").is_err());
    assert_eq!(before, fs::read(base.join("profiles.json")).unwrap());
    assert_eq!(registry.profiles.len(), 1);
    assert_eq!(fs::read_dir(base.join("profiles")).unwrap().count(), 1);
}

#[test]
fn corrupt_future_and_oversized_registries_are_preserved() {
    let tmp = tempdir().unwrap();
    let base = tmp.path();
    let path = base.join("profiles.json");
    let mut too_many = Registry::default();
    for i in 0..=MAX_PROFILES {
        too_many.profiles.push(Entry {
            id: uuid::Uuid::new_v4().simple().to_string(),
            name: format!("Service {i}"),
        });
    }
    for bad in [
        vec![b' '; 65537],
        b"{unfinished".to_vec(),
        serde_json::to_vec(&too_many).unwrap(),
        json!({"version":2,"next":"","profiles":[]})
            .to_string()
            .into_bytes(),
        json!({"version":1,"next":"unknown","profiles":[]})
            .to_string()
            .into_bytes(),
        json!({"version":1,"next":"","profiles":[],"future":true})
            .to_string()
            .into_bytes(),
        json!({"version":1,"next":"../","profiles":[{"name":"Bad","id":"../"}]})
            .to_string()
            .into_bytes(),
        json!({"version":1,"next":"","profiles":[{"name":"Bad","id":"c:abc"}]})
            .to_string()
            .into_bytes(),
        json!({"version":1,"next":"","profiles":[{"name":"Bad","id":"a".repeat(32)}]})
            .to_string()
            .into_bytes(),
    ] {
        fs::write(&path, &bad).unwrap();
        let start = Launch::resolve(base.to_owned());
        assert_eq!(start.home, base);
        assert!(start.warning.is_some());
        assert!(Registry::default().create(base, "Second").is_err());
        assert_eq!(fs::read(&path).unwrap(), bad);
        assert!(!base.join("profiles").exists());
    }
}

#[test]
fn unavailable_selection_can_be_replaced_without_recreating_it() {
    let tmp = tempdir().unwrap();
    let base = tmp.path();
    let (mut registry, id) = added(base);
    registry.select(base, &id).unwrap();
    let directory = base.join("profiles").join(&id);
    fs::rename(&directory, base.join("saved")).unwrap();
    let launch = Launch::resolve(base.to_owned());
    assert_eq!(launch.home, base);
    assert!(launch.warning.is_some());
    assert!(registry.select(base, &id).is_err());
    registry.select(base, "").unwrap();
    assert!(Launch::resolve(base.to_owned()).warning.is_none());
    assert!(!directory.exists());
    assert!(base.join("saved").is_dir());
}

#[test]
fn parallel_and_stale_windows_cannot_overwrite_a_selection() {
    let tmp = tempdir().unwrap();
    let base = tmp.path();
    let (mut first, id) = added(base);
    let mut stale = first.clone();
    first.select(base, &id).unwrap();
    assert!(stale.create(base, "Another").is_err());
    assert!(stale.select(base, "").is_err());
    assert_eq!(Registry::read(base).unwrap(), first);
    let guard = fs::File::options()
        .read(true)
        .write(true)
        .open(base.join("profiles.lock"))
        .unwrap();
    guard.try_lock().unwrap();
    assert!(first.select(base, "").is_err());
    drop(guard);
    assert_eq!(Registry::read(base).unwrap().next, id);
    first.select(base, "").unwrap();
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_for_managed_files_or_folders() {
    use std::os::unix::fs::symlink;
    let side = tempdir().unwrap();
    for filename in ["profiles.json", "profiles.lock", "profiles"] {
        let tmp = tempdir().unwrap();
        let base = tmp.path();
        symlink(side.path(), base.join(filename)).unwrap();
        assert!(Registry::default().create(base, "No link").is_err());
    }
    let tmp = tempdir().unwrap();
    let base = tmp.path();
    let (mut registry, id) = added(base);
    registry.select(base, &id).unwrap();
    let directory = base.join("profiles").join(&id);
    fs::rename(&directory, base.join("saved")).unwrap();
    symlink(side.path(), directory).unwrap();
    assert!(registry.select(base, &id).is_err());
    let launch = Launch::resolve(base.to_owned());
    assert_eq!(launch.home, base);
    assert!(launch.warning.is_some());
    assert_eq!(fs::read_dir(side.path()).unwrap().count(), 0);
}

impl Desk {
    pub(crate) fn exercise_profiles(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Cmd::{Page, Profile};
        let root = crate::operator::DATA.get().unwrap();
        assert_eq!(root, &home());
        let position = self.screen.position.clone();
        let writer = self.writer.path().to_owned();
        match step {
            0 => {
                self.handle(Page("Settings"), w, cx);
                assert_eq!(current().name(), DEFAULT);
                assert!(!root.join("profiles.json").exists());
            }
            1 => {
                self.handle(Page("Profiles"), w, cx);
                let p = self.profiles.as_ref().unwrap();
                p.name
                    .update(cx, |field, cx| field.set_value("Weekend team", w, cx));
                self.handle(Profile(Action::Create), w, cx);
                let registry = Registry::read(root).unwrap();
                assert_eq!(registry.profiles.len(), 1, "{}", self.status);
                assert_eq!(registry.selected_name(), DEFAULT);
            }
            2 => {
                let id = Registry::read(root).unwrap().profiles[0].id.clone();
                self.handle(Profile(Action::Select(id)), w, cx);
                let next = Launch::resolve(root.clone());
                assert_eq!(next.name(), "Weekend team", "{}", self.status);
                assert_eq!(fs::read_dir(next.home).unwrap().count(), 0);
                assert_eq!(current().name(), DEFAULT);
                assert_eq!(std::thread::spawn(home).join().unwrap(), *root);
            }
            3 => {
                self.handle(Profile(Action::Reload), w, cx);
                assert_eq!(
                    self.profiles
                        .as_ref()
                        .unwrap()
                        .registry
                        .as_ref()
                        .unwrap()
                        .selected_name(),
                    "Weekend team"
                );
                self.handle(Profile(Action::Select(String::new())), w, cx);
                assert_eq!(Launch::resolve(root.clone()).home, *root);
            }
            _ => {
                self.handle(Page("Settings"), w, cx);
                self.handle(Page("Show"), w, cx);
            }
        }
        assert_eq!(self.writer.path(), writer);
        assert_eq!(self.screen.position, position);
        assert_eq!(root, &home());
    }
}

#[test]
fn first_run_requires_an_unused_profile_directory() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("later");
    assert!(super::pristine(&dir));
    std::fs::create_dir(&dir).unwrap();
    assert!(super::pristine(&dir));
    std::fs::write(dir.join("session.lock"), []).unwrap();
    assert!(super::pristine(&dir));
    for name in [
        "clock.txt",
        "language.txt",
        "session.json",
        "old.file",
        "profiles.json",
    ] {
        std::fs::write(dir.join(name), b"preserve").unwrap();
        assert!(!super::pristine(&dir));
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    std::fs::create_dir(dir.join("library")).unwrap();
    assert!(!super::pristine(&dir));
}

#[cfg(unix)]
#[test]
fn linked_profile_does_not_look_like_a_first_run() {
    let root = tempfile::tempdir().unwrap();
    let real = root.path().join("real");
    let link = root.path().join("link");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(super::pristine(&real));
    assert!(!super::pristine(&link));
}
