use super::{Chart, Kind, Widget, edit_text, rows, write};
use crate::{Project, Show, dynamic::Source, json};
use gpui::rgb;
use std::sync::Arc;
#[test]
fn imported_rows_and_legacy_values_are_bounded() {
    let v = json!({"chart":{"data":"[[\"Label\",\"Value\",\"Color\"],[\"A\",\"25%\",\"#00bbff\"],[\"B\",-11],[\"C\",\"NaN\"],[\"E\",\"1e100\"]]","holeSize":160,"type":"pie"}});
    let chart = Chart::read(&v).unwrap();
    assert_eq!(chart.kind, Kind::Pie);
    assert_eq!(chart.hole, 1.);
    assert_eq!(chart.points.len(), 4);
    assert_eq!(chart.points[0].ink, rgb(0x00bbff));
    assert_eq!(chart.points[1].ink, rgb(0x10b981));
    assert_eq!(
        chart.points.iter().map(|v| v.value).collect::<Vec<_>>(),
        [25., -11., 0., 0.]
    );
    assert_eq!(
        rows("Tests: {#var:results}").unwrap()[0][1],
        "{#var:results}"
    );
    for raw in [
        "",
        "[]",
        "[[]",
        "[[{}]]",
        "[[\"Label\",\"Value\"]]",
        "unlabelled",
        &"A: 10\n".repeat(257),
    ] {
        assert!(rows(raw).is_err(), "{raw}");
    }
}
#[test]
fn editing_data_keeps_unrecognized_properties_and_columns() {
    let mut items = vec![];
    write(&mut items, None, "pie", "East: 50\nWest: 50", "30").unwrap();
    items[0]["chart"]["metadata"] = json!({"k":true});
    items[0]["rotate"] = json!(30);
    let style = items[0]["style"].clone();
    let id = items[0]["id"].clone();
    write(
        &mut items,
        Some(0),
        "bar",
        "East\t40\t#c02020\tspare\nWest\t60",
        "0",
    )
    .unwrap();
    let edited = edit_text(items[0]["chart"]["data"].as_str().unwrap()).unwrap();
    assert_eq!(edited, "East\t40\t#c02020\tspare\nWest\t60");
    assert_eq!(items[0]["rotate"], 30);
    assert_eq!(items[0]["chart"]["metadata"]["k"], true);
    assert_eq!(items[0]["id"], id);
    assert_eq!(items[0]["style"], style);
    let saved = items.clone();
    for (text, hole) in [
        ("A: bad", "0"),
        ("East: 1", "101"),
        ("A: NaN", "0"),
        ("X: 20", "-10"),
    ] {
        assert!(write(&mut items, Some(0), "line", text, hole).is_err());
    }
    assert_eq!(items, saved);
    items[0]["locked"] = json!(true);
    assert!(write(&mut items, Some(0), "pie", "East: 30", "5").is_err());
}
#[test]
fn charts_resolve_without_text_layers_and_keep_source_formulas() {
    let mut project = Project::empty();
    let mut show = Show::new("Budget", &[("First", "")]);
    let key = show.cues[0].id.clone();
    let mut items = vec![];
    write(
        &mut items,
        None,
        "line",
        "{show_name}: {variable_Attendance}",
        "0",
    )
    .unwrap();
    show.data["slides"][&key]["items"] = json!(items);
    show.compile().unwrap();
    project.shows[0] = Arc::new(show);
    project.interchange_data = Some(Arc::new(
        json!({"manifest":{"variables":{"a":{"name":"Attendance","text":"87%"}}}}),
    ));
    let src = Source::new(&project, 0, 0, false).unwrap();
    let cue = src.resolve(0, chrono::Local::now(), None);
    let Some(Widget::Chart(c)) = cue.layers[0].widget.as_deref() else {
        panic!()
    };
    assert_eq!(c.points[0].name, "Budget");
    assert_eq!(c.points[0].value, 87.);
    assert!(cue.text.is_empty());
    assert_eq!(project.shows[0].data["slides"][&key]["items"], json!(items));
}
