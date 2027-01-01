use super::*;
use crate::{Show, json};

fn fixture() -> Project {
    let mut p = Project::empty();
    p.shows.clear();
    for (title, author, category) in [
        ("River", "François", "news"),
        ("Books", "Sam", ""),
        ("Welcome", "Ellie", ""),
        ("Private", "", ""),
        ("Old", "", "past"),
    ] {
        let mut s = Show::new(title, &[("First", "doors open")]);
        s.data["meta"]["author"] = json!(author);
        s.data["category"] = json!(category);
        s.data["favorite"] = json!(title == "River");
        s.data["private"] = json!(title == "Private");
        s.data["locked"] = json!(title == "Books");
        p.shows.push(Arc::new(s));
    }
    p.interchange_data = Some(Arc::new(
        json!({"manifest":{"categories":{"news":{"name":"Updates"},"past":{"isArchive":true}}}}),
    ));
    p
}

#[test]
fn consistent_ranges_ctrl_and_drag_order() {
    let mut r = Results {
        ids: vec![3, 0, 2, 1, 4],
        ..Default::default()
    };
    assert!(r.selected(None).is_err());
    r.pick(3, false, false).unwrap();
    r.pick(1, false, true).unwrap();
    assert_eq!(r.selected(None).unwrap(), [0, 2, 1]);
    r.pick(2, true, false).unwrap();
    assert_eq!(r.selected(Some(3)).unwrap(), [0, 1]);
    assert_eq!(r.selected(Some(0)).unwrap(), [3]);
    r.pick(0, true, true).unwrap();
    assert_eq!(r.selected(None).unwrap(), [3, 0, 2, 1]);
    assert!(r.pick(5, false, true).is_err());
    assert_eq!(r.selected(None).unwrap(), [3, 0, 2, 1]);
}
#[test]
fn search_sort_filters_hidden_and_locked_entries() {
    let s = Source::from_project(fixture(), None);
    let mut options = Options::default();
    assert_eq!(options.search(&s, ""), [0, 1, 2]);
    assert_eq!(options.search(&s, "  François UPDATES open"), [0]);
    assert!(options.search(&s, "private").is_empty());
    options.sort = Sort::Title;
    assert_eq!(options.search(&s, "doors"), [1, 0, 2]);
    options.sort = Sort::Author;
    options.reverse = true;
    assert_eq!(options.search(&s, ""), [1, 0, 2]);
    options.filter = Filter::Starred;
    assert_eq!(options.search(&s, ""), [0]);
    options.filter = Filter::Locked;
    assert_eq!(options.search(&s, ""), [1]);
    options.filter = Filter::Unlabeled;
    assert_eq!(options.search(&s, ""), [1, 2]);
}
#[test]
fn subset_positions_do_not_leak_unselected_documents() {
    let s = Source::from_project(fixture(), Some(vec![2, 0]));
    let p = Project::empty();
    let merged = s.insert(&p, &[1, 0], Some(0)).unwrap();
    assert_eq!(
        merged.shows.iter().map(|s| s.name()).collect::<Vec<_>>(),
        ["River", "Welcome", "New show"]
    );
    assert_eq!(p.shows.len(), 1);
    assert!(s.insert(&p, &[0, 2], None).is_err());
    assert_eq!(p.shows.len(), 1);
}
#[test]
fn new_search_invalidates_marks_while_preserving_clipboard() {
    let mut d = Drawer {
        clipboard: Some(Source::from_project(fixture(), Some(vec![0]))),
        ..Default::default()
    };
    d.results.ids = vec![0];
    d.results.pick(0, false, false).unwrap();
    let rev = d.revision;
    d.invalidate();
    assert_ne!(d.revision, rev);
    assert!(d.results.ids.is_empty());
    assert!(d.results.marked.is_empty());
    assert!(d.results.anchor.is_none());
    assert!(d.clipboard.is_some());
}

