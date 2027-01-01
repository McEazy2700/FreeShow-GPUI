use super::*;

#[test]
fn collapsing_folders_never_hides_search_hits_or_escapes_archive() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let add = |parent: &str, name: &str, show: bool| Change::Add {
        parent: parent.into(),
        name: name.into(),
        project: show.then(Project::example),
    };
    let mut s = Shelf::default()
        .update(root, add("", "Music", false))
        .unwrap();
    let key = s.contents("")[0].0.clone();
    s = s.update(root, add(&key, "Rehearsal", true)).unwrap();
    let project = s.contents(&key)[0].0.clone();
    s = s
        .update(root, Change::Opened(project.clone()))
        .unwrap()
        .update(root, Change::Template(project.clone(), true))
        .unwrap();
    let mut r = Rail::default();
    assert_eq!(r.list(&s), [(key.clone(), 0)]);
    r.expanded.insert(key.clone());
    assert_eq!(r.list(&s), [(key.clone(), 0), (project.clone(), 1)]);
    r.expanded.clear();
    r.filter = "hears".into();
    for tab in [Tab::Projects, Tab::Recent, Tab::Templates] {
        r.tab = tab;
        assert_eq!(r.list(&s), [(project.clone(), 0)]);
    }
    s = s
        .update(root, Change::Archive(project.clone(), true))
        .unwrap();
    for tab in [Tab::Projects, Tab::Recent, Tab::Templates] {
        r.tab = tab;
        assert!(r.list(&s).is_empty());
    }
    r.tab = Tab::Archive;
    assert_eq!(r.list(&s), [(project, 0)]);
}

#[test]
fn sort_is_stable_across_folders_and_descending_for_dates_and_counts() {
    let mut shelf = Shelf::default();
    for (name, count, date) in [
        ("Folder", None, ""),
        ("One", Some(4), "2026-04-06"),
        ("Two", Some(8), "2026-04-03"),
        ("Three", Some(3), "2026-04-04"),
    ] {
        let mut item = shelf::Item::default();
        item.name = name.to_owned();
        item.count = count;
        item.date = date.into();
        shelf.items.insert(name.into(), item);
    }
    let mut rail = Rail::default();
    for (sort, expected) in [
        (Sort::Name, ["Folder", "One", "Three", "Two"]),
        (Sort::Date, ["Folder", "One", "Three", "Two"]),
        (Sort::Count, ["Folder", "Two", "One", "Three"]),
    ] {
        rail.sort = sort;
        assert_eq!(
            rail.list(&shelf)
                .into_iter()
                .map(|p| p.0)
                .collect::<Vec<_>>(),
            expected
        );
    }
}

impl Desk {
    pub(crate) fn exercise_project_home(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let nav = |n| Cmd::Organize(Action::Home(n));
        let copy = |d: &Desk| {
            d.organization
                .shelf
                .items
                .iter()
                .find(|(_, i)| i.name == "Saturday rehearsal")
                .map(|(k, _)| k.clone())
                .expect("Stored project missing")
        };
        let choose = |d: &mut Desk, w: &mut Window, cx: &mut Context<Desk>| {
            let k = copy(d);
            d.handle(nav(Nav::Manage(k)), w, cx);
        };
        match step {
            0 => {
                self.handle(Cmd::Page("Show"), w, cx);
                self.handle(nav(Nav::Show), w, cx);
                assert!(self.project_home_visible());
            }
            1 => {
                self.handle(nav(Nav::Tab(Tab::Recent)), w, cx);
                let key = copy(self);
                assert!(
                    self.organization.rail.rows.iter().any(|(k, _)| *k == key),
                    "{}",
                    self.status
                );
                choose(self, w, cx);
                self.handle(nav(Nav::Template(true)), w, cx);
            }
            2 => {
                self.handle(nav(Nav::Tab(Tab::Templates)), w, cx);
                assert_eq!(self.organization.rail.rows.len(), 1, "{}", self.status);
                choose(self, w, cx);
                self.handle(nav(Nav::Archive(true)), w, cx);
            }
            3 => {
                assert!(self.organization.rail.rows.is_empty(), "{}", self.status);
                self.handle(nav(Nav::Tab(Tab::Archive)), w, cx);
                assert_eq!(self.organization.rail.rows.len(), 1);
                choose(self, w, cx);
                self.handle(nav(Nav::Archive(false)), w, cx);
            }
            4 => {
                self.handle(nav(Nav::Tab(Tab::Templates)), w, cx);
                choose(self, w, cx);
                self.handle(nav(Nav::Update), w, cx);
                assert!(!self.organization.busy);
                assert!(self.organization.rail.confirm.is_some());
                // A fresh local edit invalidates an outstanding confirmation.
                self.writer.enqueue(self.project());
                self.handle(nav(Nav::Update), w, cx);
                assert!(!self.organization.busy);
                self.handle(nav(Nav::Update), w, cx);
                assert!(self.organization.busy, "{}", self.status);
            }
            5 => {
                choose(self, w, cx);
                self.handle(nav(Nav::History), w, cx);
                let versions = &self.organization.shelf.items[&copy(self)].versions;
                assert_eq!(versions.len(), 1, "{}", self.status);
            }
            6 => {
                let id = self.organization.shelf.items[&copy(self)].versions[0]
                    .id
                    .clone();
                self.handle(nav(Nav::Review(id)), w, cx);
            }
            7 => {
                assert!(!self.project_home_visible(), "{}", self.status);
                assert_eq!(self.project().name, "Saturday rehearsal");
                assert!(self.project().shows.iter().any(|s| favorite(s)));
                self.handle(nav(Nav::Show), w, cx);
            }
            8 => {
                choose(self, w, cx);
                let id = self.organization.shelf.items[&copy(self)].versions[0]
                    .id
                    .clone();
                self.handle(nav(Nav::Restore(id.clone())), w, cx);
                assert!(!self.organization.busy);
                self.handle(nav(Nav::Restore(id)), w, cx);
                assert!(self.organization.busy);
            }
            9 => {
                let key = copy(self);
                let s = &self.organization.shelf;
                let p = s.open(&home().join("shelf"), &key).unwrap();
                assert!(p.shows.iter().any(|s| favorite(s)));
                assert_eq!(s.items[&key].versions.len(), 1);
                self.handle(Cmd::Organize(Action::Open(key)), w, cx);
                self.handle(nav(Nav::Back), w, cx);
            }
            10 => {
                assert_eq!(self.status, "Open cancelled");
                assert!(!self.project_home_visible());
            }
            _ => unreachable!(),
        }
    }
}

