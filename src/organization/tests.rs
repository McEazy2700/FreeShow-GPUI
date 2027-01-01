use super::*;
use categories::{archive_category, assign, category, doc, forget, save_category};
#[test]
fn category_edit_keeps_attributes_and_roundtrips_project_and_show() {
    let mut p = Project::example();
    categories::manifest(&mut p).unwrap()["categories"] =
        json!({"choir":{"name":"Choir","default":true,"template":"red","icon":"group","extra":42}});
    let f = save_category(&mut p, Some("choir"), " Music ", None).unwrap();
    assign(&mut p, 0, Some("choir"), false).unwrap();
    assign(&mut p, 0, None, true).unwrap();
    assert!(forget(&mut p, &f).is_err());
    let standalone =
        Show::parse(&String::from_utf8(p.shows[0].export().unwrap()).unwrap()).unwrap();
    assert!(favorite(&standalone));
    assert_eq!(category(&standalone), "choir");
    let data: V = serde_json::from_slice(&p.interchange().unwrap()).unwrap();
    assert_eq!(
        data["categories"]["choir"],
        json!({"name":"Music","template":"red","icon":"group","extra":42})
    );
    let mut p = Project::from_data(data).unwrap();
    assert!(f.scope(&p).unwrap().matches(&p.shows[0]));
    assert!(Filter::Favorites.scope(&p).unwrap().matches(&p.shows[0]));
    archive_category(&mut p, "choir").unwrap();
    assert!(Filter::Archive.scope(&p).unwrap().matches(&p.shows[0]));
    assert!(!Filter::Visible.scope(&p).unwrap().matches(&p.shows[0]));
    assign(&mut p, 0, None, false).unwrap();
    forget(&mut p, &f).unwrap();
    assert!(Filter::Unlabeled.scope(&p).unwrap().matches(&p.shows[0]));
    assert!(doc(&p)["categories"].get("choir").is_none());
}
#[test]
fn smart_filter_updates_when_show_changes_without_assignments() {
    let mut p = Project::empty();
    let mut s = Show::new("Été", &[("Start", "Introduction"), ("End", "Adiós")]);
    s.data["meta"] = json!({"author":"Zoë","number":147});
    p.shows[0] = Arc::new(s);
    let mut filters = vec![];
    for (kind, value) in [
        (Kind::Title, "ÉTÉ"),
        (Kind::Text, "DIÓS"),
        (Kind::Author, "ZOË"),
        (Kind::Metadata, "147"),
        (Kind::Slides, "2"),
    ] {
        let f = save_category(&mut p, None, kind.label(), Some((kind, value))).unwrap();
        assert!(f.scope(&p).unwrap().matches(&p.shows[0]));
        filters.push(f);
    }
    assert!(save_category(&mut p, None, "Empty", Some((Kind::Slides, "0"))).is_err());
    let data = serde_json::from_slice(&p.interchange().unwrap()).unwrap();
    let mut p = Project::from_data(data).unwrap();
    for f in &filters {
        assert!(f.scope(&p).unwrap().matches(&p.shows[0]));
    }
    p.shows[0] = Arc::new(Show::new("Summer", &[]));
    for f in filters {
        assert!(!f.scope(&p).unwrap().matches(&p.shows[0]));
        forget(&mut p, &f).unwrap();
    }
}
#[test]
fn locked_private_and_unknown_categories_are_distinct() {
    let mut p = Project::empty();
    let s = Arc::make_mut(&mut p.shows[0]);
    s.data["locked"] = json!(true);
    s.data["private"] = json!(true);
    s.data["category"] = json!("missing-category");
    s.data["favorite"] = json!(true);
    assert!(assign(&mut p, 0, None, false).is_err());
    assert!(assign(&mut p, 0, None, true).is_err());
    assert!(Filter::Unlabeled.scope(&p).unwrap().matches(&p.shows[0]));
    assert!(!Filter::Visible.scope(&p).unwrap().matches(&p.shows[0]));
    assert!(favorite(&p.shows[0]));
    assert!(save_category(&mut p, None, " ", None).is_err());
    save_category(&mut p, None, "Live", None).unwrap();
    assert!(save_category(&mut p, None, "LIVE", None).is_err());
}
fn add(parent: &str, name: &str, project: Option<Project>) -> Change {
    Change::Add {
        parent: parent.into(),
        name: name.into(),
        project,
    }
}
#[test]
fn nested_folders_move_rename_and_open_an_independent_service() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let shelf = Shelf::default()
        .update(root, add("", "Events", None))
        .unwrap();
    let parent = shelf.contents("")[0].0.clone();
    let shelf = shelf.update(root, add(&parent, "April", None)).unwrap();
    let month = shelf.contents(&parent)[0].0.clone();
    let mut p = Project::example();
    p.agenda = "Meet at noon".into();
    let shelf = shelf.update(root, add(&month, "Early", Some(p))).unwrap();
    let key = shelf.contents(&month)[0].0.clone();
    assert_eq!(shelf.path(&key), "Events  /  April  /  Early");
    assert!(
        shelf
            .clone()
            .update(root, Change::Move(parent.clone(), month.clone()))
            .is_err()
    );
    assert!(
        shelf
            .clone()
            .update(root, Change::Empty(month.clone()))
            .is_err()
    );
    let shelf = shelf
        .update(root, Change::Rename(key.clone(), "Late".into()))
        .unwrap()
        .update(root, Change::Move(key.clone(), parent.clone()))
        .unwrap()
        .update(root, Change::Empty(month))
        .unwrap();
    assert_eq!(shelf.path(&key), "Events  /  Late");
    let loaded = Shelf::read(root).unwrap();
    let mut copy = loaded.open(root, &key).unwrap();
    assert_eq!(copy.name, "Late");
    assert_eq!(doc(&copy)["parentFolder"], "Events");
    copy.agenda.clear();
    assert_eq!(loaded.open(root, &key).unwrap().agenda, "Meet at noon");
    assert!(loaded.clone().update(root, Change::Empty(key)).is_err());
}
#[test]
fn invalid_indices_stale_sessions_and_path_injection_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let shelf = Shelf::default()
        .update(root, add("", "../A", None))
        .unwrap();
    assert!(!root.join("A").exists());
    assert!(Shelf::default().update(root, add("", "B", None)).is_err());
    assert!(shelf.clone().update(root, add("", "../a", None)).is_err());
    assert!(shelf.clone().update(root, add("bad", "C", None)).is_err());
    assert!(shelf.open(root, "../session").is_err());
    std::fs::write(
        root.join("index.json"),
        br#"{"revision":2,"items":{"../attack":{"name":"Bad","parent":"","date":"","count":1}}}"#,
    )
    .unwrap();
    assert!(Shelf::read(root).is_err());
}
impl Desk {
    pub(crate) fn organization_ready(&self) -> bool {
        !self.organization.busy && !self.finder.pending
    }
    pub(crate) fn exercise_organization(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::Cmd::{Organize as O, Page};
        let i = self.selection.show;
        match step {
            0 => {
                self.handle(Cmd::ResetSearch, w, cx);
                self.handle(Cmd::New, w, cx);
                self.handle(Page("Organize"), w, cx);
                assert_eq!(self.page, "Organize");
                self.organization
                    .title
                    .as_ref()
                    .unwrap()
                    .update(cx, |f, cx| f.set_value("Featured", w, cx));
                self.handle(O(Action::New(false)), w, cx);
                self.handle(O(Action::Picking), w, cx);
            }
            1 => {
                self.handle(O(Action::Assign(i)), w, cx);
                self.handle(O(Action::Picking), w, cx);
                self.handle(O(Action::Star(i)), w, cx);
                assert!(favorite(self.show()), "{}", self.status);
                assert_eq!(categories::name(self.project(), self.show()), "Featured");
            }
            2 => {
                assert_eq!(self.finder.results, [(i, 0)]);
                self.handle(O(Action::Filter(Filter::Favorites)), w, cx);
                self.handle(Page("Show"), w, cx);
                self.handle(Cmd::Drawer("Shows"), w, cx);
            }
            3 => {
                assert!(self.finder.results.contains(&(i, 0)));
                self.handle(Page("Organize"), w, cx);
                self.organization
                    .title
                    .as_ref()
                    .unwrap()
                    .update(cx, |f, cx| f.set_value("Drafts", w, cx));
                self.organization
                    .rule
                    .as_ref()
                    .unwrap()
                    .update(cx, |f, cx| f.set_value("NEW SHOW", w, cx));
                self.handle(O(Action::New(true)), w, cx);
            }
            4 => {
                assert!(self.finder.results.contains(&(i, 0)), "{}", self.status);
                self.handle(O(Action::Projects(true)), w, cx);
                self.organization
                    .name
                    .as_ref()
                    .unwrap()
                    .update(cx, |f, cx| f.set_value("Gatherings", w, cx));
                self.handle(O(Action::Create(false)), w, cx);
            }
            5 => {
                let key = self.organization.shelf.contents("")[0].0.clone();
                self.handle(O(Action::Browse(key)), w, cx);
                self.organization
                    .name
                    .as_ref()
                    .unwrap()
                    .update(cx, |f, cx| f.set_value("Saturday rehearsal", w, cx));
                self.handle(O(Action::Create(true)), w, cx);
            }
            6 => self.handle(O(Action::Reload), w, cx),
            7 => {
                let key = self.organization.shelf.contents(&self.organization.folder)[0]
                    .0
                    .clone();
                self.handle(O(Action::Open(key)), w, cx);
            }
            8 => {
                assert_eq!(self.page, "Show", "{}", self.status);
                self.exercise_stale_imports(w, cx);
                assert_eq!(self.project().name, "Saturday rehearsal");
                assert_eq!(doc(self.project())["parentFolder"], "Gatherings");
                assert!(self.project().shows.iter().any(|s| favorite(s)));
            }
            _ => unreachable!(),
        }
    }
}