impl Desk {
    pub(crate) fn pool_ready(&self) -> bool {
        !self.pool.busy && self.pool.search.is_none()
    }
    pub(crate) fn exercise_sources(&mut self, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        use Action::*;
        match step {
            0 => {
                self.handle(Cmd::Page("Show"), w, cx);
                self.drawer = "Shows";
                self.pool_source(Source::from_project(fixture(), None), w, cx);
            }
            1 => {
                assert_eq!(self.pool.results.ids, [0, 1, 2]);
                let rev = self.pool.revision;
                self.handle(Cmd::Pool(Pick(rev, 2, false, false)), w, cx);
                self.handle(Cmd::Pool(Pick(rev, 1, false, true)), w, cx);
                assert_eq!(self.pool.results.marked.len(), 2);
                self.handle(Cmd::Pool(Cycle), w, cx);
                self.handle(Cmd::Pool(Pick(rev, 0, false, false)), w, cx);
                assert!(self.pool.results.marked.is_empty());
            }
            2 => {
                assert_eq!(self.pool.results.ids, [1, 0, 2]);
                let rev = self.pool.revision;
                let pick = |n, ctrl| Cmd::Pool(Pick(rev, n, ctrl, false));
                self.handle(pick(1, false), w, cx);
                self.handle(pick(2, true), w, cx);
                self.handle(Cmd::Pool(Add(None)), w, cx);
                assert!(self.pool.busy, "{}", self.status);
            }
            3 => {
                let shows = &self.project().shows;
                assert_eq!(shows.last().unwrap().name(), "Welcome", "{}", self.status);
                assert_eq!(self.show().name(), "River");
                self.handle(Cmd::Undo(false), w, cx);
                self.handle(Cmd::Pool(Add(Some(2))), w, cx);
                assert!(self.pool.busy, "{}", self.status);
                self.writer.enqueue(self.project());
            }
            4 => {
                assert!(self.status.starts_with("Add cancelled"), "{}", self.status);
                self.handle(Cmd::Pool(Current), w, cx);
                self.drawer = "";
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn native_numbers_and_dates_sort_numerically_and_search_by_quick_access() {
    let mut p = fixture();
    for (i, n) in [json!(20), json!("4"), json!("")].into_iter().enumerate() {
        let s = Arc::make_mut(&mut p.shows[i]);
        s.data["quickAccess"]["number"] = n;
        s.data["timestamps"] =
            json!({"modified":([17,4,29][i]),"created":([32,12,6][i]),"used":([12,14,3][i])});
    }
    let s = Source::from_project(p, None);
    let test = |sort| {
        Options {
            sort,
            ..Options::default()
        }
        .search(&s, "")
    };
    assert_eq!(test(Sort::Number), [1, 0, 2]);
    assert_eq!(test(Sort::Created), [0, 1, 2]);
    assert_eq!(test(Sort::Modified), [2, 0, 1]);
    assert_eq!(test(Sort::Used), [1, 0, 2]);
    assert_eq!(Options::default().search(&s, "20"), [0]);
}

impl Desk {
    pub(crate) fn start_archive_shows(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut book = Book::create(&super::super::root(), "Archive practice").unwrap();
        for i in [0, 2] {
            book.store(None, fixture().shows[i].as_ref().clone())
                .unwrap();
        }
        self.catalog_init(w, cx);
        self.catalog.book = Some(Arc::new(book));
        self.drawer = "Shows";
        self.handle(Cmd::Pool(Action::Library), w, cx);
    }
    pub(crate) fn select_archive_show(
        &mut self,
        i: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        self.handle(
            Cmd::Pool(Action::Pick(self.pool.revision, i, false, false)),
            w,
            cx,
        );
        self.pool.choice
    }
    pub(crate) fn check_archive_shows(&self, visible: usize, archived: usize) {
        assert_eq!(self.pool.results.ids.len(), visible, "{}", self.status);
        let book = self.catalog.book.as_ref().unwrap();
        assert_eq!(book.entries.iter().filter(|e| e.archived).count(), archived);
        let disk = Book::read(&book.dir).unwrap();
        assert_eq!(disk.entries.iter().filter(|e| e.archived).count(), archived);
    }
}
