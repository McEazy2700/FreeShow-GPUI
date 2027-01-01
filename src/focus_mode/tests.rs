use super::{
    Arc, Book, ClickEvent, Cmd, Context, Desk, Line, Mode, Panel, Project, Show, Target, Window,
};
use serde_json::json;

fn project() -> Project {
    let mut first = Show::new(
        "Name",
        &[("Intro", "One"), ("Verse", "Two"), ("End", "Three")],
    );
    let layout = first.layout().to_owned();
    first.data["layouts"][layout]["notes"] = json!("Private layout note");
    first.order()[1]["disabled"] = json!(true);
    let linked = first.order()[0].clone();
    first.order().push(linked);
    first.compile().unwrap();
    let mut second = first.clone();
    second.key = "other".into();
    let mut p = Project::empty();
    p.cols = 2;
    p.interchange_data = Some(Arc::new(json!({
        "entries":{(first.key.clone()):{"before":[{"type":"section","name":"Welcome","notes":"Read this first"}]},
                   "other":{"before":[{"type":"DIVIDER"}]}},
        "after":[{"type":"website","name":"Unavailable"}]
    })));
    p.shows = vec![Arc::new(first), Arc::new(second)];
    p
}
#[test]
fn repeated_occurrences_notes_dividers_and_unavailable_entries_keep_order() {
    let p = project();
    let b = Book::new(&p, Mode::Grid);
    assert_eq!(
        b.lines,
        [
            Line::Extra {
                before: Some(0),
                slot: 0
            },
            Line::Heading(0),
            Line::Slides(0, 0),
            Line::Slides(0, 1),
            Line::Notes(0),
            Line::Extra {
                before: Some(1),
                slot: 0
            },
            Line::Heading(1),
            Line::Slides(1, 0),
            Line::Slides(1, 1),
            Line::Notes(1),
            Line::Extra {
                before: None,
                slot: 0
            }
        ]
    );
    assert_eq!(b.locate(0, 3), Some(3));
    assert_eq!(b.locate(1, 3), Some(8));
    assert_eq!(b.show_at(5), Some(1));
    assert_eq!(b.show_at(10), None);
    assert_eq!(b.entries[0].rows.row(0), [0, 1]);
    let simple = Book::new(&p, Mode::Simple);
    assert_eq!(simple.entries[1].rows.row(0), [0, 2]);
    assert_eq!(simple.entries[1].rows.row(1), [3]);
}
#[test]
fn old_pointer_event_cannot_target_replaced_reordered_or_renamed_show() {
    let mut p = project();
    let target = Target::new(&p.shows[1], 1, 3);
    assert!(target.valid(&p));
    assert!(!Target::new(&p.shows[1], 1, 9).valid(&p));
    p.shows.swap(0, 1);
    assert!(!target.valid(&p));
    p.shows.swap(0, 1);
    Arc::make_mut(&mut p.shows[1]).data["name"] = json!("Renamed");
    assert!(!target.valid(&p));
}
#[test]
fn reveals_exact_source_row_across_zoom_and_view_changes() {
    let mut p = project();
    let mut panel = Panel::default();
    panel.prepare(&p, Mode::Grid, 2, 0, 0);
    assert_eq!(panel.list.logical_scroll_top().item_ix, 0);
    panel.prepare(&p, Mode::Lyrics, 2, 1, 3);
    assert_eq!(
        panel.list.logical_scroll_top().item_ix,
        panel.book.locate(1, 3).unwrap()
    );
    p.cols = 1;
    panel.prepare(&p, Mode::Grid, 3, 0, 3);
    assert_eq!(panel.list.logical_scroll_top().item_ix, 5);
    assert_eq!(panel.list.item_count(), panel.book.lines.len());
    p.shows.clear();
    panel.prepare(&p, Mode::Grid, 4, 0, 0);
    assert!(panel.book.locate(0, 0).is_none());
}

impl Desk {
    pub(crate) fn exercise_focus_mode(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        assert!(crate::operator::DATA.get().is_some());
        let old = self.screen.position.clone();
        self.handle(Cmd::Page("Show"), w, cx);
        self.handle(Cmd::Drawer("Shows"), w, cx);
        self.handle(Cmd::FocusMode, w, cx);
        assert!(self.focus_active(), "{}", self.status);
        assert!(self.drawer.is_empty() && !self.focus_mode.book.lines.is_empty());
        assert_eq!(self.screen.position, old);
        self.handle(Cmd::TogglePanels, w, cx);
        assert!(self.focus_active() && self.panels_hidden.is_some());
        self.handle(Cmd::Lock, w, cx);
        let target = Target::new(&self.project().shows[0], 0, 0);
        self.focus_click(&target, &ClickEvent::default(), w, cx);
        assert!(self.status.contains("locked"));
        assert_eq!(self.screen.position, old);
        self.handle(Cmd::Lock, w, cx);
        self.handle(Cmd::FocusMode, w, cx);
        assert!(!self.focus_active() && self.panels_hidden.is_none());
        self.handle(Cmd::FocusMode, w, cx);
        self.handle(Cmd::Page("Settings"), w, cx);
        assert!(!self.focus_active());
        self.handle(Cmd::Page("Show"), w, cx);
        assert!(!self.focus_active());
        assert_eq!(self.screen.position, old);
    }
}
