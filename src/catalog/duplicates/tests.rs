use super::*;
use crate::{Show, json};
use std::fs;

fn fixture() -> (tempfile::TempDir, Book) {
    let temp = tempfile::tempdir().unwrap();
    let mut b = Book::create(temp.path(), "Practice").unwrap();
    for (name, text, modified, created) in [
        ("Info", "Lobby", 500, 300),
        ("Info 2", "Lobby", 800, 100),
        ("INFO 3", "Desk", 800, 200),
        ("Info4", "Desk", 0, 100),
        ("Info 5", "Lobby", 0, 0),
        ("Map", "{time}", 100, 100),
        ("map 2", "{date}", 200, 200),
    ] {
        let mut s = Show::new(name, &[("Room", text)]);
        s.data["timestamps"] = json!({"modified":modified,"created":created});
        b.store(None, s).unwrap();
    }
    (temp, b)
}
fn scan(b: &Book) -> Review {
    model::scan(b, Filter::default(), &AtomicBool::new(false)).unwrap()
}

#[test]
fn title_numbers_preserve_ranges_years_and_scripture_references() {
    for label in ["Visitor", "VISITOR 1", "visitor88", "  Visitor 123 "] {
        assert_eq!(model::normalized(label), "visitor");
    }
    for label in [
        "schedule 2026",
        "room 1-3",
        "map -4",
        "reference 3:17",
        "route 3–9",
    ] {
        assert_eq!(model::normalized(label), label);
    }
    assert!(model::normalized("123").is_empty());
}

#[test]
fn compare_item_runs_and_once_per_linked_source_without_rendering_or_notes() {
    let mut s = Show::new("Info", &[("Start", "Lobby {time}"), ("Next", "Door")]);
    let first = s.cues[0].id.clone();
    let next = s.cues[1].id.clone();
    let again = s.order()[0].clone();
    s.order().push(again);
    s.data["slides"][&first]["notes"] = json!("private note");
    s.data["slides"][&first]["items"][0]["lines"][0]["text"] = json!([
        {"value":"Lob","style":"color:#123456"},{"value":"by{time}"}
    ]);
    s.data["slides"][&first]["children"] = json!([next]);
    s.data["slides"][&next]["items"][0]["lines"][0]["text"][0]["value"] = json!("Door [_VB] West");
    assert_eq!(model::lyrics(&s.data).unwrap(), "Lobby\n\nDoor<br>West");
    s.data["slides"][first]["items"][0]["gpuiLiteral"] = json!(true);
    assert_eq!(
        model::lyrics(&s.data).unwrap(),
        "Lobby{time}\n\nDoor<br>West"
    );
}

#[test]
fn selection_presets_keep_every_tied_or_undated_copy_and_skip_empty_text() {
    let (_d, b) = fixture();
    let r = scan(&b);
    assert_eq!(r.groups.len(), 2);
    assert_eq!(r.count, 7);
    assert_eq!(
        r.suggest(Preset::Matching).unwrap(),
        Picked::from([1, 3, 4])
    );
    assert_eq!(r.suggest(Preset::Modified).unwrap(), Picked::from([0, 5]));
    assert_eq!(r.suggest(Preset::Created).unwrap(), Picked::from([0, 2, 6]));
    let mut picked = Picked::new();
    r.toggle(&mut picked, 1, 0).unwrap();
    assert!(r.toggle(&mut picked, 1, 1).is_err());
    assert_eq!(picked, Picked::from([5]));
    r.toggle(&mut picked, 1, 0).unwrap();
    assert!(picked.is_empty());
}

#[test]
fn review_rejects_stale_or_hidden_data_and_invalid_selection() {
    let (_d, mut b) = fixture();
    b.entries[0].private = true;
    b.entries[1].archived = true;
    b.entries[2].locked = true;
    let r = model::scan(
        &b,
        Filter {
            history: true,
            query: "info".to_owned(),
            ..Default::default()
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(r.count, 2);
    assert!(
        r.stage(&b, &Picked::from([3, 4]), &AtomicBool::new(false))
            .is_err()
    );
    assert!(
        r.stage(&b, &Picked::from([2]), &AtomicBool::new(false))
            .is_err()
    );
    assert!(model::scan(&b, Filter::default(), &AtomicBool::new(true)).is_err());
    let mut old = b.clone();
    old.entries[3].title = "Info 006".to_owned();
    assert!(model::scan(&old, Filter::default(), &AtomicBool::new(false)).is_err());
}

#[test]
fn staged_archive_requires_confirmation_and_can_be_abandoned_or_restored() {
    let (_d, b) = fixture();
    let b = Arc::new(b);
    let mut s = Session::new(b.clone());
    s.review = Some(Arc::new(scan(&b)));
    assert!(s.apply(Action::Review).is_err());
    s.apply(Action::Suggest(Preset::Matching)).unwrap();
    s.apply(Action::Review).unwrap();
    assert_eq!(s.confirm.as_ref().unwrap().len(), 3);
    assert!(s.apply(Action::Clear).is_err());
    s.apply(Action::Back).unwrap();
    assert!(s.confirm.is_none());
    let selected = Picked::from([1, 3]);
    let review = s.review.as_ref().unwrap();
    let source = b.review_bytes(1, 4 * 1024 * 1024).unwrap();
    let index = b.dir.join("index.json");
    let original = fs::read(&index).unwrap();
    let stop = AtomicBool::new(false);
    drop(review.stage(&b, &selected, &stop).unwrap());
    assert_eq!(fs::read(&index).unwrap(), original);
    let (next, write) = review.stage(&b, &selected, &stop).unwrap();
    write.publish().unwrap();
    let archived = Book::read(&b.dir).unwrap();
    assert!(archived.entries[1].archived && archived.entries[3].archived);
    assert!(!archived.entries[0].archived);
    assert_eq!(archived.review_bytes(1, 4 * 1024 * 1024).unwrap(), source);
    assert!(review.stage(&b, &selected, &stop).is_err());
    let (_, undo) = next.stage_archive(&[1, 3], false).unwrap();
    undo.publish().unwrap();
    assert_eq!(fs::read(&index).unwrap(), original);
    assert_eq!(b.review_bytes(1, 4 * 1024 * 1024).unwrap(), source);
}

#[test]
fn recheck_survivor_file_and_cancel_before_publish() {
    let (_d, b) = fixture();
    let r = scan(&b);
    let picked = Picked::from([1]);
    assert!(r.stage(&b, &picked, &AtomicBool::new(true)).is_err());
    let original = b.review_bytes(0, 4 * 1024 * 1024).unwrap();
    let file = fs::read_dir(&b.dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.extension().is_some_and(|ext| ext == "show") && fs::read(p).unwrap() == original
        })
        .unwrap();
    let mut changed = original;
    changed.push(b' ');
    fs::write(file, &changed).unwrap();
    assert!(r.stage(&b, &picked, &AtomicBool::new(false)).is_err());
    assert!(
        Book::read(&b.dir)
            .unwrap()
            .entries
            .iter()
            .all(|e| !e.archived)
    );
}