impl Desk {
    pub(crate) fn start_archive_project(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let root = home().join("shelf");
        Shelf::read(&root)
            .unwrap()
            .update(
                &root,
                Change::Add {
                    parent: String::new(),
                    name: "Archive practice".into(),
                    project: Some(Project::example()),
                },
            )
            .unwrap();
        self.handle(Cmd::Organize(Action::Home(Nav::Show)), w, cx);
    }
    pub(crate) fn check_archive_project(
        &mut self,
        archived: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disk = Shelf::read(&home().join("shelf")).unwrap();
        let key = disk
            .items
            .iter()
            .find(|(_, i)| i.name == "Archive practice")
            .unwrap()
            .0
            .clone();
        assert_eq!(disk.items[&key].archived, archived, "{}", self.status);
        assert_eq!(self.organization.shelf.items[&key].archived, archived);
        let tab = if archived {
            Tab::Archive
        } else {
            Tab::Projects
        };
        self.handle(Cmd::Organize(Action::Home(Nav::Tab(tab))), w, cx);
        self.handle(Cmd::Organize(Action::Home(Nav::Manage(key))), w, cx);
        let mut target = self.project_archive_target().unwrap();
        assert!(self.check_archive_title(&target, cx).is_ok());
        target.name.push_str(" edited");
        assert!(self.check_archive_title(&target, cx).is_err());
    }
}

#[test]
fn remote_archive_checks_permissions_and_revision_without_changing_snapshots() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let add = |s: Shelf, project, name: &str| {
        s.update(
            root,
            Change::Add {
                parent: String::new(),
                name: name.into(),
                project: Some(project),
            },
        )
        .unwrap()
    };
    let mut s = add(Shelf::default(), Project::example(), "Service");
    let key = s.items.keys().next().unwrap().clone();
    for field in ["private", "locked"] {
        let mut protected = Project::example();
        categories::manifest(&mut protected).unwrap()["project"][field] = json!(true);
        s = add(s, protected, field);
        let id = s.items.iter().find(|(_, i)| i.name == field).unwrap().0;
        assert!(s.check_archive(root, id, true).is_err());
    }
    let snapshot = root.join(format!("{key}.fsproject"));
    let original = std::fs::read(&snapshot).unwrap();
    s.check_archive(root, &key, true).unwrap();
    let (_, pending) = s.clone().stage_archive(root, key.clone(), true).unwrap();
    assert!(s.clone().update(root, Change::Opened(key.clone())).is_err());
    drop(pending);
    assert!(Shelf::read(root).unwrap() == s);
    let (archived, write) = s.clone().stage_archive(root, key.clone(), true).unwrap();
    write.publish().unwrap();
    assert_eq!(archived.revision, s.revision + 1);
    assert!(archived.items[&key].archived);
    assert!(s.check_archive(root, &key, true).is_err());
    assert!(archived.check_archive(root, &key, true).is_err());
    let (_, write) = archived.stage_archive(root, key.clone(), false).unwrap();
    write.publish().unwrap();
    assert!(!Shelf::read(root).unwrap().items[&key].archived);
    assert_eq!(std::fs::read(&snapshot).unwrap(), original);
}
